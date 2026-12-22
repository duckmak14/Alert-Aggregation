//! Quản lý người dùng (Admin): GET/POST /api/users, PATCH /api/users/{id}, POST /api/users/{id}/reset-password,
//! POST /api/users/{id}/reset-totp.
//! Không xoá hẳn tài khoản: khoá (`disabled_at`) để giữ lịch sử ai đã ack / resolve trong timeline.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

/// Mật khẩu mới tối thiểu chừng này ký tự.
pub const MIN_PASSWORD_LEN: usize = 10;
const TEMP_PASSWORD_LEN: usize = 16;
const ADMIN: &str = "Admin";
const USER: &str = "User";

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct UserAdminDto {
    id: Uuid,
    email: String,
    display_name: String,
    roles: Vec<String>,
    disabled_at: Option<DateTime<Utc>>,
    must_change_password: bool,
    telegram_linked: bool,
    totp_enabled: bool,
    last_login_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

/// Mật khẩu tạm trả đúng một lần (DB chỉ lưu bcrypt).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WithTemporaryPassword {
    user: UserAdminDto,
    temporary_password: String,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_USER: &str = "SELECT id, email, display_name, roles, disabled_at, must_change_password, \
     telegram_user_id IS NOT NULL AS telegram_linked, totp_secret IS NOT NULL AS totp_enabled, last_login_at, created_at \
     FROM users";

/// Trường tự cập nhật: không phải thay đổi của Admin.
const AUDIT_IGNORED: [&str; 1] = ["lastLoginAt"];

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<UserAdminDto> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy người dùng.".to_owned()))
}

