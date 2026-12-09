//! POST /api/webhook/alertmanager — Alertmanager gửi về với `Authorization: Bearer <token của nguồn>`.
//!
//! Cấu hình phía Alertmanager:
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
use crate::alertmanager::{Normalized, WebhookPayload};
use crate::auth::{bearer, hash_token};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

pub async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<WebhookPayload>,
) -> AppResult<Json<Value>> {
    let token = bearer(&headers)
        .ok_or_else(|| AppError::Unauthorized("Thiếu token nguồn.".to_owned()))?;

    let source: Option<(Uuid, bool)> =
        sqlx::query_as("SELECT id, enabled FROM sources WHERE token_hash = $1")
            .bind(hash_token(token))
            .fetch_optional(&state.pool)
            .await?;
    let (source_id, enabled) =
        source.ok_or_else(|| AppError::Unauthorized("Token nguồn không hợp lệ.".to_owned()))?;
    if !enabled {
        return Err(AppError::Forbidden);
    }

    // Cả lô trong một transaction: Alertmanager nhận lỗi thì gửi lại cả lô, upsert nên không trùng.
    let mut tx = state.pool.begin().await?;
    for alert in &payload.alerts {
        upsert(&mut tx, source_id, &alert.normalize()).await?;
    }
    sqlx::query("UPDATE sources SET last_received_at = now() WHERE id = $1")
        .bind(source_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    tracing::debug!(%source_id, count = payload.alerts.len(), "webhook received");
    Ok(Json(json!({ "received": payload.alerts.len() })))
}

async fn upsert(tx: &mut Transaction<'_, Postgres>, source_id: Uuid, n: &Normalized<'_>) -> AppResult<()> {
    let alert_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO alerts (id, source_id, fingerprint, alertname, severity, namespace, instance, status,
                            labels, annotations, generator_url, starts_at, ends_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
        ON CONFLICT (source_id, fingerprint, starts_at) DO UPDATE SET
            alertname        = EXCLUDED.alertname,
            severity         = EXCLUDED.severity,
            namespace        = EXCLUDED.namespace,
            instance         = EXCLUDED.instance,
            status           = EXCLUDED.status,
            labels           = EXCLUDED.labels,
            annotations      = EXCLUDED.annotations,
            generator_url    = EXCLUDED.generator_url,
            ends_at          = EXCLUDED.ends_at,
            last_received_at = now(),
            updated_at       = now()
        RETURNING id
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(source_id)
    .bind(&n.fingerprint)
    .bind(&n.alertname)
    .bind(&n.severity)
    .bind(&n.namespace)
    .bind(&n.instance)
    .bind(n.status)
    .bind(DbJson(&n.alert.labels))
    .bind(DbJson(&n.alert.annotations))
    .bind(&n.alert.generator_url)
    .bind(n.alert.starts_at)
    .bind(n.ends_at)
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query("INSERT INTO alert_events (alert_id, status) VALUES ($1, $2)")
        .bind(alert_id)
        .bind(n.status)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
