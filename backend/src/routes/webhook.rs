//! POST /api/webhook/alertmanager — Alertmanager gửi về với `Authorization: Bearer <token của Integration>`.
//! Lưu nguyên body thành Snapshot rồi trả 202; worker xử lý sau (store-then-process).
//!
//! ```yaml
//! receivers:
//!   - name: alert-aggregation
//!     webhook_configs:
//!       - url: https://<alert-api>/api/webhook/alertmanager
//!         send_resolved: true
//!         http_config:
//!           authorization:
//!             credentials: <token>
//! ```
use crate::auth::{bearer, hash_token};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::worker::CHANNEL;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde_json::{json, Value};
use uuid::Uuid;

pub async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<(StatusCode, Json<Value>)> {
    let token = bearer(&headers)
        .ok_or_else(|| AppError::Unauthorized("Thiếu token Integration.".to_owned()))?;
    let integration: Option<(Uuid, bool)> =
        sqlx::query_as("SELECT id, enabled FROM integrations WHERE token_hash = $1")
            .bind(hash_token(token))
            .fetch_optional(&state.pool)
            .await?;
    let (integration_id, enabled) = integration
        .ok_or_else(|| AppError::Unauthorized("Token Integration không hợp lệ.".to_owned()))?;
    if !enabled {
        return Err(AppError::Forbidden);
    }

    // Postgres TEXT không nhận ký tự NUL.
    let text = String::from_utf8_lossy(&body).replace('\0', "");
    // Chỉ để hiển thị danh sách; body hỏng vẫn được lưu và worker đánh dấu failed.
    let peek: Option<Value> = serde_json::from_str(&text).ok();
    let group_key = peek
        .as_ref()
        .and_then(|v| v.get("groupKey"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let alert_count = peek
        .as_ref()
        .and_then(|v| v.get("alerts"))
        .and_then(Value::as_array)
        .map(|a| a.len() as i32);

    let mut tx = state.pool.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO snapshots (integration_id, body, group_key, alert_count) VALUES ($1, $2, $3, $4) RETURNING id",
    )
    .bind(integration_id)
    .bind(&text)
    .bind(group_key)
    .bind(alert_count)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE integrations SET last_received_at = now() WHERE id = $1")
        .bind(integration_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANNEL)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok((StatusCode::ACCEPTED, Json(json!({ "snapshotId": id }))))
}
