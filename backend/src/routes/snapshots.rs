//! Snapshot đã nhận: GET /api/snapshots, GET /api/snapshots/{id}, POST /api/snapshots/{id}/replay (Admin).
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::worker::CHANNEL;
use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    integration_id: Option<Uuid>,
    status: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDto {
    id: i64,
    integration_id: Uuid,
    integration_name: String,
    received_at: DateTime<Utc>,
    group_key: Option<String>,
    alert_count: Option<i32>,
    status: String,
    error: Option<String>,
    processed_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_SNAPSHOT: &str = "SELECT s.id, s.integration_id, i.name AS integration_name, s.received_at, s.group_key, \
     s.alert_count, s.status, s.error, s.processed_at FROM snapshots s JOIN integrations i ON i.id = s.integration_id";

fn push_filters(qb: &mut QueryBuilder<Postgres>, q: &ListQuery) {
    qb.push(" WHERE TRUE");
    if let Some(id) = q.integration_id {
        qb.push(" AND s.integration_id = ").push_bind(id);
    }
    if let Some(status) = q.status.as_ref().filter(|s| !s.is_empty()) {
        qb.push(" AND s.status = ").push_bind(status.clone());
    }
}

pub async fn list(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Page<SnapshotDto>>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 500);

    let mut count = QueryBuilder::new("SELECT COUNT(*) FROM snapshots s");
    push_filters(&mut count, &q);
    let total: i64 = count.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::new(SELECT_SNAPSHOT);
    push_filters(&mut qb, &q);
    qb.push(" ORDER BY s.id DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind((page - 1) * page_size);
    let items = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(Page { items, total }))
}

#[derive(Serialize)]
pub struct SnapshotDetails {
    #[serde(flatten)]
    snapshot: SnapshotDto,
    body: String,
}

pub async fn details(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<SnapshotDetails>> {
    let snapshot: SnapshotDto = sqlx::query_as(AssertSqlSafe(format!("{SELECT_SNAPSHOT} WHERE s.id = $1")))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy snapshot.".to_owned()))?;
    let body: String = sqlx::query_scalar("SELECT body FROM snapshots WHERE id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(SnapshotDetails { snapshot, body }))
}

/// Đưa snapshot về `pending` để worker xử lý lại (vd sau khi sửa lỗi). Xử lý lặp lại không đổi kết quả.
pub async fn replay(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<SnapshotDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let result =
        sqlx::query("UPDATE snapshots SET status = 'pending', error = NULL, processed_at = NULL WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound("Không tìm thấy snapshot.".to_owned()));
    }
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANNEL)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::web(user.id, "snapshot.replay", "snapshot", id, format!("#{id}"));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    let snapshot = sqlx::query_as(AssertSqlSafe(format!("{SELECT_SNAPSHOT} WHERE s.id = $1")))
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(snapshot))
}
