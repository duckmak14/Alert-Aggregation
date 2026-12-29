//! Worker gửi tới Destination Email / Webhook / MS Teams ("kênh"): nhận `channel_deliveries` đến hạn bằng lease (`claimed_until`) trong một câu lệnh ngắn, gửi ngoài
//! transaction, rồi ghi kết quả. Giới hạn tốc độ theo kênh (`Channels:RatePerMinute`) giữ trong bộ nhớ của tiến trình:
//! nhiều replica thì mỗi replica có giới hạn riêng.
use super::send::{self, GroupInfo, Message, SendError};
use super::template::{self, Template};
use crate::config::ChannelsConfig;
use chrono::Utc;
use serde_json::Value;
use sqlx::postgres::PgListener;
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, PgPool};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

const POLL: Duration = Duration::from_secs(5);
const LEASE_SECONDS: f64 = 120.0;
const MAX_ATTEMPTS: i32 = 6;
const MAX_BACKOFF_SECONDS: i64 = 300;
const WINDOW: Duration = Duration::from_secs(60);

pub struct Dispatcher {
    pub pool: PgPool,
    pub settings: Arc<ChannelsConfig>,
    pub http: reqwest::Client,
    pub limiter: Limiter,
}

/// Số lần gửi trong cửa sổ một phút của từng kênh.
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<Uuid, VecDeque<Instant>>>);

impl Limiter {
    /// `Ok` = được gửi ngay; `Err(chờ)` = đã đủ `cap` lần trong một phút, chờ chừng này.
    pub fn admit(&self, channel: Uuid, cap: u32, now: Instant) -> Result<(), Duration> {
        let mut map = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        admit_in(map.entry(channel).or_default(), cap, now)
    }
}

/// Logic giới hạn trên một cửa sổ (hàm thuần để kiểm thử).
pub fn admit_in(window: &mut VecDeque<Instant>, cap: u32, now: Instant) -> Result<(), Duration> {
    while window.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
        window.pop_front();
    }
    if (window.len() as u32) < cap {
        window.push_back(now);
        return Ok(());
    }
    let oldest = window.front().copied().unwrap_or(now);
    let wait = WINDOW.saturating_sub(now.duration_since(oldest));
    Err(wait.max(Duration::from_secs(1)))
}

pub fn spawn(dispatcher: Dispatcher) {
    let dispatcher = Arc::new(dispatcher);
    tokio::spawn(async move {
        loop {
            if let Err(error) = run(&dispatcher).await {
                tracing::error!(
                    error = format!("{error:#}"),
                    "dispatcher kênh gửi dừng, chạy lại sau 5 s"
                );
                tokio::time::sleep(POLL).await;
            }
        }
    });
}

async fn run(d: &Dispatcher) -> anyhow::Result<()> {
    let mut listener = PgListener::connect_with(&d.pool).await?;
    listener.listen(super::CHANNEL).await?;
    loop {
        while process_next(d).await? {}
        if let Ok(Err(error)) = tokio::time::timeout(POLL, listener.recv()).await {
            return Err(error.into());
        }
    }
}

#[derive(FromRow)]
struct Claimed {
    id: i64,
    destination_id: Uuid,
    alert_group_id: Uuid,
    event: String,
    attempts: i32,
    name: String,
    kind: String,
    config: DbJson<Value>,
    secret_enc: Option<Vec<u8>>,
    enabled: bool,
}

/// Xử lý một việc đến hạn. `false` = hết việc.
async fn process_next(d: &Dispatcher) -> anyhow::Result<bool> {
    let claimed: Option<Claimed> = sqlx::query_as(
        "UPDATE channel_deliveries d SET claimed_until = now() + make_interval(secs => $1) \
         FROM destinations c \
         WHERE c.id = d.destination_id AND d.id = ( \
           SELECT id FROM channel_deliveries \
           WHERE status = 'pending' AND destination_id IS NOT NULL AND next_attempt_at <= now() AND (claimed_until IS NULL OR claimed_until < now()) \
           ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING d.id, d.destination_id, d.alert_group_id, d.event, d.attempts, c.name, c.kind, c.config, \
                   c.secret_enc, c.enabled",
    )
    .bind(LEASE_SECONDS)
    .fetch_optional(&d.pool)
    .await?;
    let Some(row) = claimed else {
        return Ok(false);
    };

    if !row.enabled {
        record(d, &row, "skipped", row.attempts, None, 0).await?;
        return Ok(true);
    }
    if let Err(wait) = d
        .limiter
        .admit(row.destination_id, d.settings.rate_per_minute, Instant::now())
    {
        defer(d, row.id, wait).await?;
        return Ok(true);
    }

    match deliver(d, &row).await? {
        Ok(()) => record(d, &row, "sent", row.attempts + 1, None, 0).await?,
        Err(SendError::Fatal(error)) => {
            tracing::warn!(channel = %row.name, delivery = row.id, error = %error, "gửi kênh thất bại, không thử lại");
            record(d, &row, "failed", row.attempts + 1, Some(&error), 0).await?;
        }
        Err(SendError::Transient(error)) => {
            let attempts = row.attempts + 1;
            if attempts >= MAX_ATTEMPTS {
                tracing::warn!(channel = %row.name, delivery = row.id, error = %error, "gửi kênh thất bại sau nhiều lần thử");
                record(d, &row, "failed", attempts, Some(&error), 0).await?;
            } else {
                let backoff = (1i64 << attempts.min(20)).min(MAX_BACKOFF_SECONDS);
                tracing::info!(channel = %row.name, delivery = row.id, error = %error, backoff, "gửi kênh lỗi tạm, sẽ thử lại");
                record(d, &row, "pending", attempts, Some(&error), backoff).await?;
            }
        }
    }
    Ok(true)
}

