//! `GET /metrics`: số đo dạng text của Prometheus, viết tay (không thêm dependency).
//!
//! Hai nguồn:
//! - Trong tiến trình: mốc thời gian vòng lặp worker / dispatch chạy gần nhất, số snapshot đã xử lý / lỗi (counter, về 0
//!   khi khởi động lại; Prometheus tự hiểu khi dùng `increase`).
//! - Đọc DB mỗi lần scrape: chỉ truy vấn rẻ (partial index, nhóm đang mở). Mỗi replica trả cùng số liệu DB: rule dùng `max`.
//!
//! Không trả nội dung alert, token hay thông tin người dùng: chỉ số đếm và tên Integration.
use crate::error::AppResult;
use crate::state::AppState;
use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use chrono::Utc;
use std::fmt::Write;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

static WORKER_LAST_RUN: AtomicI64 = AtomicI64::new(0);
static DISPATCH_LAST_RUN: AtomicI64 = AtomicI64::new(0);
static SNAPSHOTS_PROCESSED: AtomicU64 = AtomicU64::new(0);
static SNAPSHOTS_FAILED: AtomicU64 = AtomicU64::new(0);

/// Vòng lặp nền ghi mốc "còn chạy". Vòng chưa từng chạy (ví dụ Telegram tắt) thì không có trong `/metrics`.
#[derive(Clone, Copy)]
pub enum Loop {
    Worker,
    Dispatch,
}

pub fn beat(which: Loop) {
    let slot = match which {
        Loop::Worker => &WORKER_LAST_RUN,
        Loop::Dispatch => &DISPATCH_LAST_RUN,
    };
    slot.store(Utc::now().timestamp(), Ordering::Relaxed);
}

