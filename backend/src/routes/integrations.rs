//! Integration (một cụm Alertmanager): GET/POST /api/integrations, PATCH/DELETE /api/integrations/{id},
//! POST /api/integrations/{id}/rotate-token. Token chỉ trả về một lần (khi tạo / đổi); DB chỉ giữ SHA-256.
use crate::alertmanager::Labels;
use crate::audit::{self, Entry};
use crate::auth::{generate_token, hash_token, CurrentUser};
use crate::error::{AppError, AppResult};
use crate::matchers::valid_label_name;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

const KINDS: [&str; 3] = ["openshift", "vm", "other"];

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationDto {
    id: Uuid,
    name: String,
    kind: String,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    static_labels: DbJson<Labels>,
    enabled: bool,
    last_received_at: Option<DateTime<Utc>>,
    last_heartbeat_at: Option<DateTime<Utc>>,
    /// live | lost | unknown
    heartbeat: String,
    created_at: DateTime<Utc>,
    firing_alerts: i64,
}

/// Heartbeat "lost" khi không nhận Watchdog trong 5 phút.
// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_INTEGRATION: &str = "SELECT i.id, i.name, i.kind, i.cluster, i.environment, i.description, \
     i.static_labels, i.enabled, i.last_received_at, i.last_heartbeat_at, \
     CASE WHEN i.last_heartbeat_at IS NULL THEN 'unknown' \
          WHEN i.last_heartbeat_at > now() - make_interval(mins => 5) THEN 'live' ELSE 'lost' END AS heartbeat, \
     i.created_at, \
     (SELECT COUNT(*) FROM alerts a WHERE a.integration_id = i.id AND a.status = 'firing') AS firing_alerts \
     FROM integrations i";

/// `lock`: khoá dòng để đọc bản trước cho Audit log. `NO KEY UPDATE` không chặn webhook (FK từ snapshots chỉ cần KEY SHARE).
async fn fetch_one(conn: &mut PgConnection, id: Uuid, lock: bool) -> AppResult<IntegrationDto> {
    let lock = if lock { " FOR NO KEY UPDATE OF i" } else { "" };
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_INTEGRATION} WHERE i.id = $1{lock}")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Integration.".to_owned()))
}

/// Trường tính toán / tự cập nhật: không phải thay đổi của người dùng.
const AUDIT_IGNORED: [&str; 4] = ["lastReceivedAt", "lastHeartbeatAt", "heartbeat", "firingAlerts"];

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<IntegrationDto>>> {
    let items = sqlx::query_as(AssertSqlSafe(format!("{SELECT_INTEGRATION} ORDER BY i.name")))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateIntegration {
    name: String,
    kind: Option<String>,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    static_labels: Option<Labels>,
}

#[derive(Serialize)]
pub struct IntegrationWithToken {
    integration: IntegrationDto,
    /// Chỉ hiện lần này — dán vào `http_config.authorization.credentials` của Alertmanager.
    token: String,
}

fn validate_kind(kind: Option<&str>) -> AppResult<String> {
    let kind = kind.unwrap_or("other").to_lowercase();
    if KINDS.contains(&kind.as_str()) {
        Ok(kind)
    } else {
        Err(AppError::BadRequest(format!(
            "kind phải là một trong: {}",
            KINDS.join(", ")
        )))
    }
}

fn validate_labels(labels: Labels) -> AppResult<Labels> {
    match labels.keys().find(|k| !valid_label_name(k)) {
        Some(bad) => Err(AppError::BadRequest(format!("Tên label không hợp lệ: `{bad}`."))),
        None => Ok(labels),
    }
}

fn clean(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CreateIntegration>,
) -> AppResult<(StatusCode, Json<IntegrationWithToken>)> {
    user.require_admin()?;
    let name = body.name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên Integration.".to_owned()));
    }
    let kind = validate_kind(body.kind.as_deref())?;
    let static_labels = validate_labels(body.static_labels.unwrap_or_default())?;

    let id = Uuid::new_v4();
    let token = generate_token();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO integrations (id, name, kind, cluster, environment, description, static_labels, token_hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(clean(body.cluster))
    .bind(clean(body.environment))
    .bind(clean(body.description))
    .bind(DbJson(&static_labels))
    .bind(hash_token(&token))
    .execute(&mut *tx)
    .await?;

    let integration = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::web(user.id, "integration.create", "integration", id, &integration.name).changes(audit::diff(
        None,
        Some(&audit::json_of(&integration)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(IntegrationWithToken { integration, token })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateIntegration {
    name: Option<String>,
    kind: Option<String>,
    cluster: Option<String>,
    environment: Option<String>,
    description: Option<String>,
    static_labels: Option<Labels>,
    enabled: Option<bool>,
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateIntegration>,
) -> AppResult<Json<IntegrationDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let current = fetch_one(&mut tx, id, true).await?;
    let before = audit::json_of(&current);

    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name);
    if name.is_empty() {
        return Err(AppError::BadRequest("Nhập tên Integration.".to_owned()));
    }
    let kind = match body.kind {
        Some(kind) => validate_kind(Some(&kind))?,
        None => current.kind,
    };
    let static_labels = match body.static_labels {
        Some(labels) => validate_labels(labels)?,
        None => current.static_labels.0,
    };
    let keep = |new: Option<String>, old: Option<String>| if new.is_some() { clean(new) } else { old };

    sqlx::query(
        "UPDATE integrations SET name = $2, kind = $3, cluster = $4, environment = $5, description = $6, \
           static_labels = $7, enabled = $8 WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(keep(body.cluster, current.cluster))
    .bind(keep(body.environment, current.environment))
    .bind(keep(body.description, current.description))
    .bind(DbJson(&static_labels))
    .bind(body.enabled.unwrap_or(current.enabled))
    .execute(&mut *tx)
    .await?;

    let after = fetch_one(&mut tx, id, false).await?;
    let entry = Entry::web(user.id, "integration.update", "integration", id, &after.name).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&after)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(after))
}

pub async fn rotate_token(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<IntegrationWithToken>> {
    user.require_admin()?;
    let token = generate_token();
    let mut tx = state.pool.begin().await?;
    let result = sqlx::query("UPDATE integrations SET token_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(hash_token(&token))
        .execute(&mut *tx)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy Integration.".to_owned()));
    }
    let integration = fetch_one(&mut tx, id, false).await?;
    // Chỉ ghi là đã đổi token, không ghi giá trị.
    let entry = Entry::web(
        user.id,
        "integration.rotate_token",
        "integration",
        id,
        &integration.name,
    );
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(IntegrationWithToken { integration, token }))
}

/// Xoá Integration kèm alert và snapshot của nó; nhóm mở còn lại được hệ thống resolve ở lượt quét kế tiếp.
pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let current = fetch_one(&mut tx, id, false).await?;
    let result = sqlx::query("DELETE FROM integrations WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy Integration.".to_owned()));
    }
    let entry = Entry::web(user.id, "integration.delete", "integration", id, &current.name).changes(audit::diff(
        Some(&audit::json_of(&current)),
        None,
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