/// Nội dung tin đọc lúc gửi, rồi gửi theo loại kênh. Lỗi DB được trả ra ngoài (lease tự hết hạn, thử lại sau).
async fn deliver(d: &Dispatcher, row: &Claimed) -> anyhow::Result<Result<(), SendError>> {
    let Some(group): Option<GroupInfo> = sqlx::query_as(
        "SELECT g.id, g.number, g.title, g.status, g.severity, g.firing_count, r.name AS route, \
                u.display_name AS owner \
         FROM alert_groups g LEFT JOIN routes r ON r.id = g.route_id LEFT JOIN users u ON u.id = g.owner_id \
         WHERE g.id = $1",
    )
    .bind(row.alert_group_id)
    .fetch_optional(&d.pool)
    .await?
    else {
        return Ok(Err(SendError::Fatal("nhóm cảnh báo không còn".to_owned())));
    };
    let (public_url, now) = (d.settings.public_url.as_deref(), Utc::now());
    let mut message = send::build(&group, &row.event, public_url, now);
    if row.kind == "email"
        && let Some(raw) = row.config.get("template").filter(|t| !t.is_null())
        && let Some(details) = template::load(&d.pool, row.alert_group_id).await?
    {
        // Mẫu đã kiểm lúc lưu; nếu vẫn hỏng (sửa tay trong DB) thì gửi thư mặc định, không để mất cảnh báo.
        let applied = Template::from_value(raw)
            .and_then(|t| send::apply_template(&mut message, &t, &group, &details, &row.event, public_url, now));
        if let Err(error) = applied {
            tracing::warn!(channel = %row.name, error = %error, "mẫu email hỏng, gửi bằng mẫu mặc định");
        }
    }
    Ok(send_to(d, row, &message).await)
}

async fn send_to(d: &Dispatcher, row: &Claimed, message: &Message) -> Result<(), SendError> {
    send::to_channel(
        &d.settings,
        &d.http,
        &row.kind,
        &row.config.0,
        row.secret_enc.as_deref(),
        message,
    )
    .await
}

/// Ghi trạng thái một việc. `backoff` > 0 chỉ khi còn thử lại (status `pending`).
async fn record(
    d: &Dispatcher,
    row: &Claimed,
    status: &str,
    attempts: i32,
    error: Option<&str>,
    backoff: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE channel_deliveries SET status = $2, attempts = $3, last_error = $4, \
           sent_at = CASE WHEN $2 = 'sent' THEN now() END, \
           next_attempt_at = now() + make_interval(secs => $5), claimed_until = NULL \
         WHERE id = $1",
    )
    .bind(row.id)
    .bind(status)
    .bind(attempts)
    .bind(error)
    .bind(backoff as f64)
    .execute(&d.pool)
    .await?;
    Ok(())
}

/// Hoãn việc vì kênh đã đạt giới hạn tốc độ; không tính là lần thử.
async fn defer(d: &Dispatcher, id: i64, wait: Duration) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE channel_deliveries SET next_attempt_at = now() + make_interval(secs => $2), claimed_until = NULL \
         WHERE id = $1",
    )
    .bind(id)
    .bind(wait.as_secs_f64().ceil())
    .execute(&d.pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_admits_cap_then_waits_for_window() {
        let start = Instant::now();
        let mut window = VecDeque::new();
        for i in 0..3 {
            assert!(admit_in(&mut window, 3, start + Duration::from_millis(i)).is_ok());
        }
        let wait = admit_in(&mut window, 3, start + Duration::from_secs(10)).unwrap_err();
        assert!(
            wait > Duration::from_secs(49) && wait <= Duration::from_secs(60),
            "chờ {wait:?}"
        );
        // Sau khi cửa sổ trôi qua thì được gửi lại.
        assert!(admit_in(&mut window, 3, start + Duration::from_secs(61)).is_ok());
    }
}
