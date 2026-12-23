//! Dispatcher: đối chiếu tin Telegram với trạng thái hiện tại của Alert Group.
//!
//! Nhận việc bằng lease `claimed_until` trong một câu lệnh ngắn (không giữ khoá dòng hay `groups::lock` khi gọi mạng),
//! nên groups writer không bao giờ phải chờ Telegram và nhiều replica không gửi trùng.
use super::actions;
use super::incident::{self, IncidentGroupView, IncidentView};
use super::render::{self, Action, AlertView, EntryView, GroupView, StormGroupView, StormView};
use super::storm;
use super::telegram::{Telegram, TgError};
use super::CHANNEL;
use crate::metrics::{self, Loop};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::postgres::PgListener;
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgPool};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

const POLL: Duration = Duration::from_secs(5);
const LEASE_SECONDS: i32 = 120;
const MAX_BACKOFF_SECONDS: i64 = 300;
/// Khoảng nghỉ tối thiểu giữa hai lần gọi API (Telegram giới hạn ~1 tin/giây mỗi chat).
const PACE: Duration = Duration::from_millis(1100);

pub struct Dispatcher {
    pub pool: PgPool,
    pub telegram: Arc<Telegram>,
    /// Gắn nút thao tác dưới tin gốc (`Telegram:Actions`).
    pub actions: bool,
}

pub fn spawn(dispatcher: Dispatcher) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = run(&dispatcher).await {
                tracing::error!(
                    error = format!("{error:#}"),
                    "messenger dispatcher dừng, chạy lại sau 5 s"
                );
                tokio::time::sleep(POLL).await;
            }
        }
    });
}

async fn run(d: &Dispatcher) -> anyhow::Result<()> {
    let mut listener = PgListener::connect_with(&d.pool).await?;
    listener.listen(CHANNEL).await?;
    loop {
        metrics::beat(Loop::Dispatch);
        while let Some(pause) = process_next(d).await? {
            metrics::beat(Loop::Dispatch);
            tokio::time::sleep(pause).await;
        }
        if let Ok(Err(error)) = tokio::time::timeout(POLL, listener.recv()).await {
            return Err(error.into());
        }
    }
}

#[derive(FromRow)]
struct Claimed {
    id: i64,
    alert_group_id: Uuid,
    chat_id: i64,
    message_thread_id: Option<i64>,
    message_id: Option<i64>,
    rendered_hash: Option<String>,
    version: i64,
    last_timeline_id_sent: i64,
    attempts: i32,
}

#[derive(FromRow)]
struct GroupRow {
    number: i64,
    title: String,
    status: String,
    severity: String,
    resolved_by: Option<String>,
    snoozed_until: Option<DateTime<Utc>>,
    firing_count: i32,
    route_name: Option<String>,
    owner_name: Option<String>,
    resolver_name: Option<String>,
    oncall_name: Option<String>,
    incident_number: Option<i64>,
    /// Nhóm chưa thuộc Incident đang mở: hiện nút `🚨 Incident`.
    can_declare: bool,
}

#[derive(FromRow)]
struct AlertRow {
    alertname: String,
    status: String,
    labels: DbJson<BTreeMap<String, String>>,
    annotations: DbJson<BTreeMap<String, String>>,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct EntryRow {
    id: i64,
    kind: String,
    detail: DbJson<Value>,
}

/// Xử lý một tin đến hạn. `None` = hết việc; `Some(pause)` = còn việc, nghỉ chừng này trước lần sau.
async fn process_next(d: &Dispatcher) -> anyhow::Result<Option<Duration>> {
    // Tin tóm tắt bão đi trước: đang bão thì nó thay cho hàng chục tin gốc. Nhịp sửa đã giãn bằng `next_attempt_at`.
    if let Some(pause) = process_storm(d).await? {
        return Ok(Some(pause));
    }
    // Tin riêng escalation: ít và gấp, đi trước tin gốc.
    if let Some(pause) = process_direct(d).await? {
        return Ok(Some(pause));
    }
    // Incident (L3): ít, do người khai báo, đi trước tin gốc từng nhóm.
    if let Some(pause) = process_incident(d).await? {
        return Ok(Some(pause));
    }
    let claimed: Option<Claimed> = sqlx::query_as(
        "UPDATE group_messages SET claimed_until = now() + make_interval(secs => $1) \
         WHERE id = (SELECT id FROM group_messages \
                     WHERE dirty AND NOT blocked AND destination_id IS NOT NULL AND storm_id IS NULL \
                       AND next_attempt_at <= now() \
                       AND (claimed_until IS NULL OR claimed_until < now()) \
                     ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING id, alert_group_id, chat_id, message_thread_id, message_id, rendered_hash, version, \
                   last_timeline_id_sent, attempts",
    )
    .bind(LEASE_SECONDS as f64)
    .fetch_optional(&d.pool)
    .await?;
    let Some(row) = claimed else {
        return Ok(None);
    };

    match deliver(d, &row).await {
        Ok(called) => {
            sqlx::query(
                "UPDATE group_messages SET claimed_until = NULL, attempts = 0, last_error = NULL, \
                   dirty = (version <> $2), updated_at = now() WHERE id = $1",
            )
            .bind(row.id)
            .bind(row.version)
            .execute(&d.pool)
            .await?;
            Ok(Some(if called { PACE } else { Duration::ZERO }))
        }
        Err(Failure::Db(error)) => {
            // Lease tự hết hạn; thử lại sau.
            Err(error)
        }
        Err(Failure::Telegram(error)) => {
            let pause = record_failure(d, &row, &error).await?;
            Ok(Some(pause))
        }
    }
}

enum Failure {
    Telegram(TgError),
    Db(anyhow::Error),
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Failure::Db(error.into())
    }
}

