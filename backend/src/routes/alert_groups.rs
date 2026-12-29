//! Alert Group: GET /api/alert-groups, /api/alert-groups/summary, /api/alert-groups/{id},
//! POST /api/alert-groups/{id}/{ack|unack|snooze|unsnooze|resolve|unresolve|notes}.
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups::{self, Command};
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// `open` (mặc định), `all`, hoặc danh sách ngăn cách dấu phẩy: firing,acknowledged,snoozed,resolved.
    status: Option<String>,
    severity: Option<String>,
    route_id: Option<Uuid>,
    integration_id: Option<Uuid>,
    /// Tìm theo tiêu đề, số nhóm (#12) hoặc alertname / namespace / instance của alert trong nhóm.
    q: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GroupDto {
    id: Uuid,
    number: i64,
    title: String,
    status: String,
    severity: String,
    route_id: Option<Uuid>,
    route_name: Option<String>,
    group_key: DbJson<Value>,
    owner_id: Option<Uuid>,
    owner_name: Option<String>,
    snoozed_until: Option<DateTime<Utc>>,
    resolved_by: Option<String>,
    reopen_count: i32,
    firing_count: i32,
    alert_count: i64,
    integrations: Vec<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
    last_alert_at: DateTime<Utc>,
    /// Incident (L3) nhóm đang thuộc: `{ id, number, title, status, severity }`.
    incident: Option<DbJson<Value>>,
}

#[derive(Serialize)]
pub struct Page<T> {
    items: Vec<T>,
    total: i64,
}

// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.
const SELECT_GROUP: &str = "SELECT g.id, g.number, g.title, g.status, g.severity, g.route_id, r.name AS route_name, \
     g.group_key, g.owner_id, u.display_name AS owner_name, g.snoozed_until, g.resolved_by, g.reopen_count, \
     g.firing_count, \
     (SELECT COUNT(*) FROM alert_group_alerts ga WHERE ga.alert_group_id = g.id) AS alert_count, \
     ARRAY(SELECT DISTINCT i.name FROM alert_group_alerts ga JOIN alerts a ON a.id = ga.alert_id \
           JOIN integrations i ON i.id = a.integration_id WHERE ga.alert_group_id = g.id ORDER BY i.name) AS integrations, \
     g.created_at, g.updated_at, g.resolved_at, g.last_alert_at, \
     (SELECT jsonb_build_object('id', inc.id, 'number', inc.number, 'title', inc.title, 'status', inc.status, \
        'severity', inc.severity) FROM incidents inc WHERE inc.id = g.incident_id) AS incident \
     FROM alert_groups g LEFT JOIN routes r ON r.id = g.route_id LEFT JOIN users u ON u.id = g.owner_id";

const STATUSES: [&str; 4] = ["firing", "acknowledged", "snoozed", "resolved"];

fn push_filters(qb: &mut QueryBuilder<Postgres>, q: &ListQuery) -> AppResult<()> {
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
            qb.push(" AND g.status <> 'resolved'");
        }
        list => {
            let statuses: Vec<String> = list.split(',').map(|s| s.trim().to_lowercase()).collect();
            if let Some(bad) = statuses.iter().find(|s| !STATUSES.contains(&s.as_str())) {
                return Err(AppError::BadRequest(format!("status không hợp lệ: {bad}")));
            }
            qb.push(" AND g.status = ANY(").push_bind(statuses).push(")");
        }
    }
    if let Some(severity) = q.severity.as_ref().filter(|v| !v.is_empty()) {
        qb.push(" AND g.severity = ").push_bind(severity.to_lowercase());
    }
    if let Some(route_id) = q.route_id {
        qb.push(" AND g.route_id = ").push_bind(route_id);
    }
    if let Some(integration_id) = q.integration_id {
        qb.push(
            " AND EXISTS (SELECT 1 FROM alert_group_alerts ga JOIN alerts a ON a.id = ga.alert_id \
              WHERE ga.alert_group_id = g.id AND a.integration_id = ",
        )
        .push_bind(integration_id)
        .push(")");
    }
    if let Some(text) = q.q.as_ref().map(|v| v.trim()).filter(|v| !v.is_empty()) {
        if let Ok(number) = text.trim_start_matches('#').parse::<i64>() {
            qb.push(" AND g.number = ").push_bind(number);
        } else {
            let like = format!("%{text}%");
            qb.push(" AND (g.title ILIKE ")
                .push_bind(like.clone())
                .push(
                    " OR EXISTS (SELECT 1 FROM alert_group_alerts ga JOIN alerts a ON a.id = ga.alert_id \
                      WHERE ga.alert_group_id = g.id AND (a.alertname ILIKE ",
                )
                .push_bind(like.clone())
                .push(" OR a.namespace ILIKE ")
                .push_bind(like.clone())
                .push(" OR a.instance ILIKE ")
                .push_bind(like)
                .push(")))");
        }
    }
    Ok(())
}

