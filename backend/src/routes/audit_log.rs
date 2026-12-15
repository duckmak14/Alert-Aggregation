//! GET /api/audit-log (Admin): xem Audit log, mới nhất trước. Không có API sửa / xoá. Xem design/plans/audit-log.md.
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    actor_id: Option<Uuid>,
    target_type: Option<String>,
    target_id: Option<String>,
    action: Option<String>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    page: Option<i64>,
    page_size: Option<i64>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryDto {
    id: i64,
    at: DateTime<Utc>,
    actor_id: Option<Uuid>,
    actor_label: String,
    source: String,
    action: String,
    target_type: String,
    target_id: Option<String>,
    target_label: Option<String>,
    changes: DbJson<Value>,
}

#[derive(Serialize)]
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

const SELECT_ENTRY: &str =
    "SELECT id, at, actor_id, actor_label, source, action, target_type, target_id, target_label, \
     changes FROM audit_log";

fn push_filters(qb: &mut QueryBuilder<Postgres>, q: &ListQuery) {
    let non_empty = |s: &Option<String>| s.clone().filter(|s| !s.is_empty());
    qb.push(" WHERE TRUE");
    if let Some(id) = q.actor_id {
        qb.push(" AND actor_id = ").push_bind(id);
    }
    if let Some(t) = non_empty(&q.target_type) {
        qb.push(" AND target_type = ").push_bind(t);
    }
    if let Some(t) = non_empty(&q.target_id) {
        qb.push(" AND target_id = ").push_bind(t);
    }
    if let Some(a) = non_empty(&q.action) {
        qb.push(" AND action = ").push_bind(a);
    }
    if let Some(from) = q.from {
        qb.push(" AND at >= ").push_bind(from);
    }
    if let Some(to) = q.to {
        qb.push(" AND at < ").push_bind(to);
    }
}

pub async fn list(
    user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Page<AuditEntryDto>>> {
    user.require_admin()?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 500);

    let mut count = QueryBuilder::new("SELECT COUNT(*) FROM audit_log");
    push_filters(&mut count, &q);
    let total: i64 = count.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::new(SELECT_ENTRY);
    push_filters(&mut qb, &q);
    qb.push(" ORDER BY at DESC, id DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind((page - 1) * page_size);
    let items = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(Page { items, total }))
}
