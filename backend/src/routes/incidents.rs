//! Incident (L3): GET/POST /api/incidents, GET/PATCH/DELETE /api/incidents/{id},
//! POST /api/incidents/{id}/{updates|notes|groups}, DELETE /api/incidents/{id}/groups/{groupId}.
//! Mọi người đăng nhập thao tác được; chỉ Admin xoá. Lõi gắn / gỡ nhóm ở `crate::incidents`.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::incidents::{self as core, IncidentRef, MAX_ATTACH, MAX_TEXT, MAX_TITLE};
use crate::routes::destinations::double_option;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct IncidentDto {
    id: Uuid,
    number: i64,
    title: String,
    severity: String,
    status: String,
    summary: String,
    commander_id: Option<Uuid>,
    commander_name: Option<String>,
    destination_id: Option<Uuid>,
    destination_name: Option<String>,
    declared_by: Option<Uuid>,
    declared_by_name: Option<String>,
    declared_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
    group_count: i64,
    /// Nhóm gắn vào còn chưa Resolved.
    open_group_count: i64,
    firing_group_count: i64,
}

const SELECT_INCIDENT: &str = "SELECT i.id, i.number, i.title, i.severity, i.status, i.summary, \
     i.commander_id, cu.display_name AS commander_name, i.destination_id, d.name AS destination_name, \
     i.declared_by, du.display_name AS declared_by_name, i.declared_at, i.resolved_at, i.updated_at, \
     (SELECT COUNT(*) FROM alert_groups g WHERE g.incident_id = i.id) AS group_count, \
     (SELECT COUNT(*) FROM alert_groups g WHERE g.incident_id = i.id AND g.status <> 'resolved') AS open_group_count, \
     (SELECT COUNT(*) FROM alert_groups g WHERE g.incident_id = i.id AND g.status = 'firing') AS firing_group_count \
     FROM incidents i LEFT JOIN users cu ON cu.id = i.commander_id LEFT JOIN users du ON du.id = i.declared_by \
     LEFT JOIN destinations d ON d.id = i.destination_id";

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct IncidentGroupDto {
    id: Uuid,
    number: i64,
    title: String,
    status: String,
    severity: String,
    firing_count: i32,
    route_name: Option<String>,
    owner_name: Option<String>,
    last_alert_at: DateTime<Utc>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct EventDto {
    id: i64,
    at: DateTime<Utc>,
    kind: String,
    loud: bool,
    actor_id: Option<Uuid>,
    actor_name: Option<String>,
    detail: DbJson<Value>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    destination_id: Option<Uuid>,
    destination_name: Option<String>,
    state: String,
    last_error: Option<String>,
    sent_at: Option<DateTime<Utc>>,
    next_attempt_at: DateTime<Utc>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncidentDetails {
    #[serde(flatten)]
    incident: IncidentDto,
    groups: Vec<IncidentGroupDto>,
    timeline: Vec<EventDto>,
    messages: Vec<MessageDto>,
}

#[derive(Serialize)]
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// `open` (mặc định), `resolved`, `all`.
    status: Option<String>,
    severity: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub async fn list(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Page<IncidentDto>>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(25).clamp(1, 200);
    let filters = |qb: &mut QueryBuilder<Postgres>| -> AppResult<()> {
        qb.push(" WHERE TRUE");
        match q
            .status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("open")
        {
            "all" => {}
            "open" => {
                qb.push(" AND i.status <> 'resolved'");
            }
            "resolved" => {
                qb.push(" AND i.status = 'resolved'");
            }
            other => return Err(core::bad(format!("status không hợp lệ: {other}"))),
        }
        if let Some(severity) = q.severity.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qb.push(" AND i.severity = ").push_bind(core::severity(severity)?);
        }
        Ok(())
    };

    let mut count = QueryBuilder::new("SELECT COUNT(*) FROM incidents i");
    filters(&mut count)?;
    let total: i64 = count.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::new(SELECT_INCIDENT);
    filters(&mut qb)?;
    qb.push(" ORDER BY (i.status = 'resolved'), i.severity, i.declared_at DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind((page - 1) * page_size);
    let items = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(Page { items, total }))
}

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<IncidentDto> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_INCIDENT} WHERE i.id = $1")))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Incident.".to_owned()))
}

