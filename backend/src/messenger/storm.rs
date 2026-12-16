//! Storm summary: khi một Destination nhận quá nhiều nhóm mới trong thời gian ngắn, nhóm mới tiếp theo không có tin gốc
//! riêng mà nằm trong **một tin tóm tắt bão**. Xem `design/plans/storm-summary.md`.
//!
//! Mọi quyết định (vào bão, hết bão, tách nhóm khỏi bão đã khép) chạy trong groups writer, dưới `groups::lock`, nên nhiều
//! replica không mở trùng bão. Dispatcher chỉ gửi / sửa tin tóm tắt (bảng `storms`).
use sqlx::PgConnection;
use uuid::Uuid;

/// Không có nhóm mới nào vào bão chừng này phút thì hết bão.
pub const QUIET_MINUTES: i32 = 10;
/// Sửa tin tóm tắt tối đa một lần mỗi chừng này giây (trừ lần sửa cuối).
pub const EDIT_INTERVAL_SECONDS: i32 = 30;

/// Nhóm mới có vào bão không: đang có bão thì luôn vào; không thì vào khi Destination đã có ít nhất `threshold` nhóm mới
/// trong cửa sổ (`recent`, chưa tính nhóm này). `threshold = 0` là tắt.
pub fn joins_storm(active: bool, recent: i64, threshold: i32) -> bool {
    active || (threshold > 0 && recent >= i64::from(threshold))
}

/// Nơi gửi của nhóm mới, đọc từ Route → Destination.
pub(super) struct Target {
    pub destination_id: Uuid,
    pub chat_id: i64,
    pub message_thread_id: Option<i64>,
    pub threshold: i32,
    pub window_minutes: i32,
}

/// Bão cho nhóm mới sắp có tin trên `t`: `Some(id)` = nhóm vào bão (mở bão mới nếu cần), `None` = gửi tin gốc riêng.
/// Gọi dưới `groups::lock`, trước khi tạo dòng `group_messages` của nhóm.
pub(super) async fn place(conn: &mut PgConnection, t: &Target) -> sqlx::Result<Option<i64>> {
    let active: Option<i64> =
        sqlx::query_scalar("SELECT id FROM storms WHERE destination_id = $1 AND ended_at IS NULL")
            .bind(t.destination_id)
            .fetch_optional(&mut *conn)
            .await?;
    // Nhóm mới gần đây có tin trên Destination này (kể cả nhóm đang trong bão). Lọc theo `group_messages.created_at`
    // (có index), rồi chỉ giữ nhóm cũng mới tạo trong cửa sổ: Reopen và gửi bù khi gán Destination không tính.
    let recent: i64 = if active.is_some() || t.threshold == 0 {
        0
    } else {
        sqlx::query_scalar(
            "SELECT count(*) FROM group_messages m JOIN alert_groups g ON g.id = m.alert_group_id \
             WHERE m.destination_id = $1 AND m.created_at > now() - make_interval(mins => $2) \
               AND g.created_at > now() - make_interval(mins => $2)",
        )
        .bind(t.destination_id)
        .bind(t.window_minutes)
        .fetch_one(&mut *conn)
        .await?
    };
    if !joins_storm(active.is_some(), recent, t.threshold) {
        return Ok(None);
    }
    let id = match active {
        Some(id) => {
            sqlx::query("UPDATE storms SET last_joined_at = now() WHERE id = $1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            id
        }
        None => {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO storms (destination_id, chat_id, message_thread_id) VALUES ($1, $2, $3) RETURNING id",
            )
            .bind(t.destination_id)
            .bind(t.chat_id)
            .bind(t.message_thread_id)
            .fetch_one(&mut *conn)
            .await?;
            tracing::info!(
                storm = id,
                destination = %t.destination_id,
                recent,
                threshold = t.threshold,
                "bắt đầu bão cảnh báo"
            );
            id
        }
    };
    Ok(Some(id))
}

/// Nhóm đang mở mà bão của nó đã khép (`finished`): tách khỏi bão để nhóm có tin gốc riêng như bình thường.
/// Xảy ra khi nhóm từng trong bão được Reopen sau khi mọi nhóm của bão đã resolve.
pub(super) async fn detach_if_finished(conn: &mut PgConnection, group_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE group_messages m SET storm_id = NULL, next_attempt_at = now() \
         FROM storms s, alert_groups g \
         WHERE m.alert_group_id = $1 AND m.storm_id = s.id AND s.finished \
           AND g.id = m.alert_group_id AND g.status <> 'resolved'",
    )
    .bind(group_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Nhóm trong bão vừa đổi: tin tóm tắt cần sửa. Giãn nhịp do dispatcher lo (`next_attempt_at`); riêng lần sửa cuối
/// (bão đã hết và không còn nhóm mở) được gửi ngay.
pub(super) async fn touch(conn: &mut PgConnection, group_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE storms s SET dirty = TRUE, version = s.version + 1, \
           next_attempt_at = CASE WHEN s.ended_at IS NOT NULL AND NOT EXISTS ( \
                 SELECT 1 FROM group_messages m2 JOIN alert_groups g2 ON g2.id = m2.alert_group_id \
                 WHERE m2.storm_id = s.id AND g2.status <> 'resolved') \
               THEN LEAST(s.next_attempt_at, now()) ELSE s.next_attempt_at END \
         FROM group_messages m \
         WHERE m.alert_group_id = $1 AND m.storm_id = s.id AND NOT s.finished",
    )
    .bind(group_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Kết thúc ngay bão đang mở của Destination (Admin đổi chat / topic). Gọi dưới `groups::lock`.
pub async fn end_for_destination(conn: &mut PgConnection, destination_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE storms SET ended_at = now(), dirty = TRUE, version = version + 1, next_attempt_at = now() \
         WHERE destination_id = $1 AND ended_at IS NULL",
    )
    .bind(destination_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Hết bão: không có nhóm mới nào vào bão quá `QUIET_MINUTES`. Tin tóm tắt sửa ngay (tiêu đề "bão đã qua").
/// Trả số bão vừa kết thúc. Gọi từ `sweep`, dưới `groups::lock`.
pub async fn end_quiet(conn: &mut PgConnection) -> sqlx::Result<u64> {
    let ended: Vec<i64> = sqlx::query_scalar(
        "UPDATE storms SET ended_at = now(), dirty = TRUE, version = version + 1, next_attempt_at = now() \
         WHERE ended_at IS NULL AND last_joined_at <= now() - make_interval(mins => $1) RETURNING id",
    )
    .bind(QUIET_MINUTES)
    .fetch_all(&mut *conn)
    .await?;
    for id in &ended {
        tracing::info!(storm = id, "hết bão cảnh báo");
    }
    if !ended.is_empty() {
        super::notify(conn).await?;
    }
    Ok(ended.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::joins_storm;

    #[test]
    fn threshold_decides_new_storm() {
        // Ngưỡng 10: đã có 9 nhóm mới → nhóm thứ 10 vẫn đi riêng; đã có 10 → nhóm thứ 11 vào bão.
        assert!(!joins_storm(false, 9, 10));
        assert!(joins_storm(false, 10, 10));
        assert!(joins_storm(false, 25, 10));
        assert!(!joins_storm(false, 0, 1));
        assert!(joins_storm(false, 1, 1));
    }

    #[test]
    fn active_storm_always_joins_and_zero_disables() {
        assert!(joins_storm(true, 0, 10));
        assert!(joins_storm(true, 0, 0));
        assert!(!joins_storm(false, 1_000, 0));
    }
}