impl From<TgError> for Failure {
    fn from(error: TgError) -> Self {
        Failure::Telegram(error)
    }
}

/// Gửi / sửa tin gốc và gửi reply. Lưu tiến độ ngay sau mỗi lần gọi thành công, để lỗi giữa chừng không gửi trùng.
/// Trả `true` nếu có gọi Telegram.
async fn deliver(d: &Dispatcher, row: &Claimed) -> Result<bool, Failure> {
    let Some(group): Option<GroupRow> = sqlx::query_as(
        "SELECT g.number, g.title, g.status, g.severity, g.resolved_by, g.snoozed_until, g.firing_count, \
                r.name AS route_name, u.display_name AS owner_name, \
                (SELECT ru.display_name FROM timeline_entries t JOIN users ru ON ru.id = t.actor_id \
                 WHERE t.alert_group_id = g.id AND t.kind = 'resolved' ORDER BY t.id DESC LIMIT 1) AS resolver_name, \
                (SELECT ou.display_name FROM oncall_schedules s JOIN users ou ON ou.id = s.current_user_id \
                 WHERE s.id = r.oncall_schedule_id) AS oncall_name, \
                (SELECT i.number FROM incidents i WHERE i.id = g.incident_id) AS incident_number, \
                NOT EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved') \
                  AS can_declare \
         FROM alert_groups g LEFT JOIN routes r ON r.id = g.route_id LEFT JOIN users u ON u.id = g.owner_id \
         WHERE g.id = $1",
    )
    .bind(row.alert_group_id)
    .fetch_optional(&d.pool)
    .await?
    else {
        return Ok(false);
    };
    // Nhóm đang mở: alert đang firing. Nhóm đã resolve: các alert của nhóm, mới kết thúc trước.
    let alerts: Vec<AlertRow> = sqlx::query_as(
        "SELECT alertname, status, labels, annotations, starts_at, ends_at FROM alerts \
         WHERE alert_group_id = $1 AND ($2 OR status = 'firing') \
         ORDER BY CASE WHEN $2 THEN ends_at END DESC NULLS LAST, starts_at, id LIMIT 50",
    )
    .bind(row.alert_group_id)
    .bind(group.status == "resolved")
    .fetch_all(&d.pool)
    .await?;
    let entries: Vec<EntryRow> = sqlx::query_as(
        "SELECT id, kind, detail FROM timeline_entries WHERE alert_group_id = $1 AND loud AND id > $2 ORDER BY id",
    )
    .bind(row.alert_group_id)
    .bind(row.last_timeline_id_sent)
    .fetch_all(&d.pool)
    .await?;

    let view = GroupView {
        number: group.number,
        title: group.title,
        status: group.status,
        severity: group.severity,
        resolved_by: group.resolved_by,
        snoozed_until: group.snoozed_until,
        firing_count: group.firing_count,
        route_name: group.route_name,
        owner_name: group.owner_name,
        resolver_name: group.resolver_name,
        oncall_name: group.oncall_name,
        incident_number: group.incident_number,
    };
    let alerts: Vec<AlertView> = alerts
        .into_iter()
        .map(|a| AlertView {
            alertname: a.alertname,
            status: a.status,
            labels: a.labels.0,
            annotations: a.annotations.0,
            starts_at: a.starts_at,
            ends_at: a.ends_at,
        })
        .collect();
    let entries: Vec<EntryView> = entries
        .into_iter()
        .map(|e| EntryView {
            id: e.id,
            kind: e.kind,
            detail: e.detail.0,
        })
        .collect();

    let status = view.status.clone();
    let can_declare = group.can_declare;
    let text = render::render_root(&view, &alerts);
    // Bàn phím là một phần nội dung: tắt / bật `Actions` hay đổi trạng thái đều làm tin gốc được sửa.
    let keyboard = if d.actions {
        actions::keyboard(&status, row.id, actions::Menu::None, can_declare)
    } else {
        None
    };
    let hash = render::content_hash(&match &keyboard {
        Some(k) => format!("{text}\n{k}"),
        None => text.clone(),
    });
    let actions = render::plan(
        row.message_id.is_some(),
        &hash,
        row.rendered_hash.as_deref(),
        render::render_replies(&entries),
    );

    let mut message_id = row.message_id;
    let mut called = false;
    for action in actions {
        if called {
            tokio::time::sleep(PACE).await;
        }
        called = true;
        match action {
            Action::SendRoot { up_to } => {
                let id = d
                    .telegram
                    .send_message(row.chat_id, row.message_thread_id, &text, None, keyboard.as_ref())
                    .await?;
                message_id = Some(id);
                sqlx::query(
                    "UPDATE group_messages SET message_id = $2, rendered_hash = $3, sent_at = now(), updated_at = now(), \
                       last_timeline_id_sent = GREATEST(last_timeline_id_sent, COALESCE($4, 0)) \
                     WHERE id = $1",
                )
                .bind(row.id)
                .bind(id)
                .bind(&hash)
                .bind(up_to)
                .execute(&d.pool)
                .await?;
            }
            Action::EditRoot => {
                let id = message_id.expect("EditRoot chỉ có khi đã có tin gốc");
                d.telegram
                    .edit_message_text(row.chat_id, id, &text, keyboard.as_ref())
                    .await?;
                sqlx::query("UPDATE group_messages SET rendered_hash = $2, updated_at = now() WHERE id = $1")
                    .bind(row.id)
                    .bind(&hash)
                    .execute(&d.pool)
                    .await?;
            }
            Action::Reply { text, up_to } => {
                let root = message_id.expect("reply luôn sau tin gốc");
                d.telegram
                    .send_message(row.chat_id, row.message_thread_id, &text, Some(root), None)
                    .await?;
                sqlx::query("UPDATE group_messages SET last_timeline_id_sent = $2, updated_at = now() WHERE id = $1")
                    .bind(row.id)
                    .bind(up_to)
                    .execute(&d.pool)
                    .await?;
            }
        }
    }
    Ok(called)
}

