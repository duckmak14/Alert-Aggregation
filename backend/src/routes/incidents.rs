//! Incident (L3): GET/POST /api/incidents, GET/PATCH/DELETE /api/incidents/{id},
//! POST /api/incidents/{id}/{updates|notes|groups|responders|join}, DELETE /api/incidents/{id}/groups/{groupId},
//! DELETE /api/incidents/{id}/responders/{userId}. Postmortem, việc cần làm, thống kê: `routes::postmortems`.
//! Mọi người đăng nhập thao tác được; chỉ Admin xoá. Lõi gắn / gỡ nhóm ở `crate::incidents`.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::incidents::{self as core, IncidentRef, ResponderVia, MAX_ATTACH, MAX_TEXT, MAX_TITLE};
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
    pub(crate) id: Uuid,
    pub(crate) number: i64,
    pub(crate) title: String,
    pub(crate) severity: String,
    pub(crate) status: String,
    pub(crate) summary: String,
    commander_id: Option<Uuid>,
    pub(crate) commander_name: Option<String>,
    destination_id: Option<Uuid>,
    destination_name: Option<String>,
    declared_by: Option<Uuid>,
    declared_by_name: Option<String>,
    pub(crate) declared_at: DateTime<Utc>,
    /// Sự cố bắt đầu (nhóm gắn sớm nhất, sửa được trong postmortem).
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) resolved_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
    /// `none` | `draft` | `published`.
    postmortem_status: String,
    group_count: i64,
    /// Nhóm gắn vào còn chưa Resolved.
    open_group_count: i64,
    firing_group_count: i64,
}