pub fn snapshot_done(failed: bool) {
    let counter = if failed {
        &SNAPSHOTS_FAILED
    } else {
        &SNAPSHOTS_PROCESSED
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Số liệu một lần scrape; tách khỏi handler để `render` là hàm thuần.
#[derive(Default)]
pub struct Sample {
    pub worker_last_run: i64,
    pub dispatch_last_run: i64,
    pub snapshots_processed: u64,
    pub snapshots_failed: u64,
    pub snapshots_pending: i64,
    /// Tuổi (giây) của snapshot `pending` cũ nhất; 0 khi không có.
    pub oldest_pending_age: f64,
    /// Nhóm đang mở theo trạng thái (firing / acknowledged / snoozed).
    pub open_groups: Vec<(String, i64)>,
    /// (tên Integration, tuổi heartbeat giây): chỉ Integration đang bật, có theo dõi và đã từng có heartbeat.
    pub heartbeats: Vec<(String, f64)>,
    pub telegram_pending: i64,
    pub telegram_blocked: i64,
    /// Tuổi (giây) của tin chờ gửi lâu nhất (không tính tin bị chặn); 0 khi không có.
    pub telegram_oldest_pending_age: f64,
    /// Bão cảnh báo đang diễn ra (mỗi Destination tối đa một).
    pub storms_active: i64,
    /// Nhóm đang chạy escalation (còn bước chờ chạy).
    pub escalations_active: i64,
    /// Tin riêng đang chờ gửi.
    pub direct_pending: i64,
    /// Tin riêng gửi lỗi hẳn trong 24 giờ qua (người dùng chưa mở chat với bot, đã chặn bot...).
    pub direct_failed_24h: i64,
    /// (tên Integration, số silence đang hiệu lực, tuổi lần đồng bộ thành công gần nhất giây): Integration có URL.
    pub silences: Vec<(String, i64, Option<f64>)>,
    /// Incident (L3) chưa Resolved theo mức SEV.
    pub incidents_open: Vec<(String, i64)>,
    /// Việc cần làm sau sự cố chưa xong: (quá hạn, chưa quá hạn).
    pub postmortem_actions_open: (i64, i64),
}

/// Giá trị label theo cú pháp text của Prometheus: thoát `\`, `"` và xuống dòng.
fn label(value: &str) -> String {
    value.replace('\\', r"\\").replace('"', "\\\"").replace('\n', r"\n")
}

pub fn render(s: &Sample) -> String {
    let mut out = String::new();
    let mut metric = |name: &str, kind: &str, help: &str, lines: &[(String, String)]| {
        let _ = writeln!(out, "# HELP {name} {help}");
        let _ = writeln!(out, "# TYPE {name} {kind}");
        for (labels, value) in lines {
            let _ = writeln!(out, "{name}{labels} {value}");
        }
    };
    let one = |value: String| vec![(String::new(), value)];

    let loops: Vec<(String, String)> = [("worker", s.worker_last_run), ("dispatch", s.dispatch_last_run)]
        .into_iter()
        .filter(|(_, t)| *t > 0)
        .map(|(name, t)| (format!("{{loop=\"{name}\"}}"), t.to_string()))
        .collect();
    metric(
        "alert_api_loop_last_run_timestamp_seconds",
        "gauge",
        "Lần cuối vòng lặp nền (worker, dispatch) chạy, Unix time.",
        &loops,
    );
    metric(
        "alert_api_snapshots_processed_total",
        "counter",
        "Snapshot đã xử lý xong ở tiến trình này.",
        &one(s.snapshots_processed.to_string()),
    );
    metric(
        "alert_api_snapshots_failed_total",
        "counter",
        "Snapshot xử lý lỗi (status failed) ở tiến trình này.",
        &one(s.snapshots_failed.to_string()),
    );
    metric(
        "alert_api_snapshots_pending",
        "gauge",
        "Snapshot đang chờ xử lý.",
        &one(s.snapshots_pending.to_string()),
    );
    metric(
        "alert_api_snapshots_oldest_pending_age_seconds",
        "gauge",
        "Tuổi snapshot pending cũ nhất (0 khi không có).",
        &one(format!("{:.0}", s.oldest_pending_age)),
    );
    let groups: Vec<(String, String)> = s
        .open_groups
        .iter()
        .map(|(status, n)| (format!("{{status=\"{}\"}}", label(status)), n.to_string()))
        .collect();
    metric(
        "alert_api_open_groups",
        "gauge",
        "Alert Group đang mở theo trạng thái.",
        &groups,
    );
    let heartbeats: Vec<(String, String)> = s
        .heartbeats
        .iter()
        .map(|(name, age)| (format!("{{integration=\"{}\"}}", label(name)), format!("{age:.0}")))
        .collect();
    metric(
        "alert_api_integration_heartbeat_age_seconds",
        "gauge",
        "Tuổi heartbeat (Watchdog) gần nhất của Integration đang bật và có theo dõi heartbeat.",
        &heartbeats,
    );
    metric(
        "alert_api_telegram_messages_pending",
        "gauge",
        "Tin Telegram đang chờ gửi / sửa (không tính tin bị chặn).",
        &one(s.telegram_pending.to_string()),
    );
    metric(
        "alert_api_telegram_messages_blocked",
        "gauge",
        "Tin Telegram bị chặn (bot bị kick, chat không tồn tại...), cần Admin xử lý.",
        &one(s.telegram_blocked.to_string()),
    );
    metric(
        "alert_api_telegram_oldest_pending_age_seconds",
        "gauge",
        "Tuổi tin Telegram chờ gửi lâu nhất (0 khi không có).",
        &one(format!("{:.0}", s.telegram_oldest_pending_age)),
    );
    metric(
        "alert_api_storms_active",
        "gauge",
        "Bão cảnh báo đang diễn ra: nhóm mới của Destination đó gộp vào một tin tóm tắt.",
        &one(s.storms_active.to_string()),
    );
    metric(
        "alert_api_escalations_active",
        "gauge",
        "Alert Group đang chạy escalation (còn bước chờ báo).",
        &one(s.escalations_active.to_string()),
    );
    metric(
        "alert_api_direct_messages",
        "gauge",
        "Tin riêng escalation: pending = đang chờ gửi, failed = gửi lỗi hẳn trong 24 giờ qua.",
        &[
            ("{status=\"pending\"}".to_owned(), s.direct_pending.to_string()),
            ("{status=\"failed\"}".to_owned(), s.direct_failed_24h.to_string()),
        ],
    );
    let integration = |name: &str| format!("{{integration=\"{}\"}}", label(name));
    let active: Vec<(String, String)> = s
        .silences
        .iter()
        .map(|(name, count, _)| (integration(name), count.to_string()))
        .collect();
    metric(
        "alert_api_silences_active",
        "gauge",
        "Silence đang hiệu lực trên Alertmanager của Integration (theo lần đồng bộ gần nhất).",
        &active,
    );
    let ages: Vec<(String, String)> = s
        .silences
        .iter()
        .filter_map(|(name, _, age)| age.map(|a| (integration(name), format!("{a:.0}"))))
        .collect();
    metric(
        "alert_api_silence_sync_age_seconds",
        "gauge",
        "Tuổi lần đồng bộ silence thành công gần nhất của Integration (cảnh báo khi lớn hơn vài phút).",
        &ages,
    );
    let incidents: Vec<(String, String)> = s
        .incidents_open
        .iter()
        .map(|(severity, count)| (format!("{{severity=\"{}\"}}", label(severity)), count.to_string()))
        .collect();
    metric(
        "alert_api_incidents_open",
        "gauge",
        "Incident chưa Resolved theo mức SEV.",
        &incidents,
    );
    let (overdue, on_time) = s.postmortem_actions_open;
    metric(
        "alert_api_postmortem_actions_open",
        "gauge",
        "Việc cần làm sau sự cố chưa xong (overdue = quá hạn).",
        &[
            ("{overdue=\"true\"}".to_owned(), overdue.to_string()),
            ("{overdue=\"false\"}".to_owned(), on_time.to_string()),
        ],
    );
    out
}

pub async fn handler(State(state): State<AppState>) -> AppResult<impl IntoResponse> {
    let pool = &state.pool;
    let (snapshots_pending, oldest_pending_age): (i64, f64) = sqlx::query_as(
        "SELECT count(*), COALESCE(EXTRACT(EPOCH FROM now() - min(received_at)), 0)::float8 \
         FROM snapshots WHERE status = 'pending'",
    )
    .fetch_one(pool)
    .await?;
    let open_groups: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*) FROM alert_groups WHERE status <> 'resolved' GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    let heartbeats: Vec<(String, f64)> = sqlx::query_as(
        "SELECT name, EXTRACT(EPOCH FROM now() - last_heartbeat_at)::float8 FROM integrations \
         WHERE enabled AND heartbeat_monitored AND last_heartbeat_at IS NOT NULL ORDER BY name",
    )
    .fetch_all(pool)
    .await?;
    let (telegram_pending, telegram_blocked, telegram_oldest_pending_age): (i64, i64, f64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE NOT blocked), count(*) FILTER (WHERE blocked), \
           COALESCE(EXTRACT(EPOCH FROM now() - min(updated_at) FILTER (WHERE NOT blocked)), 0)::float8 \
         FROM group_messages WHERE dirty OR blocked",
    )
    .fetch_one(pool)
    .await?;
    // Tin tóm tắt bão bị chặn cũng là tin bị chặn.
    let (storms_active, storms_blocked): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE ended_at IS NULL), count(*) FILTER (WHERE blocked AND NOT finished) FROM storms",
    )
    .fetch_one(pool)
    .await?;
    let escalations_active: i64 =
        sqlx::query_scalar("SELECT count(*) FROM alert_groups WHERE next_escalation_at IS NOT NULL")
            .fetch_one(pool)
            .await?;
    let (direct_pending, direct_failed_24h): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'pending'), \
           count(*) FILTER (WHERE status = 'failed' AND created_at > now() - interval '24 hours') \
         FROM direct_messages WHERE status = 'pending' OR (status = 'failed' AND created_at > now() - interval '24 hours')",
    )
    .fetch_one(pool)
    .await?;

    let silences: Vec<(String, i64, Option<f64>)> = sqlx::query_as(
        "SELECT i.name, (SELECT count(*) FROM am_silences s WHERE s.integration_id = i.id \
           AND s.state = 'active' AND s.ends_at > now()), \
           EXTRACT(EPOCH FROM now() - i.silence_sync_at)::float8 \
         FROM integrations i WHERE i.enabled AND i.alertmanager_url IS NOT NULL ORDER BY i.name",
    )
    .fetch_all(pool)
    .await?;
    let incidents_open: Vec<(String, i64)> = sqlx::query_as(
        "SELECT severity, count(*) FROM incidents WHERE status <> 'resolved' GROUP BY severity ORDER BY severity",
    )
    .fetch_all(pool)
    .await?;
    let postmortem_actions_open: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE due_date < (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date), \
           count(*) FILTER (WHERE due_date IS NULL OR due_date >= (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date) \
         FROM postmortem_actions WHERE done_at IS NULL",
    )
    .fetch_one(pool)
    .await?;

    let body = render(&Sample {
        worker_last_run: WORKER_LAST_RUN.load(Ordering::Relaxed),
        dispatch_last_run: DISPATCH_LAST_RUN.load(Ordering::Relaxed),
        snapshots_processed: SNAPSHOTS_PROCESSED.load(Ordering::Relaxed),
        snapshots_failed: SNAPSHOTS_FAILED.load(Ordering::Relaxed),
        snapshots_pending,
        oldest_pending_age,
        open_groups,
        heartbeats,
        telegram_pending,
        telegram_blocked: telegram_blocked + storms_blocked,
        telegram_oldest_pending_age,
        storms_active,
        escalations_active,
        direct_pending,
        direct_failed_24h,
        silences,
        incidents_open,
        postmortem_actions_open,
    });
    Ok((
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        body,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_prometheus_text() {
        let text = render(&Sample {
            worker_last_run: 1_765_000_000,
            snapshots_failed: 2,
            snapshots_pending: 3,
            oldest_pending_age: 12.6,
            open_groups: vec![("firing".into(), 4)],
            heartbeats: vec![("k8s \"a\"\\b".into(), 61.2)],
            silences: vec![("am".into(), 2, Some(30.4)), ("new".into(), 0, None)],
            incidents_open: vec![("sev2".into(), 1)],
            postmortem_actions_open: (2, 3),
            ..Sample::default()
        });
        // Vòng dispatch chưa chạy (Telegram tắt): không có dòng nào.
        assert!(text.contains("alert_api_loop_last_run_timestamp_seconds{loop=\"worker\"} 1765000000\n"));
        assert!(!text.contains("loop=\"dispatch\""));
        assert!(text.contains("alert_api_snapshots_failed_total 2\n"));
        assert!(text.contains("alert_api_snapshots_oldest_pending_age_seconds 13\n"));
        assert!(text.contains("alert_api_open_groups{status=\"firing\"} 4\n"));
        assert!(text.contains("alert_api_integration_heartbeat_age_seconds{integration=\"k8s \\\"a\\\"\\\\b\"} 61\n"));
        // Mỗi metric có đủ HELP và TYPE, kể cả khi không có dòng giá trị.
        assert_eq!(text.matches("# TYPE ").count(), 17);
        assert_eq!(text.matches("# HELP ").count(), 17);
        assert!(text.contains("alert_api_silences_active{integration=\"am\"} 2\n"));
        assert!(text.contains("alert_api_silence_sync_age_seconds{integration=\"am\"} 30\n"));
        assert!(!text.contains("alert_api_silence_sync_age_seconds{integration=\"new\"}"));
        assert!(text.contains("alert_api_direct_messages{status=\"failed\"} 0\n"));
        assert!(text.contains("alert_api_storms_active 0\n"));
        assert!(text.contains("alert_api_incidents_open{severity=\"sev2\"} 1\n"));
        assert!(text.contains("alert_api_postmortem_actions_open{overdue=\"true\"} 2\n"));
    }
}
