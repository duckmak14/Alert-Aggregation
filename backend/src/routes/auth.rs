//! POST /api/auth/login, GET /api/auth/me, POST / DELETE /api/me/telegram-link.
use crate::audit::{self, Entry};
use crate::auth::{CurrentUser, SessionUser};
use crate::error::{AppError, AppResult};
use crate::routes::users;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::AssertSqlSafe;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
}

#[derive(sqlx::FromRow)]
struct UserRecord {
    id: Uuid,
    email: String,
    display_name: String,
    password_hash: String,
    roles: Vec<String>,
    telegram_linked: bool,
    disabled: bool,
    must_change_password: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    id: Uuid,
    email: String,
    display_name: String,
    roles: Vec<String>,
    telegram_linked: bool,
    /// Đang dùng mật khẩu tạm: web chuyển thẳng tới màn đổi mật khẩu.
    must_change_password: bool,
}

impl From<UserRecord> for UserDto {
    fn from(u: UserRecord) -> Self {
        Self {
            id: u.id,
            email: u.email,
            display_name: u.display_name,
            roles: u.roles,
            telegram_linked: u.telegram_linked,
            must_change_password: u.must_change_password,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    access_token: String,
    user: UserDto,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_USER: &str = "SELECT id, email, display_name, password_hash, roles, \
     telegram_user_id IS NOT NULL AS telegram_linked, disabled_at IS NOT NULL AS disabled, must_change_password \
     FROM users";

pub async fn login(State(state): State<AppState>, Json(body): Json<LoginRequest>) -> AppResult<Json<LoginResponse>> {
    let invalid = || AppError::Unauthorized("Email hoặc mật khẩu không đúng.".to_owned());
    let email = body.email.trim().to_lowercase();

    let user: Option<UserRecord> = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE email = $1")))
        .bind(&email)
        .fetch_optional(&state.pool)
        .await?;
    let Some(user) = user else {
        audit_login(&state, None, &email, Some("unknown_email")).await;
        return Err(invalid());
    };

    // bcrypt tốn CPU: chạy ngoài luồng async.
    let hash = user.password_hash.clone();
    let ok = tokio::task::spawn_blocking(move || bcrypt::verify(body.password, &hash).unwrap_or(false))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !ok {
        audit_login(&state, Some(user.id), &user.email, Some("wrong_password")).await;
        return Err(invalid());
    }
    // Báo khoá chỉ sau khi mật khẩu đúng: người không biết mật khẩu không dò được tài khoản nào bị khoá.
    if user.disabled {
        audit_login(&state, Some(user.id), &user.email, Some("disabled")).await;
        return Err(AppError::Unauthorized("Tài khoản đã bị khoá.".to_owned()));
    }
    sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(user.id)
        .execute(&state.pool)
        .await?;
    audit_login(&state, Some(user.id), &user.email, None).await;

    let access_token = state.jwt.issue(user.id, &user.email, &user.display_name, &user.roles)?;
    Ok(Json(LoginResponse {
        access_token,
        user: user.into(),
    }))
}

/// Email nhập vào lưu tối đa chừng này ký tự (đăng nhập sai với chuỗi rất dài không làm phình bảng).
const AUDIT_EMAIL_MAX: usize = 200;

/// Ghi `auth.login` (reason = None) hoặc `auth.login_failed`. Ghi lỗi chỉ cảnh báo, không làm hỏng đăng nhập.
/// Không bao giờ ghi mật khẩu.
async fn audit_login(state: &AppState, user_id: Option<Uuid>, email: &str, reason: Option<&str>) {
    let email: String = email.chars().take(AUDIT_EMAIL_MAX).collect();
    let entry = Entry {
        actor_id: user_id,
        actor_label: Some(email.clone()),
        source: "web",
        action: if reason.is_some() {
            "auth.login_failed"
        } else {
            "auth.login"
        },
        target_type: "user",
        target_id: user_id.map(|id| id.to_string()),
        target_label: Some(email),
        changes: reason.map_or_else(|| json!({}), |r| json!({ "reason": r })),
        token_id: None,
    };
    let result = async {
        let mut conn = state.pool.acquire().await?;
        audit::record(&mut conn, &entry).await
    }
    .await;
    if let Err(error) = result {
        tracing::warn!(error = %error, action = entry.action, "không ghi được Audit log đăng nhập");
    }
}

/// Cho phép cả khi còn mật khẩu tạm: web đọc `mustChangePassword` để chuyển màn đổi mật khẩu.
pub async fn me(current: SessionUser, State(state): State<AppState>) -> AppResult<Json<UserDto>> {
    let user: UserRecord = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE id = $1")))
        .bind(current.id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Tài khoản không còn tồn tại.".to_owned()))?;
    Ok(Json(user.into()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePassword {
    current_password: String,
    new_password: String,
}

/// Đổi mật khẩu của chính mình (kể cả mật khẩu tạm). Các phiên khác bị đăng xuất; phiên này nhận token mới.
pub async fn change_password(
    current: SessionUser,
    State(state): State<AppState>,
    Json(body): Json<ChangePassword>,
) -> AppResult<Json<LoginResponse>> {
    current.require_interactive()?;
    let user: UserRecord = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE id = $1")))
        .bind(current.id)
        .fetch_one(&state.pool)
        .await?;
    let hash = user.password_hash.clone();
    let password = body.current_password.clone();
    let ok = tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !ok {
        return Err(AppError::BadRequest("Mật khẩu hiện tại không đúng.".to_owned()));
    }
    users::validate_new_password(&body.current_password, &body.new_password)
        .map_err(|m| AppError::BadRequest(m.to_owned()))?;
    let hash = users::hash_password(body.new_password).await?;
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE users SET password_hash = $2, must_change_password = false, tokens_valid_after = now(), \
           updated_at = now() WHERE id = $1",
    )
    .bind(current.id)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    let entry = Entry::web(current.id, "auth.change_password", "user", current.id, &user.email);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(user = %current.id, "người dùng đổi mật khẩu");

    let user: UserRecord = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE id = $1")))
        .bind(current.id)
        .fetch_one(&state.pool)
        .await?;
    let access_token = state.jwt.issue(user.id, &user.email, &user.display_name, &user.roles)?;
    Ok(Json(LoginResponse {
        access_token,
        user: user.into(),
    }))
}

/// Mã liên kết hết hạn sau chừng này phút.
const LINK_CODE_MINUTES: i32 = 10;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelegramLinkCode {
    /// Mã rõ, trả đúng một lần (DB chỉ lưu SHA-256).
    code: String,
    expires_at: DateTime<Utc>,
    /// `username` của bot (không kèm `@`); `None` nếu không hỏi được Telegram.
    bot_username: Option<String>,
}

/// Tạo mã một lần để nhắn `/link <mã>` cho bot. Mã cũ của người dùng bị huỷ.
pub async fn create_telegram_link(
    current: CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Json<TelegramLinkCode>> {
    current.require_interactive()?;
    let telegram = match (&state.telegram, state.telegram_actions) {
        (Some(t), true) => t.clone(),
        _ => {
            return Err(AppError::BadRequest(
                "Chưa bật nút thao tác Telegram (Telegram:Actions).".to_owned(),
            ));
        }
    };
    let code = crate::messenger::poll::new_link_code();
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM telegram_link_codes WHERE user_id = $1 OR expires_at < now()")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    let expires_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO telegram_link_codes (code_hash, user_id, expires_at) \
         VALUES ($1, $2, now() + make_interval(mins => $3)) RETURNING expires_at",
    )
    .bind(crate::messenger::poll::hash_link_code(&code))
    .bind(current.id)
    .bind(LINK_CODE_MINUTES)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let bot_username = telegram.bot_username().await.ok();
    Ok(Json(TelegramLinkCode {
        code,
        expires_at,
        bot_username,
    }))
}

/// Gỡ liên kết Telegram của chính mình.
pub async fn delete_telegram_link(current: CurrentUser, State(state): State<AppState>) -> AppResult<StatusCode> {
    current.require_interactive()?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("UPDATE users SET telegram_user_id = NULL WHERE id = $1")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM telegram_link_codes WHERE user_id = $1")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(current.id)
        .fetch_one(&mut *tx)
        .await?;
    let entry = Entry::web(current.id, "telegram.unlink", "user", current.id, email);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