#[derive(FromRow)]
struct ClaimedStorm {
    id: i64,
    destination_id: Uuid,
    chat_id: i64,
    message_thread_id: Option<i64>,
    message_id: Option<i64>,
    rendered_hash: Option<String>,
    version: i64,
    attempts: i32,
    started_at: DateTime<Utc>,
    ended_at: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct StormGroupRow {
    number: i64,
    title: String,
    status: String,
    severity: String,
    firing_count: i32,
    snoozed_until: Option<DateTime<Utc>>,
    owner_name: Option<String>,
    created_at: DateTime<Utc>,
}

/// Gửi / sửa một tin tóm tắt bão đến hạn. `None` = không có bão nào cần gửi.
async fn process_storm(d: &Dispatcher) -> anyhow::Result<Option<Duration>> {
    let claimed: Option<ClaimedStorm> = sqlx::query_as(
        "UPDATE storms SET claimed_until = now() + make_interval(secs => $1) \
         WHERE id = (SELECT id FROM storms \
                     WHERE dirty AND NOT blocked AND NOT finished AND next_attempt_at <= now() \
                       AND (claimed_until IS NULL OR claimed_until < now()) \
                     ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING id, destination_id, chat_id, message_thread_id, message_id, rendered_hash, version, attempts, \
                   started_at, ended_at",
    )
    .bind(LEASE_SECONDS as f64)
    .fetch_optional(&d.pool)
    .await?;
    let Some(row) = claimed else {
        return Ok(None);
    };

    match deliver_storm(d, &row).await {
        Ok((called, finished)) => {
            // Lần sửa sau cách ít nhất EDIT_INTERVAL_SECONDS; lần sửa cuối (hết bão, mọi nhóm resolve) được `touch`
            // / `end_quiet` kéo về `now()`. Bão chỉ khép khi không có thay đổi mới trong lúc gửi.
            sqlx::query(
                "UPDATE storms SET claimed_until = NULL, attempts = 0, last_error = NULL, \
                   finished = ($3 AND version = $2), dirty = (version <> $2), \
                   last_edit_at = CASE WHEN $4 THEN now() ELSE last_edit_at END, \
                   next_attempt_at = CASE WHEN $4 THEN now() + make_interval(secs => $5) ELSE next_attempt_at END \
                 WHERE id = $1",
            )
            .bind(row.id)
            .bind(row.version)
            .bind(finished)
            .bind(called)
            .bind(f64::from(storm::EDIT_INTERVAL_SECONDS))
            .execute(&d.pool)
            .await?;
            if finished {
                tracing::info!(storm = row.id, "tin tóm tắt bão đã khép");
            }
            Ok(Some(if called { PACE } else { Duration::ZERO }))
        }
        Err(Failure::Db(error)) => Err(error),
        Err(Failure::Telegram(error)) => {
            let attempts = row.attempts + 1;
            let message = error.to_string();
            let (delay, blocked, forget_root, pause) = classify(&error, attempts);
            tracing::warn!(storm = row.id, attempts, blocked, error = %message, "gửi tin tóm tắt bão lỗi");
            sqlx::query(
                "UPDATE storms SET claimed_until = NULL, attempts = $2, last_error = $3, blocked = $4, \
                   next_attempt_at = now() + make_interval(secs => $5), \
                   message_id = CASE WHEN $6 THEN NULL ELSE message_id END, \
                   rendered_hash = CASE WHEN $6 THEN NULL ELSE rendered_hash END \
                 WHERE id = $1",
            )
            .bind(row.id)
            .bind(attempts)
            .bind(&message)
            .bind(blocked)
            .bind(delay as f64)
            .bind(forget_root)
            .execute(&d.pool)
            .await?;
            Ok(Some(pause))
        }
    }
}

/// Trả (có gọi Telegram, bão đã xong: hết bão và không còn nhóm mở).
async fn deliver_storm(d: &Dispatcher, row: &ClaimedStorm) -> Result<(bool, bool), Failure> {
    let destination_name: String = sqlx::query_scalar("SELECT name FROM destinations WHERE id = $1")
        .bind(row.destination_id)
        .fetch_optional(&d.pool)
        .await?
        .unwrap_or_default();
    let groups: Vec<StormGroupRow> = sqlx::query_as(
        "SELECT g.number, g.title, g.status, g.severity, g.firing_count, g.snoozed_until, \
                u.display_name AS owner_name, g.created_at \
         FROM group_messages m JOIN alert_groups g ON g.id = m.alert_group_id \
         LEFT JOIN users u ON u.id = g.owner_id \
         WHERE m.storm_id = $1",
    )
    .bind(row.id)
    .fetch_all(&d.pool)
    .await?;
    let groups: Vec<StormGroupView> = groups
        .into_iter()
        .map(|g| StormGroupView {
            number: g.number,
            title: g.title,
            status: g.status,
            severity: g.severity,
            firing_count: g.firing_count,
            snoozed_until: g.snoozed_until,
            owner_name: g.owner_name,
            created_at: g.created_at,
        })
        .collect();
    let finished = row.ended_at.is_some() && groups.iter().all(|g| g.status == "resolved");
    let text = render::render_storm(
        &StormView {
            destination_name,
            started_at: row.started_at,
            ended_at: row.ended_at,
        },
        &groups,
    );
    let hash = render::content_hash(&text);

    let called = match row.message_id {
        None => {
            let id = d
                .telegram
                .send_message(row.chat_id, row.message_thread_id, &text, None, None)
                .await?;
            sqlx::query("UPDATE storms SET message_id = $2, rendered_hash = $3, sent_at = now() WHERE id = $1")
                .bind(row.id)
                .bind(id)
                .bind(&hash)
                .execute(&d.pool)
                .await?;
            true
        }
        Some(_) if row.rendered_hash.as_deref() == Some(hash.as_str()) => false,
        Some(id) => {
            d.telegram.edit_message_text(row.chat_id, id, &text, None).await?;
            sqlx::query("UPDATE storms SET rendered_hash = $2 WHERE id = $1")
                .bind(row.id)
                .bind(&hash)
                .execute(&d.pool)
                .await?;
            true
        }
    };
    Ok((called, finished))
}

/// Tin riêng thử tối đa chừng này lần rồi bỏ (`failed`).
const MAX_DIRECT_ATTEMPTS: i32 = 5;

#[derive(FromRow)]
struct ClaimedDirect {
    id: i64,
    alert_group_id: Option<Uuid>,
    incident_id: Option<Uuid>,
    telegram_user_id: i64,
    timeline_entry_id: Option<i64>,
    attempts: i32,
}

#[derive(FromRow)]
struct DirectGroupRow {
    number: i64,
    title: String,
    status: String,
    severity: String,
    firing_count: i32,
    route_name: Option<String>,
    destination_name: Option<String>,
}

/// Gửi một tin riêng (escalation) đến hạn. Nhóm đã rời Firing lúc gửi thì bỏ (`skipped`).
async fn process_direct(d: &Dispatcher) -> anyhow::Result<Option<Duration>> {
    let claimed: Option<ClaimedDirect> = sqlx::query_as(
        "UPDATE direct_messages SET claimed_until = now() + make_interval(secs => $1) \
         WHERE id = (SELECT id FROM direct_messages \
                     WHERE status = 'pending' AND next_attempt_at <= now() \
                       AND (claimed_until IS NULL OR claimed_until < now()) \
                     ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING id, alert_group_id, incident_id, telegram_user_id, timeline_entry_id, attempts",
    )
    .bind(LEASE_SECONDS as f64)
    .fetch_optional(&d.pool)
    .await?;
    let Some(row) = claimed else {
        return Ok(None);
    };
    let finish = |status: &'static str, error: Option<String>, message_id: Option<i64>| {
        sqlx::query(
            "UPDATE direct_messages SET status = $2, last_error = $3, claimed_until = NULL, message_id = $4, \
               sent_at = CASE WHEN $2 = 'sent' THEN now() END WHERE id = $1",
        )
        .bind(row.id)
        .bind(status)
        .bind(error)
        .bind(message_id)
    };