pub async fn list(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Page<GroupDto>>> {
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 500);

    let mut count = QueryBuilder::new("SELECT COUNT(*) FROM alert_groups g");
    push_filters(&mut count, &q)?;
    let total: i64 = count.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::new(SELECT_GROUP);
    push_filters(&mut qb, &q)?;
    qb.push(
        " ORDER BY (g.status = 'resolved'), (g.status = 'firing') DESC, \
          CASE g.severity WHEN 'critical' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, g.updated_at DESC LIMIT ",
    )
    .push_bind(page_size)
    .push(" OFFSET ")
    .push_bind((page - 1) * page_size);
    let items: Vec<GroupDto> = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(Page { items, total }))
}

// ----------------------------------------------------------------------

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct Totals {
    open: i64,
    firing: i64,
    acknowledged: i64,
    snoozed: i64,
    critical: i64,
    resolved_24h: i64,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct IntegrationCount {
    id: Uuid,
    name: String,
    kind: String,
    heartbeat: String,
    last_received_at: Option<DateTime<Utc>>,
    firing_alerts: i64,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct NameCount {
    name: String,
    count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    totals: Totals,
    by_integration: Vec<IntegrationCount>,
    by_severity: Vec<NameCount>,
    top_alertnames: Vec<NameCount>,
}

pub async fn summary(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Summary>> {
    let totals: Totals = sqlx::query_as(
        "SELECT \
           COUNT(*) FILTER (WHERE status <> 'resolved') AS open, \
           COUNT(*) FILTER (WHERE status = 'firing') AS firing, \
           COUNT(*) FILTER (WHERE status = 'acknowledged') AS acknowledged, \
           COUNT(*) FILTER (WHERE status = 'snoozed') AS snoozed, \
           COUNT(*) FILTER (WHERE status <> 'resolved' AND severity = 'critical') AS critical, \
           COUNT(*) FILTER (WHERE status = 'resolved' AND resolved_at > now() - interval '24 hours') AS resolved_24h \
         FROM alert_groups",
    )
    .fetch_one(&state.pool)
    .await?;

    let by_integration: Vec<IntegrationCount> = sqlx::query_as(
        "SELECT i.id, i.name, i.kind, \
           CASE WHEN NOT i.heartbeat_monitored THEN 'off' \
                WHEN i.last_heartbeat_at IS NULL THEN 'unknown' \
                WHEN i.last_heartbeat_at > now() - interval '5 minutes' THEN 'live' ELSE 'lost' END AS heartbeat, \
           i.last_received_at, \
           (SELECT COUNT(*) FROM alerts a WHERE a.integration_id = i.id AND a.status = 'firing') AS firing_alerts \
         FROM integrations i ORDER BY firing_alerts DESC, i.name",
    )
    .fetch_all(&state.pool)
    .await?;

    let by_severity: Vec<NameCount> = sqlx::query_as(
        "SELECT severity AS name, COUNT(*) AS count FROM alert_groups WHERE status <> 'resolved' \
         GROUP BY severity ORDER BY count DESC",
    )
    .fetch_all(&state.pool)
    .await?;

    let top_alertnames: Vec<NameCount> = sqlx::query_as(
        "SELECT alertname AS name, COUNT(*) AS count FROM alerts WHERE status = 'firing' \
         GROUP BY alertname ORDER BY count DESC LIMIT 10",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(Summary {
        totals,
        by_integration,
        by_severity,
        top_alertnames,
    }))
}

// ----------------------------------------------------------------------

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct AlertDto {
    id: Uuid,
    integration_id: Uuid,
    integration_name: String,
    fingerprint: String,
    alertname: String,
    severity: Option<String>,
    namespace: Option<String>,
    instance: Option<String>,
    status: String,
    resolved_reason: Option<String>,
    labels: DbJson<Value>,
    annotations: DbJson<Value>,
    generator_url: Option<String>,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    last_seen_at: DateTime<Utc>,
    /// Alert đã chuyển sang nhóm khác (firing lại sau đó).
    moved: bool,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct TimelineDto {
    id: i64,
    at: DateTime<Utc>,
    kind: String,
    loud: bool,
    actor_id: Option<Uuid>,
    actor_name: Option<String>,
    detail: DbJson<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDetails {
    #[serde(flatten)]
    group: GroupDto,
    alerts: Vec<AlertDto>,
    timeline: Vec<TimelineDto>,
    messages: Vec<MessageDto>,
    /// Nhóm nằm trong bão: không có tin gốc riêng, thể hiện trong tin tóm tắt bão.
    storm_id: Option<i64>,
    /// Người đang trực theo lịch của Route (L2). Chỉ có khi nhóm chưa resolve và Route gắn lịch trực.
    oncall: Option<OncallDto>,
    /// Tiến độ escalation (L2). Chỉ có khi nhóm đang Firing và Route gắn Escalation policy.
    escalation: Option<EscalationDto>,
    /// Silence còn hiệu lực do app tạo cho nhóm (L2 Silence sync).
    silences: Vec<super::silences::SilenceDto>,
    /// Incident đang mở có nhóm cùng `cluster` + `namespace` (L3), khi nhóm đang mở và chưa thuộc Incident mở.
    suggested_incident: Option<SuggestedIncidentDto>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedIncidentDto {
    id: Uuid,
    number: i64,
    title: String,
}

/// `step`, `round` đếm từ 1. `nextAt` NULL = đã báo hết các bước. `step` > `steps` = đang chờ ghi "đã báo hết".
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct EscalationDto {
    policy_id: Uuid,
    policy_name: String,
    step: i32,
    steps: i64,
    round: i32,
    rounds: i32,
    next_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OncallDto {
    schedule_id: Uuid,
    schedule_name: String,
    user_id: Option<Uuid>,
    user_name: Option<String>,
    telegram_linked: bool,
}

/// Trạng thái tin Telegram của nhóm: `sent` | `pending` | `failed` (đang thử lại) | `blocked` (chờ Admin sửa) |
/// `storm` (trong tin tóm tắt bão, không có tin gốc riêng).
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

async fn load_details(state: &AppState, id: Uuid) -> AppResult<GroupDetails> {
    let group: GroupDto = sqlx::query_as(AssertSqlSafe(format!("{SELECT_GROUP} WHERE g.id = $1")))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;

    let alerts: Vec<AlertDto> = sqlx::query_as(
        "SELECT a.id, a.integration_id, i.name AS integration_name, a.fingerprint, a.alertname, a.severity, \
           a.namespace, a.instance, a.status, a.resolved_reason, a.labels, a.annotations, a.generator_url, \
           a.starts_at, a.ends_at, a.last_seen_at, (a.alert_group_id IS DISTINCT FROM ga.alert_group_id) AS moved \
         FROM alert_group_alerts ga JOIN alerts a ON a.id = ga.alert_id JOIN integrations i ON i.id = a.integration_id \
         WHERE ga.alert_group_id = $1 \
         ORDER BY (a.status = 'firing') DESC, a.starts_at DESC LIMIT 500",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let timeline: Vec<TimelineDto> = sqlx::query_as(
        "SELECT t.id, t.at, t.kind, t.loud, t.actor_id, u.display_name AS actor_name, t.detail \
         FROM timeline_entries t LEFT JOIN users u ON u.id = t.actor_id \
         WHERE t.alert_group_id = $1 ORDER BY t.id DESC LIMIT 500",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let messages: Vec<MessageDto> = sqlx::query_as(
        "SELECT m.destination_id, d.name AS destination_name, \
           CASE WHEN m.blocked THEN 'blocked' \
                WHEN m.storm_id IS NOT NULL THEN 'storm' \
                WHEN m.dirty AND m.last_error IS NOT NULL THEN 'failed' \
                WHEN m.dirty OR m.message_id IS NULL THEN 'pending' \
                ELSE 'sent' END AS state, \
           m.last_error, m.sent_at, m.next_attempt_at \
         FROM group_messages m LEFT JOIN destinations d ON d.id = m.destination_id \
         WHERE m.alert_group_id = $1 ORDER BY m.id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let storm_id: Option<i64> = sqlx::query_scalar(
        "SELECT storm_id FROM group_messages WHERE alert_group_id = $1 AND storm_id IS NOT NULL LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let oncall: Option<OncallDto> = sqlx::query_as(
        "SELECT s.id AS schedule_id, s.name AS schedule_name, u.id AS user_id, u.display_name AS user_name, \
           COALESCE(u.telegram_user_id IS NOT NULL, false) AS telegram_linked \
         FROM alert_groups g JOIN routes r ON r.id = g.route_id JOIN oncall_schedules s ON s.id = r.oncall_schedule_id \
         LEFT JOIN users u ON u.id = s.current_user_id \
         WHERE g.id = $1 AND g.status <> 'resolved'",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let escalation: Option<EscalationDto> = sqlx::query_as(
        "SELECT p.id AS policy_id, p.name AS policy_name, g.escalation_step + 1 AS step, \
           (SELECT COUNT(*) FROM escalation_steps st WHERE st.policy_id = p.id) AS steps, \
           g.escalation_round + 1 AS round, p.repeat_count + 1 AS rounds, g.next_escalation_at AS next_at \
         FROM alert_groups g JOIN routes r ON r.id = g.route_id JOIN escalation_policies p ON p.id = r.escalation_policy_id \
         WHERE g.id = $1 AND g.status = 'firing' AND g.escalation_step IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let silences = super::silences::of_group(&state.pool, id).await?;

    let suggested_incident: Option<SuggestedIncidentDto> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH keys AS ({keys} WHERE g.id = $1 OR g.incident_id IS NOT NULL) \
         SELECT i.id, i.number, i.title FROM alert_groups g JOIN keys k ON k.id = g.id \
         JOIN alert_groups ig ON ig.id <> g.id JOIN keys ik ON ik.id = ig.id \
           AND ik.cluster = k.cluster AND ik.namespace = k.namespace \
         JOIN incidents i ON i.id = ig.incident_id AND i.status <> 'resolved' \
         WHERE g.id = $1 AND g.status <> 'resolved' \
           AND NOT EXISTS (SELECT 1 FROM incidents oi WHERE oi.id = g.incident_id AND oi.status <> 'resolved') \
         ORDER BY i.declared_at DESC LIMIT 1",
        keys = super::incidents::GROUP_KEYS
    )))
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    Ok(GroupDetails {
        group,
        alerts,
        timeline,
        messages,
        storm_id,
        oncall,
        escalation,
        silences,
        suggested_incident,
    })
}

pub async fn details(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<GroupDetails>> {
    Ok(Json(load_details(&state, id).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CommandBody {
    /// Snooze tới thời điểm này...
    until: Option<DateTime<Utc>>,
    /// ...hoặc trong chừng này phút. Không có cả hai = snooze không hạn.
    minutes: Option<i64>,
    /// Nội dung ghi chú.
    text: Option<String>,
}

pub async fn command(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((id, action)): Path<(Uuid, String)>,
    body: Bytes,
) -> AppResult<Json<GroupDetails>> {
    let body: CommandBody = if body.iter().all(u8::is_ascii_whitespace) {
        CommandBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| AppError::BadRequest(format!("Body không hợp lệ: {e}")))?
    };
    let command = match action.as_str() {
        "ack" => Command::Ack,
        "unack" => Command::Unack,
        "snooze" => {
            let until = match (body.until, body.minutes) {
                (Some(t), _) => Some(t),
                (None, Some(m)) if (1..=60 * 24 * 90).contains(&m) => Some(Utc::now() + Duration::minutes(m)),
                (None, Some(_)) => return Err(AppError::BadRequest("minutes từ 1 đến 129600.".to_owned())),
                (None, None) => None,
            };
            Command::Snooze(until)
        }
        "unsnooze" => Command::Unsnooze,
        "resolve" => Command::Resolve,
        "unresolve" => Command::Unresolve,
        "notes" => Command::Note(body.text.unwrap_or_default()),
        other => return Err(AppError::NotFound(format!("Không có lệnh `{other}`."))),
    };
    groups::execute(&state.pool, id, user.id, command, None).await?;
    Ok(Json(load_details(&state, id).await?))
}