const SELECT_INCIDENT: &str = "SELECT i.id, i.number, i.title, i.severity, i.status, i.summary, \
     i.commander_id, cu.display_name AS commander_name, i.destination_id, d.name AS destination_name, \
     i.declared_by, du.display_name AS declared_by_name, i.declared_at, COALESCE(i.started_at, i.declared_at) AS started_at, \
     i.resolved_at, i.updated_at, \
     COALESCE((SELECT p.status FROM postmortems p WHERE p.incident_id = i.id), 'none') AS postmortem_status, \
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

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ResponderDto {
    user_id: Uuid,
    user_name: String,
    telegram_linked: bool,
    /// `user` | `schedule` | `self`.
    via: String,
    schedule_name: Option<String>,
    added_by_name: Option<String>,
    added_at: DateTime<Utc>,
    joined_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncidentDetails {
    #[serde(flatten)]
    incident: IncidentDto,
    groups: Vec<IncidentGroupDto>,
    responders: Vec<ResponderDto>,
    /// Nhóm đang mở, chưa thuộc Incident mở, cùng `cluster` + `namespace` với một nhóm của Incident.
    suggested_groups: Vec<IncidentGroupDto>,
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
    /// `missing`: SEV1 / SEV2 đã Resolved chưa có postmortem công bố.
    postmortem: Option<String>,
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
        match q.postmortem.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => {}
            Some("missing") => {
                qb.push(format!(" AND {MISSING_POSTMORTEM}"));
            }
            Some(other) => return Err(core::bad(format!("postmortem không hợp lệ: {other}"))),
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

/// Incident `i` bắt buộc có postmortem mà chưa công bố: SEV1 / SEV2 đã Resolved.
pub(crate) const MISSING_POSTMORTEM: &str = "(i.status = 'resolved' AND i.severity IN ('sev1', 'sev2') \
     AND NOT EXISTS (SELECT 1 FROM postmortems p WHERE p.incident_id = i.id AND p.status = 'published'))";

/// Số nhóm gợi ý gắn tối đa.
const MAX_SUGGESTED: i64 = 10;

/// `cluster`, `namespace` của mỗi nhóm (`id`, `cluster`, `namespace`): lấy từ Group key, thiếu thì từ giá trị chung của
/// các alert đang firing (khác nhau → NULL, không gợi ý). Thêm `WHERE` cho `alert_groups g`.
pub(crate) const GROUP_KEYS: &str = "SELECT g.id, \
       COALESCE(g.group_key->>'cluster', (SELECT CASE WHEN COUNT(DISTINCT a.labels->>'cluster') = 1 \
         THEN MIN(a.labels->>'cluster') END FROM alerts a WHERE a.alert_group_id = g.id AND a.status = 'firing')) \
         AS cluster, \
       COALESCE(g.group_key->>'namespace', (SELECT CASE WHEN COUNT(DISTINCT a.labels->>'namespace') = 1 \
         THEN MIN(a.labels->>'namespace') END FROM alerts a WHERE a.alert_group_id = g.id AND a.status = 'firing')) \
         AS namespace \
     FROM alert_groups g";

pub(crate) async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<IncidentDto> {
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
    let responders = sqlx::query_as(
        "SELECT r.user_id, u.display_name AS user_name, u.telegram_user_id IS NOT NULL AS telegram_linked, r.via, \
           r.schedule_name, a.display_name AS added_by_name, r.added_at, r.joined_at \
         FROM incident_responders r JOIN users u ON u.id = r.user_id LEFT JOIN users a ON a.id = r.added_by \
         WHERE r.incident_id = $1 ORDER BY r.added_at, u.display_name",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let suggested_groups = if incident.status == "resolved" {
        Vec::new()
    } else {
        sqlx::query_as(AssertSqlSafe(format!(
            "WITH keys AS ({GROUP_KEYS} WHERE g.status <> 'resolved' OR g.incident_id = $1) \
             SELECT g.id, g.number, g.title, g.status, g.severity, g.firing_count, r.name AS route_name, \
               u.display_name AS owner_name, g.last_alert_at \
             FROM alert_groups g JOIN keys k ON k.id = g.id \
             LEFT JOIN routes r ON r.id = g.route_id LEFT JOIN users u ON u.id = g.owner_id \
             WHERE g.status <> 'resolved' AND g.incident_id IS DISTINCT FROM $1 \
               AND NOT EXISTS (SELECT 1 FROM incidents oi WHERE oi.id = g.incident_id AND oi.status <> 'resolved') \
               AND EXISTS (SELECT 1 FROM alert_groups ig JOIN keys ik ON ik.id = ig.id \
                           WHERE ig.incident_id = $1 AND ik.cluster = k.cluster AND ik.namespace = k.namespace) \
             ORDER BY g.last_alert_at DESC LIMIT {MAX_SUGGESTED}"
        )))
        .bind(id)
        .fetch_all(&mut *conn)
        .await?
    };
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
        responders,
        suggested_groups,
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

/// Dòng Audit log của một lệnh Incident; `via` = nguồn khác web/API (`telegram`).
fn entry(user: &CurrentUser, via: Option<&'static str>, action: &'static str, id: Uuid, number: i64) -> Entry {
    let entry = Entry::user(user, action, "incident", id, format!("INC-{number}"));
    match via {
        Some(via) => entry.via(via),
        None => entry,
    }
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

pub(crate) async fn lock_incident(conn: &mut PgConnection, id: Uuid) -> AppResult<IncidentRef> {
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
    // Chỉ Destination Telegram nhận tin Incident (design/plans/destination-kinds.md, R2).
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM destinations WHERE id = $1 AND kind = 'telegram')")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    if exists {
        Ok(())
    } else {
        Err(core::bad("Destination không tồn tại hoặc không phải loại Telegram."))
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

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CreateInput {
    title: Option<String>,
    severity: Option<String>,
    summary: Option<String>,
    commander_id: Option<Uuid>,
    /// Không gửi: lấy Destination đầu tiên của Route nhóm đầu tiên. `null`: không gửi Telegram.
    #[serde(default, deserialize_with = "double_option")]
    destination_id: Option<Option<Uuid>>,
    #[serde(default)]
    alert_group_ids: Vec<Uuid>,
}

impl CreateInput {
    /// Khai báo từ một nhóm với mọi giá trị mặc định (nút Telegram). `destination`: Destination của tin vừa bấm nút
    /// (Route có nhiều Destination thì Incident gửi về đúng chat đó); `None` = mặc định theo Route.
    pub(crate) fn from_group(group_id: Uuid, destination: Option<Uuid>) -> Self {
        Self {
            alert_group_ids: vec![group_id],
            destination_id: destination.map(Some),
            ..Self::default()
        }
    }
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
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let (id, _) = declare(&mut tx, &user, None, body).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(details)))
}

/// Khai báo Incident (web hoặc nút Telegram, `via = Some("telegram")`). Trả (id, số). Gọi dưới `groups::lock`.
pub(crate) async fn declare(
    tx: &mut PgConnection,
    user: &CurrentUser,
    via: Option<&'static str>,
    body: CreateInput,
) -> AppResult<(Uuid, i64)> {
    let ids = group_ids(body.alert_group_ids)?;
    let first: Option<FirstGroup> = match ids.first() {
        Some(id) => Some(
            sqlx::query_as(
                "SELECT g.title, g.severity, \
                   (SELECT rd.destination_id FROM route_destinations rd JOIN destinations d ON d.id = rd.destination_id \
                    WHERE rd.route_id = g.route_id AND d.kind = 'telegram' ORDER BY rd.position LIMIT 1) AS destination_id \
                 FROM alert_groups g WHERE g.id = $1",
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
    check_user(tx, commander).await?;
    let destination = match body.destination_id {
        Some(d) => d,
        None => first.as_ref().and_then(|g| g.destination_id),
    };
    if let Some(d) = destination {
        check_destination(tx, d).await?;
    }

    let id = Uuid::new_v4();
    let number: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(number), 0) + 1 FROM incidents")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO incidents (id, number, title, severity, status, summary, commander_id, destination_id, declared_by, \
           started_at) VALUES ($1, $2, $3, $4, 'investigating', $5, $6, $7, $8, now())",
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
        detail["commander"] = commander_detail(tx, Some(commander)).await?;
    }
    if let Some(via) = via {
        detail["via"] = json!(via);
    }
    core::event(tx, id, "declared", true, Some(user.id), detail).await?;
    let incident = IncidentRef { id, number, title };
    for group_id in &ids {
        core::attach_group(tx, &incident, *group_id, user.id).await?;
    }

    let after = fetch_one(tx, id).await?;
    let mut changes = audit::diff(None, Some(&audit_view(&after)), &[]);
    if !ids.is_empty() {
        let numbers: Vec<i64> =
            sqlx::query_scalar("SELECT number FROM alert_groups WHERE incident_id = $1 ORDER BY number")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        changes["alertGroups"] = json!({ "to": numbers });
    }
    let entry = entry(user, via, "incident.create", id, number).changes(changes);
    audit::record(tx, &entry).await?;
    Ok((id, number))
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
    // Tin gốc của các nhóm gắn: nút `🚨 Incident` ẩn / hiện theo Incident còn mở hay không.
    let updated = sqlx::query(
        "UPDATE group_messages SET dirty = (storm_id IS NULL), version = version + 1, updated_at = now() \
         WHERE destination_id IS NOT NULL AND alert_group_id IN (SELECT id FROM alert_groups WHERE incident_id = $1)",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if updated > 0 {
        crate::messenger::notify(conn).await?;
    }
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
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    add_update(&mut tx, &user, None, id, &body.text, body.status.as_deref()).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Cập nhật tình hình (web hoặc lệnh `/update` trong Telegram). Gọi dưới `groups::lock`.
pub(crate) async fn add_update(
    tx: &mut PgConnection,
    user: &CurrentUser,
    via: Option<&'static str>,
    id: Uuid,
    text: &str,
    status: Option<&str>,
) -> AppResult<()> {
    let text = core::text(text, MAX_TEXT, "Nội dung cập nhật")?;
    let before = fetch_one(tx, id).await?;
    let mut detail = json!({ "text": text });
    if let Some(via) = via {
        detail["via"] = json!(via);
    }
    let status = status.map(|s| s.trim().to_lowercase()).filter(|s| *s != before.status);
    if let Some(status) = &status {
        core::check_transition(&before.status, status).map_err(core::bad)?;
        set_status(tx, id, status).await?;
        detail["from"] = json!(before.status);
        detail["to"] = json!(status);
    }
    core::event(tx, id, "update", true, Some(user.id), detail).await?;
    if let Some(status) = &status {
        let entry = entry(user, via, "incident.update", id, before.number)
            .changes(json!({ "status": { "from": before.status, "to": status } }));
        audit::record(tx, &entry).await?;
    }
    Ok(())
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponderInput {
    user_id: Option<Uuid>,
    schedule_id: Option<Uuid>,
}

/// Thêm người hỗ trợ theo người hoặc theo người đang trực của một lịch.
pub async fn add_responder(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ResponderInput>,
) -> AppResult<Json<IncidentDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    let (target, via) = match (body.user_id, body.schedule_id) {
        (Some(user_id), None) => (user_id, ResponderVia::User),
        (None, Some(schedule_id)) => {
            crate::oncall::refresh(&mut tx, Some(schedule_id)).await?;
            let row: (String, Option<Uuid>) =
                sqlx::query_as("SELECT name, current_user_id FROM oncall_schedules WHERE id = $1")
                    .bind(schedule_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| core::bad("Lịch trực không tồn tại."))?;
            let (name, current) = row;
            let current = current.ok_or_else(|| core::bad(format!("Lịch {name} hiện không có ai trực.")))?;
            (current, ResponderVia::Schedule { id: schedule_id, name })
        }
        _ => return Err(core::bad("Chọn một người hoặc một lịch trực.")),
    };
    core::add_responder(&mut tx, &incident, target, user.id, via, None).await?;
    let name: String = sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1")
        .bind(target)
        .fetch_one(&mut *tx)
        .await?;
    let entry = entry(&user, None, "incident.responder_add", id, incident.number)
        .changes(json!({ "responders": { "to": [name] } }));
    audit::record(&mut tx, &entry).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

pub async fn remove_responder(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<IncidentDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    let name = core::remove_responder(&mut tx, &incident, user_id, user.id).await?;
    let entry = entry(&user, None, "incident.responder_remove", id, incident.number)
        .changes(json!({ "responders": { "from": [name] } }));
    audit::record(&mut tx, &entry).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}

/// Người gọi tự tham gia Incident.
pub async fn join(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<IncidentDetails>> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = lock_incident(&mut tx, id).await?;
    core::join(&mut tx, &incident, user.id, None).await?;
    let details = load_details(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(details))
}
