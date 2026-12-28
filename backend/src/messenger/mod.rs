//! Gửi Alert Group sang Telegram (L1 giai đoạn 2 "Shadow"). Xem `design/plans/l1-shadow.md`.
//!
//! - Đường ghi (groups writer, đang giữ advisory lock) chỉ **đánh dấu** tin cần cập nhật: [`mark_dirty`],
//!   [`attach_open_groups`]. Không gọi mạng trong lock.
//! - [`dispatch`] chạy nền, nhận việc bằng lease (`claimed_until`) rồi gọi Telegram ngoài transaction.
//! - [`storm`]: nhiều nhóm mới trong thời gian ngắn trên một Destination → một tin tóm tắt bão thay cho tin gốc riêng.
pub mod actions;
pub mod commands;
pub mod dispatch;
pub mod incident;
pub mod poll;
pub mod render;
pub mod storm;
pub mod telegram;

use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

pub const CHANNEL: &str = "messenger";

/// Mức nhóm `g` đạt mức tối thiểu của Destination `d` (`critical` > `warning` > `info`, như `severity_rank`).
const SEVERITY_ALLOWED: &str = "(CASE g.severity WHEN 'critical' THEN 3 WHEN 'warning' THEN 2 ELSE 1 END) >= \
     (CASE d.min_severity WHEN 'critical' THEN 3 WHEN 'warning' THEN 2 ELSE 1 END)";

pub(crate) async fn notify(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANNEL)
        .execute(conn)
        .await?;
    Ok(())
}

/// Đánh dấu tin của nhóm cần đối chiếu lại, và tạo tin gốc cho từng Destination của Route (đang bật, mức nhóm đạt
/// `min_severity`) mà nhóm đang mở chưa có tin ở đó — nhóm dưới ngưỡng tăng mức sau đó sẽ có tin ở lần gọi kế tiếp.
/// Mỗi Destination có tin riêng; bão tính riêng từng Destination.
/// `entry_id`: sự kiện timeline vừa ghi — tin mới tạo bắt đầu con trỏ reply từ đó (không reply cho chính sự kiện tạo ra nó).
/// Gọi trong transaction đang giữ `groups::lock`.
///
/// Nhóm trong bão (`storm_id`) không có tin gốc riêng ở Destination đó: dòng của nó không bao giờ dirty, thay vào đó tin
/// tóm tắt của bão được đánh dấu cần sửa (xem [`storm`]).
pub async fn mark_dirty(conn: &mut PgConnection, group_id: Uuid, entry_id: Option<i64>) -> sqlx::Result<()> {
    storm::detach_if_finished(conn, group_id).await?;
    let updated = sqlx::query(
        "UPDATE group_messages SET dirty = (storm_id IS NULL), version = version + 1, updated_at = now() \
         WHERE alert_group_id = $1 AND destination_id IS NOT NULL",
    )
    .bind(group_id)
    .execute(&mut *conn)
    .await?
    .rows_affected();

    let targets: Vec<(Uuid, i64, Option<i64>, i32, i32)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT d.id, d.chat_id, d.message_thread_id, d.storm_threshold, d.storm_window_minutes \
         FROM alert_groups g \
         JOIN route_destinations rd ON rd.route_id = g.route_id \
         JOIN destinations d ON d.id = rd.destination_id AND d.enabled AND d.kind = 'telegram' \
         WHERE g.id = $1 AND g.status <> 'resolved' AND {SEVERITY_ALLOWED} \
           AND NOT EXISTS (SELECT 1 FROM group_messages m WHERE m.alert_group_id = g.id AND m.destination_id = d.id) \
         ORDER BY rd.position"
    )))
    .bind(group_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut inserted = 0;
    for (destination_id, chat_id, message_thread_id, threshold, window_minutes) in targets {
        let storm_id = storm::place(
            conn,
            &storm::Target {
                destination_id,
                chat_id,
                message_thread_id,
                threshold,
                window_minutes,
            },
        )
        .await?;
        inserted += sqlx::query(
            "INSERT INTO group_messages (alert_group_id, destination_id, chat_id, message_thread_id, \
               last_timeline_id_sent, storm_id, dirty) \
             SELECT g.id, $3, $4, $5, \
                    COALESCE($2, (SELECT MAX(t.id) FROM timeline_entries t WHERE t.alert_group_id = g.id), 0), \
                    $6, $6 IS NULL \
             FROM alert_groups g WHERE g.id = $1 \
             ON CONFLICT (alert_group_id, destination_id) DO NOTHING",
        )
        .bind(group_id)
        .bind(entry_id)
        .bind(destination_id)
        .bind(chat_id)
        .bind(message_thread_id)
        .bind(storm_id)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    }
    if updated == 0 && inserted == 0 {
        return Ok(());
    }
    storm::touch(conn, group_id).await?;
    notify(conn).await
}