    let prepared = match (row.alert_group_id, row.incident_id) {
        (Some(group_id), _) => direct_for_group(d, group_id, row.timeline_entry_id).await?,
        (None, Some(incident_id)) => direct_for_incident(d, incident_id, row.timeline_entry_id, row.id).await?,
        (None, None) => None,
    };
    let Some((text, keyboard)) = prepared else {
        finish("skipped", None, None).execute(&d.pool).await?;
        return Ok(Some(Duration::ZERO));
    };
    match d
        .telegram
        .send_message(row.telegram_user_id, None, &text, None, keyboard.as_ref())
        .await
    {
        Ok(message_id) => {
            finish("sent", None, Some(message_id)).execute(&d.pool).await?;
            Ok(Some(PACE))
        }
        Err(error) => {
            let attempts = row.attempts + 1;
            let message = error.to_string();
            tracing::warn!(direct_message = row.id, attempts, error = %message, "gửi tin riêng lỗi");
            // 400 / 403: người dùng chưa mở chat với bot hoặc đã chặn bot — thử lại cũng vô ích.
            let (give_up, delay, pause) = match &error {
                TgError::Fatal(_) => (true, 0, PACE),
                TgError::RetryAfter(s) => (false, *s as i64, Duration::from_secs(*s)),
                _ => (attempts >= MAX_DIRECT_ATTEMPTS, backoff_seconds(attempts), PACE),
            };
            if give_up {
                finish("failed", Some(message), None).execute(&d.pool).await?;
            } else {
                sqlx::query(
                    "UPDATE direct_messages SET attempts = $2, last_error = $3, claimed_until = NULL, \
                       next_attempt_at = now() + make_interval(secs => $4) WHERE id = $1",
                )
                .bind(row.id)
                .bind(attempts)
                .bind(&message)
                .bind(delay as f64)
                .execute(&d.pool)
                .await?;
            }
            Ok(Some(pause))
        }
    }
}

