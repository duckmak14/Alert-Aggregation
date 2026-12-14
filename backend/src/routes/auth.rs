//! POST /api/auth/login, GET /api/auth/me.
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    id: Uuid,
    email: String,
    display_name: String,
    roles: Vec<String>,
}

impl From<UserRecord> for UserDto {
    fn from(u: UserRecord) -> Self {
        Self {
            id: u.id,
            email: u.email,
            display_name: u.display_name,
            roles: u.roles,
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
const SELECT_USER: &str = "SELECT id, email, display_name, password_hash, roles FROM users";

pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> AppResult<Json<LoginResponse>> {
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

    let access_token = state
        .jwt
        .issue(user.id, &user.email, &user.display_name, &user.roles)?;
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
