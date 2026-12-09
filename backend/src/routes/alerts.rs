//! GET /api/alerts, GET /api/alerts/summary, GET /api/alerts/{id}.
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// firing | resolved
    status: Option<String>,
    severity: Option<String>,
    source_id: Option<Uuid>,
    namespace: Option<String>,
    /// Tìm theo alertname / namespace / instance.
    q: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AlertDto {
    id: Uuid,
    source_id: Uuid,
    source_name: String,
    source_kind: String,
    fingerprint: String,
    alertname: String,
    severity: Option<String>,
    namespace: Option<String>,
    instance: Option<String>,
    status: String,
    labels: DbJson<Value>,
    annotations: DbJson<Value>,
    generator_url: Option<String>,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    last_received_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

const SELECT_ALERT: &str = "SELECT a.id, a.source_id, s.name AS source_name, s.kind AS source_kind, a.fingerprint, \
     a.alertname, a.severity, a.namespace, a.instance, a.status, a.labels, a.annotations, a.generator_url, \
     a.starts_at, a.ends_at, a.last_received_at \
     FROM alerts a JOIN sources s ON s.id = a.source_id";

fn push_filters(qb: &mut QueryBuilder<'_, Postgres>, q: &ListQuery) {
    qb.push(" WHERE TRUE");
    if let Some(status) = q.status.as_ref().filter(|v| !v.is_empty()) {
        qb.push(" AND a.status = ").push_bind(status.clone());
    }
    if let Some(severity) = q.severity.as_ref().filter(|v| !v.is_empty()) {
        qb.push(" AND a.severity = ").push_bind(severity.to_lowercase());
    }
    if let Some(source_id) = q.source_id {
        qb.push(" AND a.source_id = ").push_bind(source_id);
    }
    if let Some(namespace) = q.namespace.as_ref().filter(|v| !v.is_empty()) {
        qb.push(" AND a.namespace = ").push_bind(namespace.clone());
    }
    if let Some(text) = q.q.as_ref().map(|v| v.trim()).filter(|v| !v.is_empty()) {
        let like = format!("%{text}%");
        qb.push(" AND (a.alertname ILIKE ")
            .push_bind(like.clone())
            .push(" OR a.namespace ILIKE ")
            .push_bind(like.clone())
            .push(" OR a.instance ILIKE ")
            .push_bind(like)
            .push(")");
    }
}

pub async fn list(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Page<AlertDto>>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 500);

    let mut count = QueryBuilder::new("SELECT COUNT(*) FROM alerts a");
    push_filters(&mut count, &q);
    let total: i64 = count.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::new(SELECT_ALERT);
    push_filters(&mut qb, &q);
    qb.push(" ORDER BY (a.status = 'firing') DESC, a.last_received_at DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind((page - 1) * page_size);
    let items: Vec<AlertDto> = qb.build_query_as().fetch_all(&state.pool).await?;

    Ok(Json(Page { items, total }))
}

// ----------------------------------------------------------------------

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Totals {
    firing: i64,
    critical: i64,
    warning: i64,
    resolved_24h: i64,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct SourceCount {
    id: Uuid,
    name: String,
    kind: String,
    firing: i64,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct NameCount {
    name: String,
    firing: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    totals: Totals,
    by_source: Vec<SourceCount>,
    by_severity: Vec<NameCount>,
    top_alerts: Vec<NameCount>,
}

pub async fn summary(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Summary>> {
    let totals: Totals = sqlx::query_as(
        "SELECT \
           COUNT(*) FILTER (WHERE status = 'firing') AS firing, \
           COUNT(*) FILTER (WHERE status = 'firing' AND severity = 'critical') AS critical, \
           COUNT(*) FILTER (WHERE status = 'firing' AND severity = 'warning') AS warning, \
           COUNT(*) FILTER (WHERE status = 'resolved' AND ends_at > now() - interval '24 hours') AS resolved_24h \
         FROM alerts",
    )
    .fetch_one(&state.pool)
    .await?;

    let by_source: Vec<SourceCount> = sqlx::query_as(
        "SELECT s.id, s.name, s.kind, COUNT(a.id) FILTER (WHERE a.status = 'firing') AS firing \
         FROM sources s LEFT JOIN alerts a ON a.source_id = s.id \
         GROUP BY s.id ORDER BY firing DESC, s.name",
    )
    .fetch_all(&state.pool)
    .await?;

    let by_severity: Vec<NameCount> = sqlx::query_as(
        "SELECT COALESCE(severity, 'none') AS name, COUNT(*) AS firing \
         FROM alerts WHERE status = 'firing' GROUP BY 1 ORDER BY firing DESC",
    )
    .fetch_all(&state.pool)
    .await?;

    let top_alerts: Vec<NameCount> = sqlx::query_as(
        "SELECT alertname AS name, COUNT(*) AS firing \
         FROM alerts WHERE status = 'firing' GROUP BY alertname ORDER BY firing DESC LIMIT 10",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(Summary {
        totals,
        by_source,
        by_severity,
        top_alerts,
    }))
}

// ----------------------------------------------------------------------

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct EventDto {
    status: String,
    received_at: DateTime<Utc>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertDetails {
    #[serde(flatten)]
    alert: AlertDto,
    events: Vec<EventDto>,
}

pub async fn details(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AlertDetails>> {
    let alert: AlertDto = sqlx::query_as(&format!("{SELECT_ALERT} WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy cảnh báo.".to_owned()))?;

    let events: Vec<EventDto> = sqlx::query_as(
        "SELECT status, received_at FROM alert_events WHERE alert_id = $1 ORDER BY received_at DESC LIMIT 100",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(AlertDetails { alert, events }))
}