async fn entry_detail(d: &Dispatcher, table: &str, id: Option<i64>) -> anyhow::Result<Value> {
    Ok(match id {
        Some(id) => {
            sqlx::query_scalar::<_, DbJson<Value>>(AssertSqlSafe(format!("SELECT detail FROM {table} WHERE id = $1")))
                .bind(id)
                .fetch_optional(&d.pool)
                .await?
                .map(|j| j.0)
                .unwrap_or_default()
        }
        None => Value::Null,
    })
}

/// Tin riêng escalation: nhóm đã rời Firing → `None` (bỏ).
async fn direct_for_group(
    d: &Dispatcher,
    group_id: Uuid,
    entry_id: Option<i64>,
) -> anyhow::Result<Option<(String, Option<Value>)>> {
    let group: Option<DirectGroupRow> = sqlx::query_as(
        "SELECT g.number, g.title, g.status, g.severity, g.firing_count, r.name AS route_name, \
           (SELECT string_agg(d.name, ', ' ORDER BY rd.position) FROM route_destinations rd \
              JOIN destinations d ON d.id = rd.destination_id AND d.enabled WHERE rd.route_id = r.id) AS destination_name \
         FROM alert_groups g LEFT JOIN routes r ON r.id = g.route_id \
         WHERE g.id = $1",
    )
    .bind(group_id)
    .fetch_optional(&d.pool)
    .await?;
    let Some(group) = group.filter(|g| g.status == "firing") else {
        return Ok(None);
    };
    let detail = entry_detail(d, "timeline_entries", entry_id).await?;
    let view = render::DirectView {
        number: group.number,
        title: group.title,
        severity: group.severity,
        firing_count: group.firing_count,
        route_name: group.route_name,
        destination_name: group.destination_name,
    };
    Ok(Some((render::render_direct(&view, &detail), None)))
}

