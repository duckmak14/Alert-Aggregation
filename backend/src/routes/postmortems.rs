//! Sau sự cố (L3 giai đoạn 3): postmortem của Incident, việc cần làm, thống kê theo tháng, xuất Markdown.
//! GET/PUT /api/incidents/{id}/postmortem, POST .../postmortem/{publish|unpublish|actions},
//! GET /api/incidents/{id}/postmortem.md, PATCH/DELETE /api/postmortem-actions/{id}, GET /api/postmortem-actions,
//! GET /api/incidents/stats. Mọi người đăng nhập thao tác được; lệnh ghi chạy dưới `groups::lock` như các lệnh Incident.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::incidents::{self as core, MAX_TITLE};
use crate::routes::destinations::double_option;
use crate::routes::incidents::{fetch_one, lock_incident};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, PgConnection};
use std::fmt::Write as _;
use uuid::Uuid;

/// Độ dài tối đa mỗi ô văn bản của postmortem (ký tự).
pub const MAX_SECTION: usize = 20_000;
/// Sửa liên tiếp của cùng một người trong khoảng này chỉ ghi một sự kiện `postmortem_updated`.
const MERGE_MINUTES: i64 = 10;
/// Số tháng thống kê tối đa.
const MAX_MONTHS: i64 = 24;
/// Múi giờ chia tháng / ngày (Việt Nam không có giờ mùa hè).
const TZ: &str = "Asia/Ho_Chi_Minh";

fn vn() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset hợp lệ")
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PostmortemDto {
    incident_id: Uuid,
    summary: String,
    impact: String,
    root_cause: String,
    what_went_well: String,
    what_went_wrong: String,
    /// `draft` | `published`.
    status: String,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_by_name: Option<String>,
    updated_at: DateTime<Utc>,
    published_at: Option<DateTime<Utc>>,
}

const SELECT_POSTMORTEM: &str = "SELECT p.incident_id, p.summary, p.impact, p.root_cause, p.what_went_well, \
     p.what_went_wrong, p.status, cu.display_name AS created_by_name, p.created_at, \
     uu.display_name AS updated_by_name, p.updated_at, p.published_at \
     FROM postmortems p LEFT JOIN users cu ON cu.id = p.created_by LEFT JOIN users uu ON uu.id = p.updated_by \
     WHERE p.incident_id = $1";

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ActionDto {
    id: Uuid,
    incident_id: Uuid,
    incident_number: i64,
    incident_title: String,
    title: String,
    owner_id: Option<Uuid>,
    owner_name: Option<String>,
    due_date: Option<NaiveDate>,
    done_at: Option<DateTime<Utc>>,
    /// Chưa xong và hạn trước hôm nay (giờ Việt Nam).
    overdue: bool,
    created_at: DateTime<Utc>,
}