/// Route vừa thêm Destination: tạo tin gốc cho các nhóm **đang mở** của Route chưa có tin ở Destination đó, không reply
/// lịch sử (con trỏ = sự kiện timeline mới nhất), không vào bão. Gọi trong transaction đang giữ `groups::lock`.
pub async fn attach_open_groups(conn: &mut PgConnection, route_id: Uuid) -> sqlx::Result<u64> {
    attach(conn, "rd.route_id = $1", route_id).await
}

/// Destination vừa hạ `min_severity`: gửi bù tin gốc cho các nhóm đang mở của mọi Route gửi tới nó, nay đủ mức mà
/// chưa có tin ở đó — như [`attach_open_groups`]. Gọi trong transaction đang giữ `groups::lock`.
pub async fn attach_destination_groups(conn: &mut PgConnection, destination_id: Uuid) -> sqlx::Result<u64> {
    attach(conn, "d.id = $1", destination_id).await
}

/// `filter` là literal của hai hàm trên (tham số luôn qua `bind`), nên bọc `AssertSqlSafe` an toàn.
async fn attach(conn: &mut PgConnection, filter: &'static str, id: Uuid) -> sqlx::Result<u64> {
    let inserted = sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO group_messages (alert_group_id, destination_id, chat_id, message_thread_id, last_timeline_id_sent) \
         SELECT g.id, d.id, d.chat_id, d.message_thread_id, \
                COALESCE((SELECT MAX(t.id) FROM timeline_entries t WHERE t.alert_group_id = g.id), 0) \
         FROM alert_groups g \
         JOIN route_destinations rd ON rd.route_id = g.route_id \
         JOIN destinations d ON d.id = rd.destination_id AND d.enabled AND d.kind = 'telegram' \
         WHERE {filter} AND g.status <> 'resolved' AND {SEVERITY_ALLOWED} \
           AND NOT EXISTS (SELECT 1 FROM group_messages m WHERE m.alert_group_id = g.id AND m.destination_id = d.id) \
         ON CONFLICT (alert_group_id, destination_id) DO NOTHING"
    )))
    .bind(id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted > 0 {
        notify(conn).await?;
    }
    Ok(inserted)
}

/// Destination vừa sửa (chat / topic) hoặc gửi thử thành công: mở lại các tin bị chặn; tin **chưa gửi** được
/// chuyển sang chat / topic mới (tin đã gửi gắn cố định với nơi cũ).
pub async fn release_destination(conn: &mut PgConnection, destination_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE group_messages m SET \
           chat_id = CASE WHEN m.message_id IS NULL THEN d.chat_id ELSE m.chat_id END, \
           message_thread_id = CASE WHEN m.message_id IS NULL THEN d.message_thread_id ELSE m.message_thread_id END, \
           blocked = FALSE, attempts = 0, next_attempt_at = now(), updated_at = now() \
         FROM destinations d \
         WHERE d.id = $1 AND m.destination_id = d.id AND (m.blocked OR m.message_id IS NULL)",
    )
    .bind(destination_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE storms s SET \
           chat_id = CASE WHEN s.message_id IS NULL THEN d.chat_id ELSE s.chat_id END, \
           message_thread_id = CASE WHEN s.message_id IS NULL THEN d.message_thread_id ELSE s.message_thread_id END, \
           blocked = FALSE, attempts = 0, next_attempt_at = now() \
         FROM destinations d \
         WHERE d.id = $1 AND s.destination_id = d.id AND NOT s.finished AND (s.blocked OR s.message_id IS NULL)",
    )
    .bind(destination_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE incident_messages m SET \
           chat_id = CASE WHEN m.message_id IS NULL THEN d.chat_id ELSE m.chat_id END, \
           message_thread_id = CASE WHEN m.message_id IS NULL THEN d.message_thread_id ELSE m.message_thread_id END, \
           blocked = FALSE, attempts = 0, next_attempt_at = now(), updated_at = now() \
         FROM destinations d \
         WHERE d.id = $1 AND m.destination_id = d.id AND (m.blocked OR m.message_id IS NULL)",
    )
    .bind(destination_id)
    .execute(&mut *conn)
    .await?;
    notify(conn).await
}
