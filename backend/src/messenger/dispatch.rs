//! Dispatcher: đối chiếu tin Telegram với trạng thái hiện tại của Alert Group.
//!
//! Nhận việc bằng lease `claimed_until` trong một câu lệnh ngắn (không giữ khoá dòng hay `groups::lock` khi gọi mạng),
//! nên groups writer không bao giờ phải chờ Telegram và nhiều replica không gửi trùng.
use super::actions;
use super::render::{self, Action, AlertView, EntryView, GroupView};
use super::telegram::{Telegram, TgError};
use super::CHANNEL;
use crate::metrics::{self, Loop};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::postgres::PgListener;
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, PgPool};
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
    let claimed: Option<Claimed> = sqlx::query_as(
        "UPDATE group_messages SET claimed_until = now() + make_interval(secs => $1) \
         WHERE id = (SELECT id FROM group_messages \
                     WHERE dirty AND NOT blocked AND destination_id IS NOT NULL AND next_attempt_at <= now() \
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
                 WHERE t.alert_group_id = g.id AND t.kind = 'resolved' ORDER BY t.id DESC LIMIT 1) AS resolver_name \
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
    let text = render::render_root(&view, &alerts);
    // Bàn phím là một phần nội dung: tắt / bật `Actions` hay đổi trạng thái đều làm tin gốc được sửa.
    let keyboard = if d.actions {
        actions::keyboard(&status, row.id, false)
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

/// Thời gian chờ trước lần thử thứ `attempts` (đếm từ 1): 5 s × 2^(attempts-1), tối đa 5 phút.
pub fn backoff_seconds(attempts: i32) -> i64 {
    let exp = attempts.clamp(1, 16) - 1;
    (5i64 << exp).min(MAX_BACKOFF_SECONDS)
}

/// Ghi lỗi, hẹn lần thử sau. Trả khoảng nghỉ của cả dispatcher (429 thường áp cho cả chat).
async fn record_failure(d: &Dispatcher, row: &Claimed, error: &TgError) -> anyhow::Result<Duration> {
    let attempts = row.attempts + 1;
    let message = error.to_string();
    let (delay, blocked, forget_root, pause): (i64, bool, bool, Duration) = match error {
        TgError::RetryAfter(s) => (*s as i64, false, false, Duration::from_secs(*s)),
        TgError::MessageGone => (0, false, true, PACE),
        TgError::Fatal(_) => (0, true, false, PACE),
        TgError::Transient(_) | TgError::NotModified => (backoff_seconds(attempts), false, false, PACE),
    };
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