#[derive(FromRow)]
struct DirectIncidentRow {
    number: i64,
    title: String,
    severity: String,
    status: String,
    commander_name: Option<String>,
    destination_name: Option<String>,
}

/// Tin riêng báo người hỗ trợ Incident, kèm nút Tham gia. Incident đã xử lý / người đó đã tham gia → `None` (bỏ).
async fn direct_for_incident(
    d: &Dispatcher,
    incident_id: Uuid,
    entry_id: Option<i64>,
    direct_message_id: i64,
) -> anyhow::Result<Option<(String, Option<Value>)>> {
    let row: Option<DirectIncidentRow> = sqlx::query_as(
        "SELECT i.number, i.title, i.severity, i.status, u.display_name AS commander_name, \
           dd.name AS destination_name \
         FROM incidents i LEFT JOIN users u ON u.id = i.commander_id \
         LEFT JOIN destinations dd ON dd.id = i.destination_id AND dd.enabled \
         WHERE i.id = $1 AND i.status <> 'resolved' \
           AND NOT EXISTS (SELECT 1 FROM direct_messages m JOIN incident_responders r \
                           ON r.incident_id = m.incident_id AND r.user_id = m.user_id \
                           WHERE m.id = $2 AND r.joined_at IS NOT NULL)",
    )
    .bind(incident_id)
    .bind(direct_message_id)
    .fetch_optional(&d.pool)
    .await?;
    let Some(i) = row else {
        return Ok(None);
    };
    let detail = entry_detail(d, "incident_events", entry_id).await?;
    let view = incident::ResponderDirectView {
        number: i.number,
        title: i.title,
        severity: i.severity,
        status: i.status,
        commander_name: i.commander_name,
        destination_name: i.destination_name,
    };
    let text = incident::render_responder_direct(&view, &detail);
    Ok(Some((text, Some(actions::join_keyboard(direct_message_id)))))
}

#[derive(FromRow)]
struct ClaimedIncident {
    id: i64,
    incident_id: Uuid,
    chat_id: i64,
    message_thread_id: Option<i64>,
    message_id: Option<i64>,
    rendered_hash: Option<String>,
    version: i64,
    last_event_id_sent: i64,
    attempts: i32,
}

#[derive(FromRow)]
struct IncidentRow {
    number: i64,
    title: String,
    severity: String,
    status: String,
    summary: String,
    commander_name: Option<String>,
    declared_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
}