fn select_actions(filter: &str) -> String {
    format!(
        "SELECT a.id, a.incident_id, i.number AS incident_number, i.title AS incident_title, a.title, a.owner_id, \
           u.display_name AS owner_name, a.due_date, a.done_at, \
           COALESCE(a.done_at IS NULL AND a.due_date < (now() AT TIME ZONE '{TZ}')::date, FALSE) AS overdue, a.created_at \
         FROM postmortem_actions a JOIN incidents i ON i.id = a.incident_id LEFT JOIN users u ON u.id = a.owner_id \
         WHERE {filter}"
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmortemDetails {
    #[serde(flatten)]
    postmortem: PostmortemDto,
    actions: Vec<ActionDto>,
}

async fn load(conn: &mut PgConnection, id: Uuid) -> AppResult<PostmortemDetails> {
    let postmortem: PostmortemDto = sqlx::query_as(SELECT_POSTMORTEM)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Incident chưa có postmortem.".to_owned()))?;
    let actions = sqlx::query_as(sqlx::AssertSqlSafe(select_actions(
        "a.incident_id = $1 ORDER BY a.created_at, a.id",
    )))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(PostmortemDetails { postmortem, actions })
}

pub async fn get(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<PostmortemDetails>> {
    let mut conn = state.pool.acquire().await?;
    fetch_one(&mut conn, id).await?;
    Ok(Json(load(&mut conn, id).await?))
}

fn entry(user: &CurrentUser, action: &'static str, id: Uuid, number: i64) -> Entry {
    Entry::user(user, action, "incident", id, format!("INC-{number}"))
}

/// Ô văn bản: bỏ khoảng trắng đầu / cuối, giới hạn độ dài. Rỗng được.
fn section(value: &str, what: &str) -> AppResult<String> {
    let value = value.trim();
    if value.chars().count() > MAX_SECTION {
        return Err(core::bad(format!("{what} không quá {MAX_SECTION} ký tự.")));
    }
    Ok(value.to_owned())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmortemInput {
    summary: Option<String>,
    impact: Option<String>,
    root_cause: Option<String>,
    what_went_well: Option<String>,
    what_went_wrong: Option<String>,
    /// Thời điểm sự cố bắt đầu; không được sau lúc khai báo.
    started_at: Option<DateTime<Utc>>,
}

/// Các ô văn bản: (tên cột, tên trường JSON, tên hiển thị).
const SECTIONS: [(&str, &str, &str); 5] = [
    ("summary", "summary", "Tóm tắt"),
    ("impact", "impact", "Ảnh hưởng"),
    ("root_cause", "rootCause", "Nguyên nhân"),
    ("what_went_well", "whatWentWell", "Điều làm tốt"),
    ("what_went_wrong", "whatWentWrong", "Điều chưa tốt"),
];

impl PostmortemInput {
    fn value(&self, column: &str) -> Option<&String> {
        match column {
            "summary" => self.summary.as_ref(),
            "impact" => self.impact.as_ref(),
            "root_cause" => self.root_cause.as_ref(),
            "what_went_well" => self.what_went_well.as_ref(),
            _ => self.what_went_wrong.as_ref(),
        }
    }
}

fn sections_of(p: &PostmortemDto) -> [(&'static str, &str); 5] {
    [
        ("summary", p.summary.as_str()),
        ("impact", p.impact.as_str()),
        ("root_cause", p.root_cause.as_str()),
        ("what_went_well", p.what_went_well.as_str()),
        ("what_went_wrong", p.what_went_wrong.as_str()),
    ]
}

/// Tạo hoặc sửa postmortem (và thời điểm bắt đầu sự cố).
pub async fn put(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<PostmortemInput>,
) -> AppResult<Json<PostmortemDetails>> {
    let mut values: Vec<(&str, &str, String)> = Vec::new();
    for (column, field, what) in SECTIONS {
        if let Some(v) = body.value(column) {
            values.push((column, field, section(v, what)?));
        }
    }

    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    let before_incident = fetch_one(&mut tx, id).await?;
    let before: Option<PostmortemDto> = sqlx::query_as(SELECT_POSTMORTEM)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let mut changes = serde_json::Map::new();

    if before.is_none() {
        sqlx::query("INSERT INTO postmortems (incident_id, created_by, updated_by) VALUES ($1, $2, $2)")
            .bind(id)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        core::event(&mut tx, id, "postmortem_created", false, Some(user.id), json!({})).await?;
    }
    let old: Vec<(&str, String)> = match &before {
        Some(p) => sections_of(p).iter().map(|(c, v)| (*c, (*v).to_owned())).collect(),
        None => Vec::new(),
    };
    let mut changed_fields = Vec::new();
    for (column, field, value) in &values {
        let previous = old
            .iter()
            .find(|(c, _)| c == column)
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        if previous == value {
            continue;
        }
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE postmortems SET {column} = $2 WHERE incident_id = $1"
        )))
        .bind(id)
        .bind(value)
        .execute(&mut *tx)
        .await?;
        changes.insert((*field).to_owned(), json!({ "from": previous, "to": value }));
        changed_fields.push(*field);
    }

    if let Some(started) = body.started_at
        && started != before_incident.started_at
    {
        if started > before_incident.declared_at {
            return Err(core::bad("Thời điểm bắt đầu không được sau lúc khai báo."));
        }
        sqlx::query("UPDATE incidents SET started_at = $2 WHERE id = $1")
            .bind(id)
            .bind(started)
            .execute(&mut *tx)
            .await?;
        let detail = json!({ "from": before_incident.started_at, "to": started });
        core::event(&mut tx, id, "started_at_changed", false, Some(user.id), detail).await?;
        changes.insert(
            "startedAt".to_owned(),
            json!({ "from": before_incident.started_at, "to": started }),
        );
    }

    if !changed_fields.is_empty() {
        sqlx::query("UPDATE postmortems SET updated_by = $2, updated_at = now() WHERE incident_id = $1")
            .bind(id)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        if before.is_some() && !recently_updated_by(&mut tx, id, user.id).await? {
            let detail = json!({ "fields": changed_fields });
            core::event(&mut tx, id, "postmortem_updated", false, Some(user.id), detail).await?;
        }
    }

    let action = if before.is_none() {
        "postmortem.create"
    } else {
        "postmortem.update"
    };
    if before.is_none() || !changes.is_empty() {
        let entry = entry(&user, action, id, incident.number).changes(Value::Object(changes));
        audit::record(&mut tx, &entry).await?;
    }
    let details = load(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Sự kiện gần nhất của Incident là `postmortem_updated` / `_created` của cùng người trong `MERGE_MINUTES` phút.
async fn recently_updated_by(conn: &mut PgConnection, id: Uuid, actor: Uuid) -> AppResult<bool> {
    let last: Option<(String, Option<Uuid>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT kind, actor_id, at FROM incident_events WHERE incident_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(matches!(last, Some((kind, Some(a), at))
        if (kind == "postmortem_updated" || kind == "postmortem_created")
            && a == actor
            && Utc::now() - at < Duration::minutes(MERGE_MINUTES)))
}

async fn require_postmortem(conn: &mut PgConnection, id: Uuid) -> AppResult<String> {
    sqlx::query_scalar("SELECT status FROM postmortems WHERE incident_id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Incident chưa có postmortem.".to_owned()))
}

/// Công bố: Incident phải đã Resolved. Gửi một reply vào luồng Telegram của Incident.
pub async fn publish(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<PostmortemDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    let status = require_postmortem(&mut tx, id).await?;
    if status == "published" {
        return Err(AppError::Conflict("Postmortem đã công bố.".to_owned()));
    }
    let current = fetch_one(&mut tx, id).await?;
    if current.status != "resolved" {
        return Err(AppError::Conflict(format!(
            "INC-{} chưa xử lý xong, chưa công bố postmortem được.",
            incident.number
        )));
    }
    let summary: String = sqlx::query_scalar(
        "UPDATE postmortems SET status = 'published', published_at = now(), updated_by = $2, \
           updated_at = now() WHERE incident_id = $1 RETURNING summary",
    )
    .bind(id)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    core::event(
        &mut tx,
        id,
        "postmortem_published",
        true,
        Some(user.id),
        json!({ "summary": summary }),
    )
    .await?;
    let entry = entry(&user, "postmortem.publish", id, incident.number)
        .changes(json!({ "status": { "from": "draft", "to": "published" } }));
    audit::record(&mut tx, &entry).await?;
    let details = load(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Về nháp.
pub async fn unpublish(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<PostmortemDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    if require_postmortem(&mut tx, id).await? != "published" {
        return Err(AppError::Conflict("Postmortem đang là nháp.".to_owned()));
    }
    sqlx::query(
        "UPDATE postmortems SET status = 'draft', published_at = NULL, updated_by = $2, updated_at = now() \
         WHERE incident_id = $1",
    )
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    core::event(&mut tx, id, "postmortem_unpublished", false, Some(user.id), json!({})).await?;
    let entry = entry(&user, "postmortem.unpublish", id, incident.number)
        .changes(json!({ "status": { "from": "published", "to": "draft" } }));
    audit::record(&mut tx, &entry).await?;
    let details = load(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

async fn owner_name(conn: &mut PgConnection, id: Uuid) -> AppResult<String> {
    sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1 AND disabled_at IS NULL")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| core::bad("Người phụ trách không tồn tại hoặc đã bị khoá."))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionInput {
    title: String,
    owner_id: Option<Uuid>,
    due_date: Option<NaiveDate>,
}

pub async fn add_action(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ActionInput>,
) -> AppResult<(StatusCode, Json<PostmortemDetails>)> {
    let title = core::text(&body.title, MAX_TITLE, "Việc cần làm")?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    require_postmortem(&mut tx, id).await?;
    let owner = match body.owner_id {
        Some(o) => Some(owner_name(&mut tx, o).await?),
        None => None,
    };
    let action_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO postmortem_actions (id, incident_id, title, owner_id, due_date, created_by) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(action_id)
    .bind(id)
    .bind(&title)
    .bind(body.owner_id)
    .bind(body.due_date)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let detail = json!({ "actionId": action_id, "title": title, "ownerName": owner, "dueDate": body.due_date });
    core::event(&mut tx, id, "action_added", false, Some(user.id), detail).await?;
    let entry = entry(&user, "postmortem.action_add", id, incident.number)
        .changes(json!({ "action": { "to": { "title": title, "owner": owner, "dueDate": body.due_date } } }));
    audit::record(&mut tx, &entry).await?;
    let details = load(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(details)))
}

#[derive(FromRow)]
struct ActionRow {
    incident_id: Uuid,
    title: String,
    owner_id: Option<Uuid>,
    owner_name: Option<String>,
    due_date: Option<NaiveDate>,
    done_at: Option<DateTime<Utc>>,
}

/// Khoá Incident của việc (dưới `groups::lock`) rồi đọc việc.
async fn lock_action(conn: &mut PgConnection, action_id: Uuid) -> AppResult<(ActionRow, i64)> {
    let incident_id: Uuid = sqlx::query_scalar("SELECT incident_id FROM postmortem_actions WHERE id = $1")
        .bind(action_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy việc cần làm.".to_owned()))?;
    let incident = lock_incident(conn, incident_id).await?;
    let row: ActionRow = sqlx::query_as(
        "SELECT a.incident_id, a.title, a.owner_id, u.display_name AS owner_name, a.due_date, a.done_at \
         FROM postmortem_actions a LEFT JOIN users u ON u.id = a.owner_id WHERE a.id = $1 FOR UPDATE OF a",
    )
    .bind(action_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound("Không tìm thấy việc cần làm.".to_owned()))?;
    Ok((row, incident.number))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionPatch {
    title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    owner_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    due_date: Option<Option<NaiveDate>>,
    done: Option<bool>,
}

pub async fn update_action(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(action_id): Path<Uuid>,
    Json(body): Json<ActionPatch>,
) -> AppResult<Json<ActionDto>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let (row, number) = lock_action(&mut tx, action_id).await?;
    let id = row.incident_id;
    let mut changes = serde_json::Map::new();

    if let Some(title) = body.title.as_deref() {
        let title = core::text(title, MAX_TITLE, "Việc cần làm")?;
        if title != row.title {
            sqlx::query("UPDATE postmortem_actions SET title = $2 WHERE id = $1")
                .bind(action_id)
                .bind(&title)
                .execute(&mut *tx)
                .await?;
            changes.insert("title".to_owned(), json!({ "from": row.title, "to": title }));
        }
    }
    if let Some(owner) = body.owner_id
        && owner != row.owner_id
    {
        let name = match owner {
            Some(o) => Some(owner_name(&mut tx, o).await?),
            None => None,
        };
        sqlx::query("UPDATE postmortem_actions SET owner_id = $2 WHERE id = $1")
            .bind(action_id)
            .bind(owner)
            .execute(&mut *tx)
            .await?;
        changes.insert("owner".to_owned(), json!({ "from": row.owner_name, "to": name }));
    }
    if let Some(due) = body.due_date
        && due != row.due_date
    {
        sqlx::query("UPDATE postmortem_actions SET due_date = $2 WHERE id = $1")
            .bind(action_id)
            .bind(due)
            .execute(&mut *tx)
            .await?;
        changes.insert("dueDate".to_owned(), json!({ "from": row.due_date, "to": due }));
    }
    if let Some(done) = body.done
        && done != row.done_at.is_some()
    {
        sqlx::query("UPDATE postmortem_actions SET done_at = CASE WHEN $2 THEN now() END WHERE id = $1")
            .bind(action_id)
            .bind(done)
            .execute(&mut *tx)
            .await?;
        let kind = if done { "action_done" } else { "action_reopened" };
        let detail = json!({ "actionId": action_id, "title": row.title });
        core::event(&mut tx, id, kind, false, Some(user.id), detail).await?;
        changes.insert("done".to_owned(), json!({ "from": !done, "to": done }));
    }

    if !changes.is_empty() {
        let mut changes = Value::Object(changes);
        changes["action"] = json!({ "to": row.title });
        let entry = entry(&user, "postmortem.action_update", id, number).changes(changes);
        audit::record(&mut tx, &entry).await?;
    }
    let dto = sqlx::query_as(sqlx::AssertSqlSafe(select_actions("a.id = $1")))
        .bind(action_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(dto))
}

pub async fn remove_action(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(action_id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let (row, number) = lock_action(&mut tx, action_id).await?;
    if row.done_at.is_some() {
        return Err(AppError::Conflict("Không xoá được việc đã xong.".to_owned()));
    }
    sqlx::query("DELETE FROM postmortem_actions WHERE id = $1")
        .bind(action_id)
        .execute(&mut *tx)
        .await?;
    let detail = json!({ "actionId": action_id, "title": row.title });
    core::event(&mut tx, row.incident_id, "action_removed", false, Some(user.id), detail).await?;
    let entry = entry(&user, "postmortem.action_remove", row.incident_id, number).changes(
        json!({ "action": { "from": { "title": row.title, "owner": row.owner_name, "dueDate": row.due_date } } }),
    );
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ActionQuery {
    /// `me` (mặc định) hoặc `all`.
    owner: Option<String>,
    /// `open` (mặc định), `overdue`, `done`, `all`.
    status: Option<String>,
}

/// Việc cần làm (tối đa 500), việc quá hạn và gần hạn trước.
pub async fn list_actions(
    user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ActionQuery>,
) -> AppResult<Json<Vec<ActionDto>>> {
    let mut filter = String::from("TRUE");
    match q.owner.as_deref().unwrap_or("me") {
        "me" => filter.push_str(" AND a.owner_id = $1"),
        "all" => filter.push_str(" AND $1::uuid IS NOT NULL"),
        other => return Err(core::bad(format!("owner không hợp lệ: {other}"))),
    }
    match q.status.as_deref().unwrap_or("open") {
        "open" => filter.push_str(" AND a.done_at IS NULL"),
        "overdue" => {
            let _ = write!(
                filter,
                " AND a.done_at IS NULL AND a.due_date < (now() AT TIME ZONE '{TZ}')::date"
            );
        }
        "done" => filter.push_str(" AND a.done_at IS NOT NULL"),
        "all" => {}
        other => return Err(core::bad(format!("status không hợp lệ: {other}"))),
    }
    filter.push_str(" ORDER BY (a.done_at IS NOT NULL), a.due_date NULLS LAST, a.created_at LIMIT 500");
    let items = sqlx::query_as(sqlx::AssertSqlSafe(select_actions(&filter)))
        .bind(user.id)
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
pub struct StatsQuery {
    months: Option<i64>,
}

#[derive(Serialize)]
pub struct Durations {
    avg: Option<f64>,
    p50: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthStats {
    /// `YYYY-MM` theo giờ Việt Nam, theo ngày khai báo.
    month: String,
    total: i64,
    sev1: i64,
    sev2: i64,
    sev3: i64,
    sev4: i64,
    /// Incident đã Resolved (có MTTR).
    resolved: i64,
    mtta_seconds: Durations,
    mttr_seconds: Durations,
    missing_postmortems: i64,
}

#[derive(FromRow)]
struct MonthRow {
    month: String,
    total: i64,
    sev1: i64,
    sev2: i64,
    sev3: i64,
    sev4: i64,
    resolved: i64,
    mtta_avg: Option<f64>,
    mtta_p50: Option<f64>,
    mttr_avg: Option<f64>,
    mttr_p50: Option<f64>,
    missing: i64,
}

/// Thống kê theo tháng, tháng mới nhất trước. MTTA = khai báo − bắt đầu, MTTR = Resolved − bắt đầu.
pub async fn stats(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> AppResult<Json<Vec<MonthStats>>> {
    let months = q.months.unwrap_or(6).clamp(1, MAX_MONTHS);
    let rows: Vec<MonthRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH m AS ( \
           SELECT generate_series(date_trunc('month', now() AT TIME ZONE '{TZ}') - make_interval(months => $1 - 1), \
                                  date_trunc('month', now() AT TIME ZONE '{TZ}'), interval '1 month') AS month), \
         x AS ( \
           SELECT date_trunc('month', i.declared_at AT TIME ZONE '{TZ}') AS month, i.severity, \
             EXTRACT(EPOCH FROM i.declared_at - COALESCE(i.started_at, i.declared_at))::float8 AS tta, \
             CASE WHEN i.status = 'resolved' \
               THEN EXTRACT(EPOCH FROM i.resolved_at - COALESCE(i.started_at, i.declared_at))::float8 END AS ttr, \
             {missing} AS missing \
           FROM incidents i) \
         SELECT to_char(m.month, 'YYYY-MM') AS month, COUNT(x.severity) AS total, \
           COUNT(*) FILTER (WHERE x.severity = 'sev1') AS sev1, COUNT(*) FILTER (WHERE x.severity = 'sev2') AS sev2, \
           COUNT(*) FILTER (WHERE x.severity = 'sev3') AS sev3, COUNT(*) FILTER (WHERE x.severity = 'sev4') AS sev4, \
           COUNT(x.ttr) AS resolved, \
           AVG(x.tta) AS mtta_avg, percentile_cont(0.5) WITHIN GROUP (ORDER BY x.tta) AS mtta_p50, \
           AVG(x.ttr) AS mttr_avg, percentile_cont(0.5) WITHIN GROUP (ORDER BY x.ttr) AS mttr_p50, \
           COUNT(*) FILTER (WHERE x.missing) AS missing \
         FROM m LEFT JOIN x ON x.month = m.month GROUP BY m.month ORDER BY m.month DESC",
        missing = crate::routes::incidents::MISSING_POSTMORTEM,
    )))
    .bind(months as i32)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| MonthStats {
                month: r.month,
                total: r.total,
                sev1: r.sev1,
                sev2: r.sev2,
                sev3: r.sev3,
                sev4: r.sev4,
                resolved: r.resolved,
                mtta_seconds: Durations {
                    avg: r.mtta_avg,
                    p50: r.mtta_p50,
                },
                mttr_seconds: Durations {
                    avg: r.mttr_avg,
                    p50: r.mttr_p50,
                },
                missing_postmortems: r.missing,
            })
            .collect(),
    ))
}

// ---- Xuất Markdown ----

pub struct MdIncident {
    pub number: i64,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub commander_name: Option<String>,
    pub started_at: DateTime<Utc>,
    pub declared_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub published_at: Option<DateTime<Utc>>,
    pub postmortem_status: String,
}

pub struct MdAction {
    pub title: String,
    pub owner_name: Option<String>,
    pub due_date: Option<NaiveDate>,
    pub done: bool,
}

pub struct MdUpdate {
    pub at: DateTime<Utc>,
    pub actor_name: Option<String>,
    pub text: String,
    /// Trạng thái mới nếu cập nhật có đổi trạng thái.
    pub status: Option<String>,
}

/// "1 giờ 5 phút", "3 phút", "45 giây", "2 ngày 3 giờ".
pub fn duration_text(seconds: i64) -> String {
    let s = seconds.max(0);
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{s} giây"),
        (0, 0, m) => format!("{m} phút"),
        (0, h, 0) => format!("{h} giờ"),
        (0, h, m) => format!("{h} giờ {m} phút"),
        (d, 0, _) => format!("{d} ngày"),
        (d, h, _) => format!("{d} ngày {h} giờ"),
    }
}

fn time(at: DateTime<Utc>) -> String {
    at.with_timezone(&vn()).format("%d/%m/%Y %H:%M").to_string()
}

/// Một dòng trong ô bảng Markdown: bỏ xuống dòng, thoát `|`.
fn cell(value: &str) -> String {
    value.replace(['\r', '\n'], " ").replace('|', "\\|")
}

/// Một dòng văn bản thường (tiêu đề): bỏ xuống dòng.
fn line(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}

fn severity_text(s: &str) -> String {
    s.to_uppercase()
}

fn status_text(s: &str) -> &str {
    match s {
        "investigating" => "Đang điều tra",
        "identified" => "Đã xác định nguyên nhân",
        "monitoring" => "Đang theo dõi",
        "resolved" => "Đã xử lý",
        other => other,
    }
}

/// Postmortem dạng Markdown. Các ô văn bản là Markdown người viết, giữ nguyên; ô rỗng ghi "_(chưa viết)_".
pub fn render_markdown(
    i: &MdIncident,
    sections: &[(&str, &str)],
    groups: &[(i64, String)],
    actions: &[MdAction],
    updates: &[MdUpdate],
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Postmortem INC-{}: {}\n", i.number, line(&i.title));
    let draft = if i.postmortem_status == "published" {
        match i.published_at {
            Some(at) => format!("Đã công bố {}", time(at)),
            None => "Đã công bố".to_owned(),
        }
    } else {
        "Bản nháp".to_owned()
    };
    let _ = writeln!(out, "| | |\n|---|---|");
    let _ = writeln!(out, "| Mức | {} |", severity_text(&i.severity));
    let _ = writeln!(out, "| Trạng thái | {} |", status_text(&i.status));
    let _ = writeln!(
        out,
        "| Chỉ huy | {} |",
        cell(i.commander_name.as_deref().unwrap_or("—"))
    );
    let _ = writeln!(out, "| Bắt đầu | {} |", time(i.started_at));
    let _ = writeln!(out, "| Khai báo | {} |", time(i.declared_at));
    let _ = writeln!(
        out,
        "| Xử lý xong | {} |",
        i.resolved_at.map(time).unwrap_or_else(|| "—".to_owned())
    );
    let _ = writeln!(
        out,
        "| MTTA | {} |",
        duration_text((i.declared_at - i.started_at).num_seconds())
    );
    let _ = writeln!(
        out,
        "| MTTR | {} |",
        i.resolved_at
            .map(|r| duration_text((r - i.started_at).num_seconds()))
            .unwrap_or_else(|| "—".to_owned())
    );
    let _ = writeln!(out, "| Postmortem | {draft} |\n");

    for (heading, text) in sections {
        let _ = writeln!(out, "## {heading}\n");
        let text = text.trim();
        if text.is_empty() {
            let _ = writeln!(out, "_(chưa viết)_\n");
        } else {
            let _ = writeln!(out, "{text}\n");
        }
    }

    let _ = writeln!(out, "## Việc cần làm\n");
    if actions.is_empty() {
        let _ = writeln!(out, "_(không có)_\n");
    } else {
        let _ = writeln!(out, "| Việc | Phụ trách | Hạn | Xong |\n|---|---|---|---|");
        for a in actions {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                cell(&a.title),
                cell(a.owner_name.as_deref().unwrap_or("—")),
                a.due_date
                    .map(|d| d.format("%d/%m/%Y").to_string())
                    .unwrap_or_else(|| "—".to_owned()),
                if a.done { "✅" } else { "" }
            );
        }
        out.push('\n');
    }

    let _ = writeln!(out, "## Alert Group\n");
    if groups.is_empty() {
        let _ = writeln!(out, "_(không có)_\n");
    } else {
        for (number, title) in groups {
            let _ = writeln!(out, "- #{number} {}", line(title));
        }
        out.push('\n');
    }

    let _ = writeln!(out, "## Diễn biến\n");
    if updates.is_empty() {
        let _ = writeln!(out, "_(không có cập nhật)_");
    } else {
        for u in updates {
            let status = u
                .status
                .as_deref()
                .map(|s| format!(" **[{}]**", status_text(s)))
                .unwrap_or_default();
            let who = u
                .actor_name
                .as_deref()
                .map(|n| format!(" ({})", line(n)))
                .unwrap_or_default();
            let _ = writeln!(out, "- {}{who}{status}: {}", time(u.at), line(&u.text));
        }
    }
    out
}

pub async fn markdown(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<impl IntoResponse> {
    let mut conn = state.pool.acquire().await?;
    let incident = fetch_one(&mut conn, id).await?;
    let details = load(&mut conn, id).await?;
    let p = &details.postmortem;
    let groups: Vec<(i64, String)> =
        sqlx::query_as("SELECT number, title FROM alert_groups WHERE incident_id = $1 ORDER BY number")
            .bind(id)
            .fetch_all(&mut *conn)
            .await?;
    let updates: Vec<(DateTime<Utc>, Option<String>, sqlx::types::Json<Value>)> = sqlx::query_as(
        "SELECT e.at, u.display_name, e.detail FROM incident_events e LEFT JOIN users u ON u.id = e.actor_id \
         WHERE e.incident_id = $1 AND e.kind = 'update' ORDER BY e.id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let updates: Vec<MdUpdate> = updates
        .into_iter()
        .map(|(at, actor_name, detail)| MdUpdate {
            at,
            actor_name,
            text: detail.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
            status: detail.get("to").and_then(Value::as_str).map(str::to_owned),
        })
        .collect();
    let actions: Vec<MdAction> = details
        .actions
        .iter()
        .map(|a| MdAction {
            title: a.title.clone(),
            owner_name: a.owner_name.clone(),
            due_date: a.due_date,
            done: a.done_at.is_some(),
        })
        .collect();
    let md = MdIncident {
        number: incident.number,
        title: incident.title.clone(),
        severity: incident.severity.clone(),
        status: incident.status.clone(),
        commander_name: incident.commander_name.clone(),
        started_at: incident.started_at,
        declared_at: incident.declared_at,
        resolved_at: incident.resolved_at,
        published_at: p.published_at,
        postmortem_status: p.status.clone(),
    };
    let sections: Vec<(&str, &str)> = SECTIONS
        .iter()
        .zip(sections_of(p))
        .map(|((_, _, heading), (_, text))| (*heading, text))
        .collect();
    let body = render_markdown(&md, &sections, &groups, &actions, &updates);
    let disposition = format!("attachment; filename=\"INC-{}-postmortem.md\"", incident.number);
    Ok((
        [
            (header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        body,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 31, h, m, 0).unwrap()
    }

    #[test]
    fn durations() {
        assert_eq!(duration_text(45), "45 giây");
        assert_eq!(duration_text(180), "3 phút");
        assert_eq!(duration_text(3600), "1 giờ");
        assert_eq!(duration_text(3900), "1 giờ 5 phút");
        assert_eq!(duration_text(2 * 86_400 + 3 * 3600 + 60), "2 ngày 3 giờ");
        assert_eq!(duration_text(86_400 + 120), "1 ngày");
        assert_eq!(duration_text(-5), "0 giây");
    }

    fn incident() -> MdIncident {
        MdIncident {
            number: 7,
            title: "DB chậm\nở | prod".to_owned(),
            severity: "sev2".to_owned(),
            status: "resolved".to_owned(),
            commander_name: Some("An | Chỉ Huy".to_owned()),
            started_at: at(16, 0),
            declared_at: at(16, 10),
            resolved_at: Some(at(17, 5)),
            published_at: Some(at(18, 0)),
            postmortem_status: "published".to_owned(),
        }
    }

    #[test]
    fn markdown_full() {
        let md = render_markdown(
            &incident(),
            &[("Tóm tắt", "Pool cạn **kết nối**."), ("Nguyên nhân", "  ")],
            &[(3, "PgDown".to_owned())],
            &[MdAction {
                title: "Tăng | pool".to_owned(),
                owner_name: None,
                due_date: NaiveDate::from_ymd_opt(2027, 1, 5),
                done: true,
            }],
            &[MdUpdate {
                at: at(16, 30),
                actor_name: Some("Bình".to_owned()),
                text: "đã rollback\nv2".to_owned(),
                status: Some("monitoring".to_owned()),
            }],
        );
        assert!(md.starts_with("# Postmortem INC-7: DB chậm ở | prod\n"));
        assert!(md.contains("| Mức | SEV2 |"));
        assert!(md.contains("| Chỉ huy | An \\| Chỉ Huy |"));
        // 16:00 UTC ngày 31/12 = 23:00 giờ Việt Nam, 17:05 UTC = 00:05 ngày 01/01.
        assert!(md.contains("| Bắt đầu | 31/12/2026 23:00 |"));
        assert!(md.contains("| Xử lý xong | 01/01/2027 00:05 |"));
        assert!(md.contains("| MTTA | 10 phút |"));
        assert!(md.contains("| MTTR | 1 giờ 5 phút |"));
        assert!(md.contains("| Postmortem | Đã công bố 01/01/2027 01:00 |"));
        assert!(md.contains("## Tóm tắt\n\nPool cạn **kết nối**.\n"));
        assert!(md.contains("## Nguyên nhân\n\n_(chưa viết)_\n"));
        assert!(md.contains("| Tăng \\| pool | — | 05/01/2027 | ✅ |"));
        assert!(md.contains("- #3 PgDown"));
        assert!(md.contains("- 31/12/2026 23:30 (Bình) **[Đang theo dõi]**: đã rollback v2"));
    }

    #[test]
    fn markdown_empty_and_open() {
        let mut i = incident();
        i.status = "investigating".to_owned();
        i.resolved_at = None;
        i.postmortem_status = "draft".to_owned();
        i.commander_name = None;
        let md = render_markdown(&i, &[("Tóm tắt", "")], &[], &[], &[]);
        assert!(md.contains("| MTTR | — |"));
        assert!(md.contains("| Xử lý xong | — |"));
        assert!(md.contains("| Chỉ huy | — |"));
        assert!(md.contains("| Postmortem | Bản nháp |"));
        assert!(md.contains("## Việc cần làm\n\n_(không có)_"));
        assert!(md.contains("## Alert Group\n\n_(không có)_"));
        assert!(md.contains("_(không có cập nhật)_"));
    }
}