async fn load_details(conn: &mut PgConnection, id: Uuid) -> AppResult<IncidentDetails> {
    let incident = fetch_one(conn, id).await?;
    let groups = sqlx::query_as(
        "SELECT g.id, g.number, g.title, g.status, g.severity, g.firing_count, r.name AS route_name, \
           u.display_name AS owner_name, g.last_alert_at \
         FROM alert_groups g LEFT JOIN routes r ON r.id = g.route_id LEFT JOIN users u ON u.id = g.owner_id \
         WHERE g.incident_id = $1 ORDER BY (g.status = 'resolved'), g.number DESC",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let timeline = sqlx::query_as(
        "SELECT e.id, e.at, e.kind, e.loud, e.actor_id, u.display_name AS actor_name, e.detail \
         FROM incident_events e LEFT JOIN users u ON u.id = e.actor_id \
         WHERE e.incident_id = $1 ORDER BY e.id DESC LIMIT 500",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let messages = sqlx::query_as(
        "SELECT m.destination_id, d.name AS destination_name, \
           CASE WHEN m.blocked THEN 'blocked' \
                WHEN m.dirty AND m.last_error IS NOT NULL THEN 'failed' \
                WHEN m.dirty OR m.message_id IS NULL THEN 'pending' \
                ELSE 'sent' END AS state, \
           m.last_error, m.sent_at, m.next_attempt_at \
         FROM incident_messages m LEFT JOIN destinations d ON d.id = m.destination_id \
         WHERE m.incident_id = $1 ORDER BY m.id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(IncidentDetails {
        incident,
        groups,
        timeline,
        messages,
    })
}

pub async fn details(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<IncidentDetails>> {
    let mut conn = state.pool.acquire().await?;
    Ok(Json(load_details(&mut conn, id).await?))
}

/// Dạng ghi vào audit log (không có trường đếm).
fn audit_view(i: &IncidentDto) -> Value {
    json!({
        "title": i.title,
        "severity": i.severity,
        "status": i.status,
        "summary": i.summary,
        "commander": i.commander_name,
        "destination": i.destination_name,
    })
}

async fn lock_incident(conn: &mut PgConnection, id: Uuid) -> AppResult<IncidentRef> {
    sqlx::query_as("SELECT id, number, title FROM incidents WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Incident.".to_owned()))
}

async fn check_user(conn: &mut PgConnection, id: Uuid) -> AppResult<String> {
    sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1 AND disabled_at IS NULL")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| core::bad("Người chỉ huy không tồn tại hoặc đã bị khoá."))
}

async fn check_destination(conn: &mut PgConnection, id: Uuid) -> AppResult<()> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM destinations WHERE id = $1)")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if exists {
        Ok(())
    } else {
        Err(core::bad("Destination không tồn tại."))
    }
}

fn group_ids(ids: Vec<Uuid>) -> AppResult<Vec<Uuid>> {
    let mut unique: Vec<Uuid> = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    if unique.len() > MAX_ATTACH {
        return Err(core::bad(format!("Gắn tối đa {MAX_ATTACH} nhóm mỗi lần.")));
    }
    Ok(unique)
}