pub async fn list(current: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<UserAdminDto>>> {
    current.require_interactive()?;
    current.require_admin()?;
    let items = sqlx::query_as(AssertSqlSafe(format!(
        "{SELECT_USER} ORDER BY disabled_at IS NOT NULL, email"
    )))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct UserOption {
    id: Uuid,
    name: String,
}

/// Danh sách rút gọn (id, tên) người dùng đang hoạt động, cho mọi người đăng nhập: chọn Chỉ huy / người hỗ trợ Incident.
pub async fn options(_current: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<UserOption>>> {
    let items = sqlx::query_as(
        "SELECT id, display_name AS name FROM users WHERE disabled_at IS NULL ORDER BY lower(display_name), email",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateUser {
    email: String,
    display_name: String,
    roles: Vec<String>,
}

pub async fn create(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CreateUser>,
) -> AppResult<Json<WithTemporaryPassword>> {
    current.require_interactive()?;
    current.require_admin()?;
    let email = normalize_email(&body.email).map_err(bad)?;
    let display_name = normalize_name(&body.display_name).map_err(bad)?;
    let roles = normalize_roles(&body.roles).map_err(bad)?;
    let password = generate_temporary_password();
    let hash = hash_password(password.clone()).await?;

    let mut tx = state.pool.begin().await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash, roles, must_change_password) \
         VALUES ($1, $2, $3, $4, $5, true)",
    )
    .bind(id)
    .bind(&email)
    .bind(&display_name)
    .bind(hash)
    .bind(&roles)
    .execute(&mut *tx)
    .await
    .map_err(email_conflict)?;
    let user = fetch_one(&mut tx, id).await?;
    let entry = Entry::web(current.id, "user.create", "user", id, &user.email).changes(audit::diff(
        None,
        Some(&audit::json_of(&user)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(actor = %current.id, user = %id, ?roles, "Admin tạo tài khoản");
    Ok(Json(WithTemporaryPassword {
        user,
        temporary_password: password,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUser {
    display_name: Option<String>,
    roles: Option<Vec<String>>,
    disabled: Option<bool>,
}

#[derive(FromRow)]
struct Target {
    roles: Vec<String>,
    disabled: bool,
}

pub async fn update(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateUser>,
) -> AppResult<Json<UserAdminDto>> {
    current.require_interactive()?;
    current.require_admin()?;
    let display_name = body
        .display_name
        .as_deref()
        .map(normalize_name)
        .transpose()
        .map_err(bad)?;
    let roles = body.roles.as_deref().map(normalize_roles).transpose().map_err(bad)?;

    let mut tx = state.pool.begin().await?;
    // Khoá các Admin đang hoạt động: hai Admin hạ quyền nhau cùng lúc không làm hệ thống mất Admin cuối cùng.
    let active_admins: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE $1 = ANY(roles) AND disabled_at IS NULL ORDER BY id FOR UPDATE")
            .bind(ADMIN)
            .fetch_all(&mut *tx)
            .await?;
    let target: Target =
        sqlx::query_as("SELECT roles, disabled_at IS NOT NULL AS disabled FROM users WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::NotFound("Không tìm thấy người dùng.".to_owned()))?;
    let before = audit::json_of(&fetch_one(&mut tx, id).await?);

    let change = AdminChange {
        self_change: current.id == id,
        is_active_admin: is_admin(&target.roles) && !target.disabled,
        stays_admin: roles.as_deref().map_or(is_admin(&target.roles), is_admin),
        stays_enabled: !body.disabled.unwrap_or(target.disabled),
        active_admins: active_admins.len(),
    };
    check_admin_change(&change).map_err(bad)?;

    sqlx::query(
        "UPDATE users SET display_name = COALESCE($2, display_name), roles = COALESCE($3, roles), \
           disabled_at = CASE WHEN $4 IS NULL THEN disabled_at WHEN $4 THEN COALESCE(disabled_at, now()) END, \
           tokens_valid_after = CASE WHEN $4 AND disabled_at IS NULL THEN date_trunc('second', now()) + interval '1 second' ELSE tokens_valid_after END, \
           updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&display_name)
    .bind(&roles)
    .bind(body.disabled)
    .execute(&mut *tx)
    .await?;
    let user = fetch_one(&mut tx, id).await?;
    let entry = Entry::web(current.id, "user.update", "user", id, &user.email).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&user)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(actor = %current.id, user = %id, ?roles, disabled = ?body.disabled, "Admin sửa tài khoản");
    Ok(Json(user))
}

/// Đặt lại mật khẩu: mật khẩu tạm mới, bắt đổi ở lần đăng nhập sau, đăng xuất mọi phiên và thu hồi mọi PAT của người đó.
pub async fn reset_password(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<WithTemporaryPassword>> {
    current.require_interactive()?;
    current.require_admin()?;
    if current.id == id {
        return Err(bad("Đổi mật khẩu của chính mình ở menu tài khoản → Đổi mật khẩu."));
    }
    let password = generate_temporary_password();
    let hash = hash_password(password.clone()).await?;
    let mut tx = state.pool.begin().await?;
    let updated = sqlx::query(
        // Thu hồi cả token cấp trong giây hiện tại (xem `auth::session_revoked`).
        "UPDATE users SET password_hash = $2, must_change_password = true, \
           tokens_valid_after = date_trunc('second', now()) + interval '1 second', \
           updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy người dùng.".to_owned()));
    }
    // Tài khoản có thể đã lộ: thu hồi luôn mọi Personal Access Token của người đó.
    let revoked_tokens =
        sqlx::query("UPDATE personal_access_tokens SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    let user = fetch_one(&mut tx, id).await?;
    // Chỉ ghi là đã đặt lại, không ghi mật khẩu tạm.
    let entry = Entry::web(current.id, "user.reset_password", "user", id, &user.email)
        .changes(serde_json::json!({ "revokedTokens": { "to": revoked_tokens } }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(actor = %current.id, user = %id, "Admin đặt lại mật khẩu");
    Ok(Json(WithTemporaryPassword {
        user,
        temporary_password: password,
    }))
}

/// Gỡ xác thực 2 lớp của người khác (mất điện thoại lẫn mã khôi phục). Người đó đăng nhập bằng mật khẩu rồi tự bật lại.
pub async fn reset_totp(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<UserAdminDto>> {
    current.require_interactive()?;
    current.require_admin()?;
    if current.id == id {
        return Err(bad(
            "Tắt xác thực 2 lớp của chính mình ở menu tài khoản → Xác thực 2 lớp.",
        ));
    }
    let mut tx = state.pool.begin().await?;
    let before = audit::json_of(&fetch_one(&mut tx, id).await?);
    if !crate::routes::totp::clear(&mut tx, id).await? {
        return Err(bad("Tài khoản chưa bật xác thực 2 lớp."));
    }
    let user = fetch_one(&mut tx, id).await?;
    let entry = Entry::web(current.id, "user.reset_totp", "user", id, &user.email).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&user)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(actor = %current.id, user = %id, "Admin gỡ xác thực 2 lớp");
    Ok(Json(user))
}

// ----------------------------------------------------------------------
// Hàm thuần (có unit test).

fn bad(message: &str) -> AppError {
    AppError::BadRequest(message.to_owned())
}

fn email_conflict(error: sqlx::Error) -> AppError {
    match &error {
        sqlx::Error::Database(db) if db.is_unique_violation() => AppError::Conflict("Email đã tồn tại.".to_owned()),
        _ => error.into(),
    }
}

pub async fn hash_password(password: String) -> AppResult<String> {
    // bcrypt tốn CPU: chạy ngoài luồng async.
    tokio::task::spawn_blocking(move || bcrypt::hash(password, bcrypt::DEFAULT_COST))
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map_err(|e| AppError::Internal(e.into()))
}

pub fn normalize_email(email: &str) -> Result<String, &'static str> {
    let email = email.trim().to_lowercase();
    let valid = email.len() <= 254
        && !email.contains(char::is_whitespace)
        && email
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty() && !domain.contains('@'));
    if valid {
        Ok(email)
    } else {
        Err("Email không hợp lệ.")
    }
}

pub fn normalize_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    match name.chars().count() {
        0 => Err("Tên hiển thị không được để trống."),
        1..=100 => Ok(name.to_owned()),
        _ => Err("Tên hiển thị tối đa 100 ký tự."),
    }
}

/// Hai quyền: `Admin` hoặc `User`; có `Admin` thì chỉ lưu `Admin`.
pub fn normalize_roles(roles: &[String]) -> Result<Vec<String>, &'static str> {
    if roles.iter().any(|r| r != ADMIN && r != USER) {
        return Err("Quyền chỉ gồm Admin hoặc User.");
    }
    Ok(vec![if is_admin(roles) { ADMIN } else { USER }.to_owned()])
}

pub fn is_admin(roles: &[String]) -> bool {
    roles.iter().any(|r| r == ADMIN)
}

/// Mật khẩu mới của chính mình: đủ dài và khác mật khẩu hiện tại.
pub fn validate_new_password(current: &str, new: &str) -> Result<(), &'static str> {
    if new.chars().count() < MIN_PASSWORD_LEN {
        return Err("Mật khẩu mới tối thiểu 10 ký tự.");
    }
    if new == current {
        return Err("Mật khẩu mới phải khác mật khẩu hiện tại.");
    }
    Ok(())
}

/// 16 ký tự, bỏ các ký tự dễ nhầm (0/O, 1/l/I). Lấy từ phần ngẫu nhiên của hai UUID v4 (bỏ byte phiên bản / biến thể).
pub fn generate_temporary_password() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz23456789";
    let bytes: Vec<u8> = [Uuid::new_v4(), Uuid::new_v4()]
        .iter()
        .flat_map(|u| {
            u.as_bytes()
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 6 && *i != 8)
                .map(|(_, b)| *b)
                .collect::<Vec<_>>()
        })
        .collect();
    bytes
        .iter()
        .take(TEMP_PASSWORD_LEN)
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

pub struct AdminChange {
    /// Admin đang sửa chính mình.
    pub self_change: bool,
    /// Người bị sửa đang là Admin hoạt động.
    pub is_active_admin: bool,
    pub stays_admin: bool,
    pub stays_enabled: bool,
    /// Số Admin đang hoạt động (kể cả người bị sửa).
    pub active_admins: usize,
}

/// Không tự khoá / tự bỏ quyền Admin; luôn còn ít nhất một Admin đang hoạt động.
pub fn check_admin_change(c: &AdminChange) -> Result<(), &'static str> {
    let loses_admin = !c.stays_admin || !c.stays_enabled;
    if c.self_change && loses_admin {
        return Err("Không thể tự khoá hoặc tự bỏ quyền Admin của mình.");
    }
    if c.is_active_admin && loses_admin && c.active_admins <= 1 {
        return Err("Phải còn ít nhất một Admin đang hoạt động.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn temporary_password_shape() {
        let a = generate_temporary_password();
        let b = generate_temporary_password();
        assert_eq!(a.chars().count(), TEMP_PASSWORD_LEN);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() && !"0O1lI".contains(c)));
        assert!(validate_new_password("x", &a).is_ok());
    }

    #[test]
    fn new_password_rules() {
        assert_eq!(
            validate_new_password("old-password", "short"),
            Err("Mật khẩu mới tối thiểu 10 ký tự.")
        );
        // Đếm theo ký tự, không theo byte: "mậtkhẩuđủ" 9 ký tự (nhiều byte) vẫn thiếu.
        assert!(validate_new_password("old-password", "mậtkhẩuđủ").is_err());
        assert!(validate_new_password("old-password", "mậtkhẩuđủ1").is_ok());
        assert_eq!(
            validate_new_password("same-password", "same-password"),
            Err("Mật khẩu mới phải khác mật khẩu hiện tại.")
        );
    }

    #[test]
    fn email_and_name() {
        assert_eq!(
            normalize_email("  An.Nguyen@Example.COM "),
            Ok("an.nguyen@example.com".to_owned())
        );
        for bad in ["", "abc", "@x.vn", "a@", "a b@x.vn", "a@b@c"] {
            assert!(normalize_email(bad).is_err(), "{bad}");
        }
        assert_eq!(normalize_name("  Nguyễn An "), Ok("Nguyễn An".to_owned()));
        assert!(normalize_name("   ").is_err());
        assert!(normalize_name(&"ằ".repeat(101)).is_err());
        assert!(normalize_name(&"ằ".repeat(100)).is_ok());
    }

    #[test]
    fn roles_normalized() {
        assert_eq!(normalize_roles(&roles(&["User", "Admin"])), Ok(roles(&["Admin"])));
        assert_eq!(normalize_roles(&roles(&[])), Ok(roles(&["User"])));
        assert!(normalize_roles(&roles(&["Root"])).is_err());
    }

    fn change(
        self_change: bool,
        is_active_admin: bool,
        stays_admin: bool,
        stays_enabled: bool,
        n: usize,
    ) -> AdminChange {
        AdminChange {
            self_change,
            is_active_admin,
            stays_admin,
            stays_enabled,
            active_admins: n,
        }
    }

    #[test]
    fn admin_guards() {
        // Tự khoá / tự hạ quyền.
        assert!(check_admin_change(&change(true, true, true, false, 3)).is_err());
        assert!(check_admin_change(&change(true, true, false, true, 3)).is_err());
        // Tự đổi tên: được.
        assert!(check_admin_change(&change(true, true, true, true, 1)).is_ok());
        // Admin cuối cùng.
        assert!(check_admin_change(&change(false, true, false, true, 1)).is_err());
        assert!(check_admin_change(&change(false, true, true, false, 1)).is_err());
        // Còn Admin khác: được.
        assert!(check_admin_change(&change(false, true, false, true, 2)).is_ok());
        // Khoá User thường khi chỉ có một Admin: được.
        assert!(check_admin_change(&change(false, false, false, false, 1)).is_ok());
    }
}