/// Gửi / sửa tin gốc Incident (L3) và reply sự kiện loud. `None` = không có tin nào đến hạn.
async fn process_incident(d: &Dispatcher) -> anyhow::Result<Option<Duration>> {
    let claimed: Option<ClaimedIncident> = sqlx::query_as(
        "UPDATE incident_messages SET claimed_until = now() + make_interval(secs => $1) \
         WHERE id = (SELECT id FROM incident_messages \
                     WHERE dirty AND NOT blocked AND destination_id IS NOT NULL AND next_attempt_at <= now() \
                       AND (claimed_until IS NULL OR claimed_until < now()) \
                     ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING id, incident_id, chat_id, message_thread_id, message_id, rendered_hash, version, \
                   last_event_id_sent, attempts",
    )
    .bind(LEASE_SECONDS as f64)
    .fetch_optional(&d.pool)
    .await?;
    let Some(row) = claimed else {
        return Ok(None);
    };

    match deliver_incident(d, &row).await {
        Ok(called) => {
            sqlx::query(
                "UPDATE incident_messages SET claimed_until = NULL, attempts = 0, last_error = NULL, \
                   dirty = (version <> $2), updated_at = now() WHERE id = $1",
            )
            .bind(row.id)
            .bind(row.version)
            .execute(&d.pool)
            .await?;
            Ok(Some(if called { PACE } else { Duration::ZERO }))
        }
        Err(Failure::Db(error)) => Err(error),
        Err(Failure::Telegram(error)) => {
            let attempts = row.attempts + 1;
            let message = error.to_string();
            let (delay, blocked, forget_root, pause) = classify(&error, attempts);
            tracing::warn!(incident_message = row.id, attempts, blocked, error = %message, "gửi tin Incident lỗi");
            sqlx::query(
                "UPDATE incident_messages SET claimed_until = NULL, attempts = $2, last_error = $3, blocked = $4, \
                   next_attempt_at = now() + make_interval(secs => $5), \
                   message_id = CASE WHEN $6 THEN NULL ELSE message_id END, \
                   rendered_hash = CASE WHEN $6 THEN NULL ELSE rendered_hash END, updated_at = now() \
                 WHERE id = $1",
            )
            .bind(row.id)
            .bind(attempts)
            .bind(&message)
            .bind(blocked)
            .bind(delay as f64)
            .bind(forget_root)
            .execute(&d.pool)
            .await?;
            Ok(Some(pause))
        }
    }
}

/// Như `deliver` của nhóm: lưu tiến độ ngay sau mỗi lần gọi thành công. Trả `true` nếu có gọi Telegram.
async fn deliver_incident(d: &Dispatcher, row: &ClaimedIncident) -> Result<bool, Failure> {
    let Some(i): Option<IncidentRow> = sqlx::query_as(
        "SELECT i.number, i.title, i.severity, i.status, i.summary, u.display_name AS commander_name, \
                i.declared_at, i.resolved_at \
         FROM incidents i LEFT JOIN users u ON u.id = i.commander_id WHERE i.id = $1",
    )
    .bind(row.incident_id)
    .fetch_optional(&d.pool)
    .await?
    else {
        return Ok(false);
    };
    let groups: Vec<(i64, String)> =
        sqlx::query_as("SELECT number, status FROM alert_groups WHERE incident_id = $1 ORDER BY number")
            .bind(row.incident_id)
            .fetch_all(&d.pool)
            .await?;
    let responders: Vec<(String, bool)> = sqlx::query_as(
        "SELECT u.display_name, r.joined_at IS NOT NULL FROM incident_responders r JOIN users u ON u.id = r.user_id \
         WHERE r.incident_id = $1 ORDER BY r.added_at, u.display_name",
    )
    .bind(row.incident_id)
    .fetch_all(&d.pool)
    .await?;
    let entries: Vec<EntryRow> = sqlx::query_as(
        "SELECT id, kind, detail FROM incident_events WHERE incident_id = $1 AND loud AND id > $2 ORDER BY id",
    )
    .bind(row.incident_id)
    .bind(row.last_event_id_sent)
    .fetch_all(&d.pool)
    .await?;

    let view = IncidentView {
        number: i.number,
        title: i.title,
        severity: i.severity,
        status: i.status,
        summary: i.summary,
        commander_name: i.commander_name,
        declared_at: i.declared_at,
        resolved_at: i.resolved_at,
        responders,
    };
    let groups: Vec<IncidentGroupView> = groups
        .into_iter()
        .map(|(number, status)| IncidentGroupView { number, status })
        .collect();
    let entries: Vec<EntryView> = entries
        .into_iter()
        .map(|e| EntryView {
            id: e.id,
            kind: e.kind,
            detail: e.detail.0,
        })
        .collect();
    let text = incident::render_root(&view, &groups);
    let hash = render::content_hash(&text);
    let actions = render::plan(
        row.message_id.is_some(),
        &hash,
        row.rendered_hash.as_deref(),
        incident::render_replies(&entries),
    );

    let mut message_id = row.message_id;
    let mut called = false;
    for action in actions {
        if called {
            tokio::time::sleep(PACE).await;
        }
        called = true;
        match action {
            Action::SendRoot { up_to } => {
                let id = d
                    .telegram
                    .send_message(row.chat_id, row.message_thread_id, &text, None, None)
                    .await?;
                message_id = Some(id);
                sqlx::query(
                    "UPDATE incident_messages SET message_id = $2, rendered_hash = $3, sent_at = now(), \
                       updated_at = now(), last_event_id_sent = GREATEST(last_event_id_sent, COALESCE($4, 0)) \
                     WHERE id = $1",
                )
                .bind(row.id)
                .bind(id)
                .bind(&hash)
                .bind(up_to)
                .execute(&d.pool)
                .await?;
            }
            Action::EditRoot => {
                let id = message_id.expect("EditRoot chỉ có khi đã có tin gốc");
                d.telegram.edit_message_text(row.chat_id, id, &text, None).await?;
                sqlx::query("UPDATE incident_messages SET rendered_hash = $2, updated_at = now() WHERE id = $1")
                    .bind(row.id)
                    .bind(&hash)
                    .execute(&d.pool)
                    .await?;
            }
            Action::Reply { text, up_to } => {
                let root = message_id.expect("reply luôn sau tin gốc");
                d.telegram
                    .send_message(row.chat_id, row.message_thread_id, &text, Some(root), None)
                    .await?;
                sqlx::query("UPDATE incident_messages SET last_event_id_sent = $2, updated_at = now() WHERE id = $1")
                    .bind(row.id)
                    .bind(up_to)
                    .execute(&d.pool)
                    .await?;
            }
        }
    }
    Ok(called)
}

