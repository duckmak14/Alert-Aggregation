//! Personal Access Token của chính mình: GET/POST /api/me/tokens, DELETE /api/me/tokens/{id}.
//! Xem design/plans/personal-access-token.md. Bản rõ trả đúng một lần lúc tạo; DB chỉ giữ SHA-256 và 12 ký tự đầu.
//! Mọi thao tác ở đây cần phiên đăng nhập thật: token không tạo / thu hồi được token.
use crate::audit::{self, Entry};
use crate::auth::{self, CurrentUser};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

/// Số token còn hiệu lực tối đa của một người.
pub const MAX_ACTIVE: i64 = 10;
/// Hạn dùng được chọn (ngày).
pub const EXPIRY_CHOICES: [i32; 3] = [30, 90, 365];
/// Danh sách còn hiện token đã hết hạn trong chừng này ngày, để người dùng biết vì sao script ngừng chạy.
const SHOW_EXPIRED_DAYS: i32 = 30;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TokenDto {
    id: Uuid,
    name: String,
    prefix: String,
    scope: String,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
}

/// Token mới kèm bản rõ, trả đúng một lần.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedToken {
    #[serde(flatten)]
    item: TokenDto,
    token: String,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_TOKEN: &str = "SELECT id, name, token_prefix AS prefix, scope, created_at, expires_at, last_used_at \
     FROM personal_access_tokens";

/// Trường tự cập nhật: không phải thay đổi của người dùng.
const AUDIT_IGNORED: [&str; 1] = ["lastUsedAt"];

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<TokenDto> {
    Ok(sqlx::query_as(AssertSqlSafe(format!("{SELECT_TOKEN} WHERE id = $1")))
        .bind(id)
        .fetch_one(conn)
        .await?)
}

pub async fn list(current: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<TokenDto>>> {
    current.require_interactive()?;
    let items = sqlx::query_as(AssertSqlSafe(format!(
        "{SELECT_TOKEN} WHERE user_id = $1 AND revoked_at IS NULL \
           AND expires_at > now() - make_interval(days => $2) ORDER BY created_at DESC"
    )))
    .bind(current.id)
    .bind(SHOW_EXPIRED_DAYS)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateToken {
    name: String,
    scope: String,
    expires_in_days: i32,
}

pub async fn create(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CreateToken>,
) -> AppResult<Json<CreatedToken>> {
    current.require_interactive()?;
    let (name, scope) = validate(&body).map_err(|m| AppError::BadRequest(m.to_owned()))?;

    let mut tx = state.pool.begin().await?;
    // Khoá dòng người dùng: hai lần tạo cùng lúc không vượt giới hạn hay trùng tên.
    sqlx::query("SELECT 1 FROM users WHERE id = $1 FOR UPDATE")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    let active: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM personal_access_tokens WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(current.id)
    .fetch_all(&mut *tx)
    .await?;
    if active.len() as i64 >= MAX_ACTIVE {
        return Err(AppError::BadRequest(format!(
            "Đã có {MAX_ACTIVE} token còn hiệu lực, hãy thu hồi bớt trước khi tạo mới."
        )));
    }
    if active.iter().any(|n| n.to_lowercase() == name.to_lowercase()) {
        return Err(AppError::Conflict("Đã có token còn hiệu lực trùng tên.".to_owned()));
    }

    let token = auth::generate_pat();
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO personal_access_tokens (id, user_id, name, token_hash, token_prefix, scope, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7))",
    )
    .bind(id)
    .bind(current.id)
    .bind(&name)
    .bind(auth::hash_token(&token))
    .bind(&token[..auth::PAT_DISPLAY_LEN])
    .bind(scope)
    .bind(body.expires_in_days)
    .execute(&mut *tx)
    .await?;
    let item = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&current, "pat.create", "token", id, &item.name).changes(audit::diff(
        None,
        Some(&audit::json_of(&item)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(user = %current.id, token = %id, scope, "tạo Token API");
    Ok(Json(CreatedToken { item, token }))
}

pub async fn revoke(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    current.require_interactive()?;
    let mut tx = state.pool.begin().await?;
    let name: String = sqlx::query_scalar(
        "UPDATE personal_access_tokens SET revoked_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL RETURNING name",
    )
    .bind(id)
    .bind(current.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Không tìm thấy token.".to_owned()))?;
    let entry = Entry::user(&current, "pat.revoke", "token", id, name);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(user = %current.id, token = %id, "thu hồi Token API");
    Ok(StatusCode::NO_CONTENT)
}

/// Tên đã cắt khoảng trắng (1–100 ký tự), quyền `read` / `write`, hạn trong `EXPIRY_CHOICES`.
fn validate(body: &CreateToken) -> Result<(String, &'static str), &'static str> {
    let name = body.name.trim();
    match name.chars().count() {
        0 => return Err("Tên token không được để trống."),
        1..=100 => {}
        _ => return Err("Tên token tối đa 100 ký tự."),
    }
    let scope = match body.scope.as_str() {
        "read" => "read",
        "write" => "write",
        _ => return Err("Quyền token chỉ gồm read hoặc write."),
    };
    if !EXPIRY_CHOICES.contains(&body.expires_in_days) {
        return Err("Hạn token chỉ được chọn 30, 90 hoặc 365 ngày.");
    }
    Ok((name.to_owned(), scope))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(name: &str, scope: &str, days: i32) -> CreateToken {
        CreateToken {
            name: name.to_owned(),
            scope: scope.to_owned(),
            expires_in_days: days,
        }
    }

    #[test]
    fn validate_input() {
        assert_eq!(
            validate(&body("  ci-bot ", "read", 90)),
            Ok(("ci-bot".to_owned(), "read"))
        );
        assert_eq!(validate(&body("x", "write", 30)), Ok(("x".to_owned(), "write")));
        assert!(validate(&body("x", "write", 365)).is_ok());
        assert!(validate(&body("   ", "read", 90)).is_err());
        assert!(validate(&body(&"ằ".repeat(101), "read", 90)).is_err());
        assert!(validate(&body(&"ằ".repeat(100), "read", 90)).is_ok());
        assert!(validate(&body("x", "admin", 90)).is_err());
        for days in [0, 1, 89, 366, -30] {
            assert!(validate(&body("x", "read", days)).is_err(), "{days}");
        }
    }
}
