//! Gửi Alert Group sang Telegram (L1 giai đoạn 2 "Shadow"). Xem `design/plans/l1-shadow.md`.
//!
//! - Đường ghi (groups writer, đang giữ advisory lock) chỉ **đánh dấu** tin cần cập nhật: [`mark_dirty`],
//!   [`attach_open_groups`]. Không gọi mạng trong lock.
//! - [`dispatch`] chạy nền, nhận việc bằng lease (`claimed_until`) rồi gọi Telegram ngoài transaction.
pub mod actions;
pub mod dispatch;
pub mod poll;
pub mod render;
pub mod telegram;

use sqlx::PgConnection;
use uuid::Uuid;

pub const CHANNEL: &str = "messenger";

async fn notify(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANNEL)
        .execute(conn)
        .await?;
    Ok(())
}

/// Đánh dấu tin của nhóm cần đối chiếu lại. Nhóm đang mở chưa có tin mà Route có Destination (đang bật) thì tạo tin.
/// `entry_id`: sự kiện timeline vừa ghi — tin mới tạo bắt đầu con trỏ reply từ đó (không reply cho chính sự kiện tạo ra nó).
/// Gọi trong transaction đang giữ `groups::lock`.
pub async fn mark_dirty(conn: &mut PgConnection, group_id: Uuid, entry_id: Option<i64>) -> sqlx::Result<()> {
    let updated = sqlx::query(
        "UPDATE group_messages SET dirty = TRUE, version = version + 1, updated_at = now() \
         WHERE alert_group_id = $1 AND destination_id IS NOT NULL",
    )
    .bind(group_id)
    .execute(&mut *conn)
    .await?
    .rows_affected();

    if updated == 0 {
        let inserted = sqlx::query(
            "INSERT INTO group_messages (alert_group_id, destination_id, chat_id, message_thread_id, last_timeline_id_sent) \
             SELECT g.id, d.id, d.chat_id, d.message_thread_id, \
                    COALESCE($2, (SELECT MAX(t.id) FROM timeline_entries t WHERE t.alert_group_id = g.id), 0) \
             FROM alert_groups g \
             JOIN routes r ON r.id = g.route_id \
             JOIN destinations d ON d.id = r.destination_id AND d.enabled \
             WHERE g.id = $1 AND g.status <> 'resolved' \
             ON CONFLICT (alert_group_id, destination_id) DO NOTHING",
        )
        .bind(group_id)
        .bind(entry_id)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Ok(());
        }
    }
    notify(conn).await
}

/// Route vừa được gán Destination: tạo tin gốc cho các nhóm **đang mở** chưa có tin, không reply lịch sử
/// (con trỏ = sự kiện timeline mới nhất). Gọi trong transaction đang giữ `groups::lock`.
pub async fn attach_open_groups(conn: &mut PgConnection, route_id: Uuid) -> sqlx::Result<u64> {
    let inserted = sqlx::query(
        "INSERT INTO group_messages (alert_group_id, destination_id, chat_id, message_thread_id, last_timeline_id_sent) \
         SELECT g.id, d.id, d.chat_id, d.message_thread_id, \
                COALESCE((SELECT MAX(t.id) FROM timeline_entries t WHERE t.alert_group_id = g.id), 0) \
         FROM alert_groups g \
         JOIN routes r ON r.id = g.route_id \
         JOIN destinations d ON d.id = r.destination_id AND d.enabled \
         WHERE r.id = $1 AND g.status <> 'resolved' \
           AND NOT EXISTS (SELECT 1 FROM group_messages m WHERE m.alert_group_id = g.id AND m.destination_id IS NOT NULL) \
         ON CONFLICT (alert_group_id, destination_id) DO NOTHING",
    )
    .bind(route_id)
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
    notify(conn).await
}
