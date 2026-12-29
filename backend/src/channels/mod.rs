//! Gửi theo sự kiện tới Destination loại Email (SMTP), Webhook và MS Teams. Xem `design/plans/destination-kinds.md`.
//! Trong module này "kênh" là một Destination khác Telegram (Telegram có tin sống riêng, xem `messenger`).
//!
//! - Đường ghi (groups writer, đang giữ `groups::lock`) chỉ **xếp hàng**: [`enqueue`] ghi `channel_deliveries` trong cùng
//!   transaction với sự kiện timeline. Không gọi mạng trong lock.
//! - [`dispatch`] chạy nền, nhận việc bằng lease rồi gửi ngoài transaction (cùng mẫu với `messenger::dispatch`).
//! - Kênh là thông báo một chiều: không sửa, không reply như tin Telegram.
pub mod crypto;
pub mod dispatch;
pub mod send;
pub mod template;

use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

pub const CHANNEL: &str = "channel_deliveries";

/// `critical` > `warning` > `info`, như `messenger::SEVERITY_ALLOWED`.
const SEVERITY_ALLOWED: &str = "(CASE g.severity WHEN 'critical' THEN 3 WHEN 'warning' THEN 2 ELSE 1 END) >= \
     (CASE c.min_severity WHEN 'critical' THEN 3 WHEN 'warning' THEN 2 ELSE 1 END)";

/// Sự kiện timeline → sự kiện gửi ra kênh. `None`: sự kiện không báo ra ngoài (ghi chú, ack, snooze...).
pub fn event_of(kind: &str) -> Option<&'static str> {
    match kind {
        // Nhóm reopen cũng là nhóm đang mở lại: báo như mở mới.
        "created" | "reopened" => Some("opened"),
        "severity_raised" => Some("severity_raised"),
        "resolved" => Some("resolved"),
        _ => None,
    }
}

/// Xếp hàng gửi cho một sự kiện timeline của nhóm. Gọi dưới `groups::lock`, trong cùng transaction với sự kiện.
///
/// - `opened` / `severity_raised`: mọi kênh đang bật của Route, mức nhóm đạt `min_severity` của kênh, trừ kênh còn việc
///   `opened` / `severity_raised` chưa gửi của nhóm (việc đó sẽ mang mức hiện tại).
/// - `resolved`: chỉ kênh đã từng nhận `opened` hoặc `severity_raised` của nhóm (không báo "đã xử lý" cho kênh chưa
///   từng được báo "mở").
pub async fn enqueue(conn: &mut PgConnection, group_id: Uuid, kind: &str) -> sqlx::Result<()> {
    let Some(event) = event_of(kind) else {
        return Ok(());
    };
    let inserted = if event == "resolved" {
        sqlx::query(
            "INSERT INTO channel_deliveries (alert_group_id, destination_id, event) \
             SELECT g.id, c.id, 'resolved' FROM alert_groups g \
             JOIN route_destinations rd ON rd.route_id = g.route_id \
             JOIN destinations c ON c.id = rd.destination_id AND c.enabled AND c.kind <> 'telegram' \
             WHERE g.id = $1 AND EXISTS (SELECT 1 FROM channel_deliveries p \
               WHERE p.alert_group_id = g.id AND p.destination_id = c.id AND p.event <> 'resolved')",
        )
        .bind(group_id)
        .execute(&mut *conn)
        .await?
        .rows_affected()
    } else {
        // Ghép với hằng số SEVERITY_ALLOWED; giá trị sự kiện đi qua `bind`. Kênh còn một việc `opened` /
        // `severity_raised` chưa gửi (chưa bị nhận) thì không thêm việc mới: nội dung dựng lúc gửi nên việc đang chờ đã
        // mang mức mới. Tránh hai tin liền nhau khi nhóm vừa tạo đã tăng mức trong cùng snapshot.
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO channel_deliveries (alert_group_id, destination_id, event) \
             SELECT g.id, c.id, $2 FROM alert_groups g \
             JOIN route_destinations rd ON rd.route_id = g.route_id \
             JOIN destinations c ON c.id = rd.destination_id AND c.enabled AND c.kind <> 'telegram' \
             WHERE g.id = $1 AND {SEVERITY_ALLOWED} \
               AND NOT EXISTS (SELECT 1 FROM channel_deliveries p \
                 WHERE p.alert_group_id = g.id AND p.destination_id = c.id AND p.status = 'pending' \
                   AND p.event <> 'resolved' AND p.claimed_until IS NULL)"
        )))
        .bind(group_id)
        .bind(event)
        .execute(&mut *conn)
        .await?
        .rows_affected()
    };
    if inserted > 0 {
        notify(conn).await?;
    }
    Ok(())
}

/// Đánh thức worker gửi (NOTIFY). Gọi trong transaction để chỉ được nhận sau khi commit.
pub async fn notify(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANNEL)
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_outward_events_are_queued() {
        assert_eq!(event_of("created"), Some("opened"));
        assert_eq!(event_of("reopened"), Some("opened"));
        assert_eq!(event_of("severity_raised"), Some("severity_raised"));
        assert_eq!(event_of("resolved"), Some("resolved"));
        assert_eq!(event_of("acknowledged"), None);
        assert_eq!(event_of("note"), None);
        assert_eq!(event_of("alert_added"), None);
    }
}
