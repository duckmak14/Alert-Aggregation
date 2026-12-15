//! POST /api/auth/login, GET /api/auth/me, POST / DELETE /api/me/telegram-link.
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    id: Uuid,
    email: String,
    display_name: String,
    roles: Vec<String>,
    telegram_linked: bool,
}

impl From<UserRecord> for UserDto {
    fn from(u: UserRecord) -> Self {
        Self {
            id: u.id,
            email: u.email,
            display_name: u.display_name,
            roles: u.roles,
            telegram_linked: u.telegram_linked,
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
const SELECT_USER: &str =
    "SELECT id, email, display_name, password_hash, roles, telegram_user_id IS NOT NULL AS telegram_linked FROM users";

pub async fn login(State(state): State<AppState>, Json(body): Json<LoginRequest>) -> AppResult<Json<LoginResponse>> {
    let invalid = || AppError::Unauthorized("Email hoặc mật khẩu không đúng.".to_owned());

    let user: UserRecord = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE email = $1")))
        .bind(body.email.trim().to_lowercase())
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(invalid)?;

    // bcrypt tốn CPU: chạy ngoài luồng async.
    let hash = user.password_hash.clone();
    let ok = tokio::task::spawn_blocking(move || bcrypt::verify(body.password, &hash).unwrap_or(false))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !ok {
        return Err(invalid());
    }

    let access_token = state.jwt.issue(user.id, &user.email, &user.display_name, &user.roles)?;
    Ok(Json(LoginResponse {
        access_token,
        user: user.into(),
    }))
}

pub async fn me(current: CurrentUser, State(state): State<AppState>) -> AppResult<Json<UserDto>> {
    let user: UserRecord = sqlx::query_as(AssertSqlSafe(format!("{SELECT_USER} WHERE id = $1")))
        .bind(current.id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Tài khoản không còn tồn tại.".to_owned()))?;
    Ok(Json(user.into()))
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
    let mut tx = state.pool.begin().await?;
    sqlx::query("UPDATE users SET telegram_user_id = NULL WHERE id = $1")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM telegram_link_codes WHERE user_id = $1")
        .bind(current.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