/// Thời gian chờ trước lần thử thứ `attempts` (đếm từ 1): 5 s × 2^(attempts-1), tối đa 5 phút.
pub fn backoff_seconds(attempts: i32) -> i64 {
    let exp = attempts.clamp(1, 16) - 1;
    (5i64 << exp).min(MAX_BACKOFF_SECONDS)
}

/// Cách xử lý lỗi Telegram: (chờ bao lâu, chặn tin, quên tin đã gửi để gửi lại, nghỉ của cả dispatcher).
fn classify(error: &TgError, attempts: i32) -> (i64, bool, bool, Duration) {
    match error {
        TgError::RetryAfter(s) => (*s as i64, false, false, Duration::from_secs(*s)),
        TgError::MessageGone => (0, false, true, PACE),
        TgError::Fatal(_) => (0, true, false, PACE),
        TgError::Transient(_) | TgError::NotModified => (backoff_seconds(attempts), false, false, PACE),
    }
}

/// Ghi lỗi, hẹn lần thử sau. Trả khoảng nghỉ của cả dispatcher (429 thường áp cho cả chat).
async fn record_failure(d: &Dispatcher, row: &Claimed, error: &TgError) -> anyhow::Result<Duration> {
    let attempts = row.attempts + 1;
    let message = error.to_string();
    let (delay, blocked, forget_root, pause) = classify(error, attempts);
    tracing::warn!(group_message = row.id, attempts, blocked, error = %message, "gửi Telegram lỗi");
    sqlx::query(
        "UPDATE group_messages SET claimed_until = NULL, attempts = $2, last_error = $3, blocked = $4, \
           next_attempt_at = now() + make_interval(secs => $5), \
           message_id = CASE WHEN $6 THEN NULL ELSE message_id END, \
           rendered_hash = CASE WHEN $6 THEN NULL ELSE rendered_hash END, \
           updated_at = now() \
         WHERE id = $1",
    )
    .bind(row.id)
    .bind(attempts)
    .bind(&message)
    .bind(blocked)
    .bind(delay as f64)
    .bind(forget_root)
    .execute(&d.pool)
    .await?;
    Ok(pause)
}

#[cfg(test)]
mod tests {
    use super::backoff_seconds;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff_seconds(1), 5);
        assert_eq!(backoff_seconds(2), 10);
        assert_eq!(backoff_seconds(4), 40);
        assert_eq!(backoff_seconds(7), 300);
        assert_eq!(backoff_seconds(100), 300);
    }
}
