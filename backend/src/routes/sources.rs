//! Nguồn Alertmanager: GET/POST /api/sources, PATCH/DELETE /api/sources/{id}, POST /api/sources/{id}/rotate-token.
//! Token webhook chỉ trả về một lần (khi tạo / đổi); DB chỉ giữ SHA-256.
use crate::auth::{generate_token, hash_token, CurrentUser};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

const KINDS: [&str; 3] = ["openshift", "vm", "other"];

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SourceDto {
    id: Uuid,
    name: String,
    kind: String,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    enabled: bool,
    last_received_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    firing: i64,
}

const SELECT_SOURCE: &str = "SELECT s.id, s.name, s.kind, s.cluster, s.environment, s.description, s.enabled, \
     s.last_received_at, s.created_at, \
     (SELECT COUNT(*) FROM alerts a WHERE a.source_id = s.id AND a.status = 'firing') AS firing \
     FROM sources s";

async fn fetch_one(state: &AppState, id: Uuid) -> AppResult<SourceDto> {
    sqlx::query_as(&format!("{SELECT_SOURCE} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy nguồn.".to_owned()))
}

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<SourceDto>>> {
    let items = sqlx::query_as(&format!("{SELECT_SOURCE} ORDER BY s.name"))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
pub struct CreateSource {
    name: String,
    kind: Option<String>,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
}

#[derive(Serialize)]
pub struct SourceWithToken {
    source: SourceDto,
    /// Chỉ hiện lần này — dán vào `http_config.authorization.credentials` của Alertmanager.
    token: String,
}

fn validate_kind(kind: Option<&str>) -> AppResult<String> {
    let kind = kind.unwrap_or("other").to_lowercase();
    if KINDS.contains(&kind.as_str()) {
        Ok(kind)
    } else {
        Err(AppError::BadRequest(format!("kind phải là một trong: {}", KINDS.join(", "))))
    }
}

fn clean(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CreateSource>,
) -> AppResult<(StatusCode, Json<SourceWithToken>)> {
    user.require_admin()?;
    let name = body.name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên nguồn.".to_owned()));
    }
    let kind = validate_kind(body.kind.as_deref())?;

    let id = Uuid::new_v4();
    let token = generate_token();
    sqlx::query(
        "INSERT INTO sources (id, name, kind, cluster, environment, description, token_hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(clean(body.cluster))
    .bind(clean(body.environment))
    .bind(clean(body.description))
    .bind(hash_token(&token))
    .execute(&state.pool)
    .await?;

    let source = fetch_one(&state, id).await?;
    Ok((StatusCode::CREATED, Json(SourceWithToken { source, token })))
}

#[derive(Deserialize)]
pub struct UpdateSource {
    name: Option<String>,
    kind: Option<String>,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    enabled: Option<bool>,
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateSource>,
) -> AppResult<Json<SourceDto>> {
    user.require_admin()?;
    let current = fetch_one(&state, id).await?;

    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name);
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên nguồn.".to_owned()));
    }
    let kind = match body.kind {
        Some(kind) => validate_kind(Some(&kind))?,
        None => current.kind,
    };

    sqlx::query(
        "UPDATE sources SET name = $2, kind = $3, cluster = $4, environment = $5, description = $6, enabled = $7 \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(if body.cluster.is_some() { clean(body.cluster) } else { current.cluster })
    .bind(if body.environment.is_some() { clean(body.environment) } else { current.environment })
    .bind(if body.description.is_some() { clean(body.description) } else { current.description })
    .bind(body.enabled.unwrap_or(current.enabled))
    .execute(&state.pool)
    .await?;

    Ok(Json(fetch_one(&state, id).await?))
}

pub async fn rotate_token(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<SourceWithToken>> {
    user.require_admin()?;
    let token = generate_token();
    let result = sqlx::query("UPDATE sources SET token_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(hash_token(&token))
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy nguồn.".to_owned()));
    }
    let source = fetch_one(&state, id).await?;
    Ok(Json(SourceWithToken { source, token }))
}

/// Xoá nguồn kèm toàn bộ cảnh báo của nó.
pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let result = sqlx::query("DELETE FROM sources WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy nguồn.".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}