/// Sự kiện đổi người chỉ huy: tên + Telegram để mention trong reply.
async fn commander_detail(conn: &mut PgConnection, id: Option<Uuid>) -> AppResult<Value> {
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT display_name, telegram_user_id FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(match row {
        Some((name, telegram)) => json!({ "userId": id, "userName": name, "telegramUserId": telegram }),
        None => json!({ "userId": null, "userName": null }),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInput {
    title: Option<String>,
    severity: Option<String>,
    summary: Option<String>,
    commander_id: Option<Uuid>,
    /// Không gửi: lấy Destination của Route nhóm đầu tiên. `null`: không gửi Telegram.
    #[serde(default, deserialize_with = "double_option")]
    destination_id: Option<Option<Uuid>>,
    #[serde(default)]
    alert_group_ids: Vec<Uuid>,
}

#[derive(FromRow)]
struct FirstGroup {
    title: String,
    severity: String,
    destination_id: Option<Uuid>,
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CreateInput>,
) -> AppResult<(StatusCode, Json<IncidentDetails>)> {
    let ids = group_ids(body.alert_group_ids)?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;

    let first: Option<FirstGroup> = match ids.first() {
        Some(id) => Some(
            sqlx::query_as(
                "SELECT g.title, g.severity, r.destination_id FROM alert_groups g \
                 LEFT JOIN routes r ON r.id = g.route_id WHERE g.id = $1",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?,
        ),
        None => None,
    };
    let title = match (body.title.as_deref(), &first) {
        (Some(t), _) => core::text(t, MAX_TITLE, "Tiêu đề")?,
        (None, Some(g)) => {
            core::text(&g.title, MAX_TITLE, "Tiêu đề").unwrap_or_else(|_| g.title.chars().take(MAX_TITLE).collect())
        }
        (None, None) => return Err(core::bad("Tiêu đề phải có nội dung.")),
    };
    let severity = match (body.severity.as_deref(), &first) {
        (Some(s), _) => core::severity(s)?,
        (None, Some(g)) => core::suggested_severity(&g.severity).to_owned(),
        (None, None) => "sev3".to_owned(),
    };
    let summary = body.summary.unwrap_or_default().trim().to_owned();
    if summary.chars().count() > MAX_TEXT {
        return Err(core::bad(format!("Mô tả ảnh hưởng không quá {MAX_TEXT} ký tự.")));
    }
    let commander = body.commander_id.unwrap_or(user.id);
    check_user(&mut tx, commander).await?;
    let destination = match body.destination_id {
        Some(d) => d,
        None => first.as_ref().and_then(|g| g.destination_id),
    };
    if let Some(d) = destination {
        check_destination(&mut tx, d).await?;
    }

    let id = Uuid::new_v4();
    let number: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(number), 0) + 1 FROM incidents")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO incidents (id, number, title, severity, status, summary, commander_id, destination_id, declared_by) \
         VALUES ($1, $2, $3, $4, 'investigating', $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(number)
    .bind(&title)
    .bind(&severity)
    .bind(&summary)
    .bind(commander)
    .bind(destination)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let mut detail = json!({ "title": title, "severity": severity });
    if commander != user.id {
        detail["commander"] = commander_detail(&mut tx, Some(commander)).await?;
    }
    core::event(&mut tx, id, "declared", true, Some(user.id), detail).await?;
    let incident = IncidentRef { id, number, title };
    for group_id in &ids {
        core::attach_group(&mut tx, &incident, *group_id, user.id).await?;
    }

    let details = load_details(&mut tx, id).await?;
    let mut changes = audit::diff(None, Some(&audit_view(&details.incident)), &[]);
    if !ids.is_empty() {
        changes["alertGroups"] = json!({ "to": details.groups.iter().map(|g| g.number).collect::<Vec<_>>() });
    }
    let entry = Entry::user(&user, "incident.create", "incident", id, format!("INC-{number}")).changes(changes);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(details)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    title: Option<String>,
    severity: Option<String>,
    summary: Option<String>,
    status: Option<String>,
    commander_id: Option<Uuid>,
    #[serde(default, deserialize_with = "double_option")]
    destination_id: Option<Option<Uuid>>,
}

/// Đổi trạng thái (gọi dưới `groups::lock`): ghi `resolved_at`; mở lại thì xoá.
async fn set_status(conn: &mut PgConnection, id: Uuid, to: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE incidents SET status = $2, \
           resolved_at = CASE WHEN $2 = 'resolved' THEN now() ELSE NULL END, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateInput>,
) -> AppResult<Json<IncidentDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let before = fetch_one(&mut tx, id).await?;
    let actor = Some(user.id);

    if let Some(title) = body.title.as_deref() {
        let title = core::text(title, MAX_TITLE, "Tiêu đề")?;
        if title != before.title {
            sqlx::query("UPDATE incidents SET title = $2 WHERE id = $1")
                .bind(id)
                .bind(&title)
                .execute(&mut *tx)
                .await?;
            let detail = json!({ "from": before.title, "to": title });
            core::event(&mut tx, id, "title_changed", false, actor, detail).await?;
        }
    }
    if let Some(summary) = body.summary.as_deref() {
        let summary = summary.trim();
        if summary.chars().count() > MAX_TEXT {
            return Err(core::bad(format!("Mô tả ảnh hưởng không quá {MAX_TEXT} ký tự.")));
        }
        if summary != before.summary {
            sqlx::query("UPDATE incidents SET summary = $2 WHERE id = $1")
                .bind(id)
                .bind(summary)
                .execute(&mut *tx)
                .await?;
            core::event(&mut tx, id, "summary_changed", false, actor, json!({ "to": summary })).await?;
        }
    }
    if let Some(severity) = body.severity.as_deref() {
        let severity = core::severity(severity)?;
        if severity != before.severity {
            sqlx::query("UPDATE incidents SET severity = $2 WHERE id = $1")
                .bind(id)
                .bind(&severity)
                .execute(&mut *tx)
                .await?;
            let detail = json!({ "from": before.severity, "to": severity });
            core::event(&mut tx, id, "severity_changed", true, actor, detail).await?;
        }
    }
    if let Some(commander) = body.commander_id
        && Some(commander) != before.commander_id
    {
        check_user(&mut tx, commander).await?;
        sqlx::query("UPDATE incidents SET commander_id = $2 WHERE id = $1")
            .bind(id)
            .bind(commander)
            .execute(&mut *tx)
            .await?;
        let detail = commander_detail(&mut tx, Some(commander)).await?;
        core::event(&mut tx, id, "commander_changed", true, actor, detail).await?;
    }
    if let Some(destination) = body.destination_id
        && destination != before.destination_id
    {
        if let Some(d) = destination {
            check_destination(&mut tx, d).await?;
        }
        sqlx::query("UPDATE incidents SET destination_id = $2 WHERE id = $1")
            .bind(id)
            .bind(destination)
            .execute(&mut *tx)
            .await?;
        let detail = json!({ "from": before.destination_name, "toId": destination });
        core::event(&mut tx, id, "destination_changed", false, actor, detail).await?;
    }
    if let Some(status) = body.status.as_deref() {
        let status = status.trim().to_lowercase();
        if status != before.status {
            core::check_transition(&before.status, &status).map_err(core::bad)?;
            set_status(&mut tx, id, &status).await?;
            let detail = json!({ "from": before.status, "to": status });
            core::event(&mut tx, id, "status_changed", true, actor, detail).await?;
        }
    }

    let details = load_details(&mut tx, id).await?;
    let changes = audit::diff(Some(&audit_view(&before)), Some(&audit_view(&details.incident)), &[]);
    if changes.as_object().is_some_and(|c| !c.is_empty()) {
        let entry = Entry::user(
            &user,
            "incident.update",
            "incident",
            id,
            format!("INC-{}", before.number),
        )
        .changes(changes);
        audit::record(&mut tx, &entry).await?;
    }
    tx.commit().await?;
    Ok(Json(details))
}

#[derive(Deserialize)]
pub struct TextInput {
    text: String,
    status: Option<String>,
}

/// Cập nhật tình hình (loud, reply Telegram); kèm `status` thì đổi trạng thái trong cùng một sự kiện.
pub async fn post_update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<TextInput>,
) -> AppResult<Json<IncidentDetails>> {
    let text = core::text(&body.text, MAX_TEXT, "Nội dung cập nhật")?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let before = fetch_one(&mut tx, id).await?;
    let mut detail = json!({ "text": text });
    let status = body
        .status
        .map(|s| s.trim().to_lowercase())
        .filter(|s| *s != before.status);
    if let Some(status) = &status {
        core::check_transition(&before.status, status).map_err(core::bad)?;
        set_status(&mut tx, id, status).await?;
        detail["from"] = json!(before.status);
        detail["to"] = json!(status);
    }
    core::event(&mut tx, id, "update", true, Some(user.id), detail).await?;
    if let Some(status) = &status {
        let entry = Entry::user(
            &user,
            "incident.update",
            "incident",
            id,
            format!("INC-{}", before.number),
        )
        .changes(json!({ "status": { "from": before.status, "to": status } }));
        audit::record(&mut tx, &entry).await?;
    }
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Ghi chú nội bộ (quiet, chỉ trên web).
pub async fn note(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<TextInput>,
) -> AppResult<Json<IncidentDetails>> {
    let text = core::text(&body.text, MAX_TEXT, "Ghi chú")?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    lock_incident(&mut tx, id).await?;
    core::event(&mut tx, id, "note", false, Some(user.id), json!({ "text": text })).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachInput {
    alert_group_ids: Vec<Uuid>,
}

pub async fn attach(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<AttachInput>,
) -> AppResult<Json<IncidentDetails>> {
    let ids = group_ids(body.alert_group_ids)?;
    if ids.is_empty() {
        return Err(core::bad("Chọn ít nhất một Alert Group."));
    }
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    let mut attached = Vec::new();
    for group_id in &ids {
        if core::attach_group(&mut tx, &incident, *group_id, user.id).await? {
            attached.push(*group_id);
        }
    }
    if !attached.is_empty() {
        let numbers: Vec<i64> =
            sqlx::query_scalar("SELECT number FROM alert_groups WHERE id = ANY($1) ORDER BY number")
                .bind(&attached)
                .fetch_all(&mut *tx)
                .await?;
        let entry = Entry::user(
            &user,
            "incident.attach",
            "incident",
            id,
            format!("INC-{}", incident.number),
        )
        .changes(json!({ "alertGroups": { "to": numbers } }));
        audit::record(&mut tx, &entry).await?;
    }
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

pub async fn detach(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((id, group_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<IncidentDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    core::detach_group(&mut tx, &incident, group_id, user.id, true).await?;
    let number: i64 = sqlx::query_scalar("SELECT number FROM alert_groups WHERE id = $1")
        .bind(group_id)
        .fetch_one(&mut *tx)
        .await?;
    let entry = Entry::user(
        &user,
        "incident.detach",
        "incident",
        id,
        format!("INC-{}", incident.number),
    )
    .changes(json!({ "alertGroups": { "from": [number] } }));
    audit::record(&mut tx, &entry).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Admin xoá Incident: gỡ các nhóm (timeline nhóm ghi lại), xoá timeline và trạng thái tin. Tin Telegram đã gửi giữ nguyên.
pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let before = fetch_one(&mut tx, id).await?;
    let incident = IncidentRef {
        id,
        number: before.number,
        title: before.title.clone(),
    };
    let attached: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM alert_groups WHERE incident_id = $1")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    for group_id in attached {
        core::detach_group(&mut tx, &incident, group_id, user.id, false).await?;
    }
    sqlx::query("DELETE FROM incidents WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::user(
        &user,
        "incident.delete",
        "incident",
        id,
        format!("INC-{}", before.number),
    )
    .changes(audit::diff(Some(&audit_view(&before)), None, &[]));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
