//! Incident (L3 giai đoạn 1): sự cố do người khai báo, đứng trên Alert Group. Xem `design/plans/l3-incident.md`.
//!
//! Mọi thay đổi Incident chạy trong transaction giữ `groups::lock` (gắn / gỡ nhóm ghi vào `alert_groups`; một writer
//! duy nhất cho đơn giản). Hàm ở đây chỉ ghi DB và đánh dấu tin Telegram cần gửi; dispatcher gửi ngoài transaction.
//! Incident không điều khiển vòng đời nhóm, chỉ chặn Escalation / Reminder của nhóm gắn với Incident chưa Resolved
//! (xem `crate::escalation::run`, `groups::reminders`).
use crate::error::{AppError, AppResult};
use crate::groups;
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

pub const SEVERITIES: [&str; 4] = ["sev1", "sev2", "sev3", "sev4"];
pub const STATUSES: [&str; 4] = ["investigating", "identified", "monitoring", "resolved"];
pub const MAX_TITLE: usize = 200;
pub const MAX_TEXT: usize = 2000;
/// Số nhóm tối đa gắn trong một lần gọi.
pub const MAX_ATTACH: usize = 100;

/// Mức SEV gợi ý khi khai báo từ một nhóm: `critical` → SEV2, còn lại → SEV3.
pub fn suggested_severity(group_severity: &str) -> &'static str {
    if group_severity == "critical" {
        "sev2"
    } else {
        "sev3"
    }
}

/// Chuyển trạng thái: tự do giữa các trạng thái mở và sang Resolved; Resolved chỉ mở lại về `investigating`.
pub fn check_transition(from: &str, to: &str) -> Result<(), &'static str> {
    if !STATUSES.contains(&to) {
        return Err("Trạng thái Incident không hợp lệ.");
    }
    if from == to {
        return Err("Incident đã ở trạng thái này.");
    }
    if from == "resolved" && to != "investigating" {
        return Err("Incident đã xử lý chỉ mở lại được về Đang điều tra.");
    }
    Ok(())
}

pub fn bad(message: impl Into<String>) -> AppError {
    AppError::BadRequest(message.into())
}

/// Chuỗi người viết: bỏ khoảng trắng hai đầu, 1..=`max` ký tự.
pub fn text(value: &str, max: usize, what: &str) -> AppResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max {
        return Err(bad(format!("{what} phải có nội dung và không quá {max} ký tự.")));
    }
    Ok(value.to_owned())
}

pub fn severity(value: &str) -> AppResult<String> {
    let value = value.trim().to_lowercase();
    if SEVERITIES.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(bad("Mức SEV phải là sev1, sev2, sev3 hoặc sev4."))
    }
}

/// Ghi sự kiện timeline Incident và đánh dấu tin Telegram cần đối chiếu. Trả id sự kiện. Gọi dưới `groups::lock`.
pub async fn event(
    conn: &mut PgConnection,
    incident_id: Uuid,
    kind: &str,
    loud: bool,
    actor: Option<Uuid>,
    detail: Value,
) -> sqlx::Result<i64> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO incident_events (incident_id, kind, loud, actor_id, detail) VALUES ($1, $2, $3, $4, $5) \
         RETURNING id",
    )
    .bind(incident_id)
    .bind(kind)
    .bind(loud)
    .bind(actor)
    .bind(DbJson(detail))
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query("UPDATE incidents SET updated_at = now() WHERE id = $1")
        .bind(incident_id)
        .execute(&mut *conn)
        .await?;
    mark_dirty(conn, incident_id, Some(id)).await?;
    Ok(id)
}

/// Tin gốc của Incident trên Destination hiện tại cần sửa; chưa có thì tạo (con trỏ reply bắt đầu từ `entry_id`, không
/// reply cho chính sự kiện tạo ra tin). Đổi Destination: tin ở nơi cũ giữ nguyên, nơi mới có tin gốc mới.
pub async fn mark_dirty(conn: &mut PgConnection, incident_id: Uuid, entry_id: Option<i64>) -> sqlx::Result<()> {
    let updated = sqlx::query(
        "UPDATE incident_messages m SET dirty = TRUE, version = m.version + 1, updated_at = now() \
         FROM incidents i WHERE i.id = m.incident_id AND m.incident_id = $1 AND m.destination_id = i.destination_id",
    )
    .bind(incident_id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if updated == 0 {
        let inserted = sqlx::query(
            "INSERT INTO incident_messages (incident_id, destination_id, chat_id, message_thread_id, last_event_id_sent) \
             SELECT i.id, d.id, d.chat_id, d.message_thread_id, \
                    COALESCE($2, (SELECT MAX(e.id) FROM incident_events e WHERE e.incident_id = i.id), 0) \
             FROM incidents i JOIN destinations d ON d.id = i.destination_id AND d.enabled AND d.kind = 'telegram' \
             WHERE i.id = $1 \
             ON CONFLICT (incident_id, destination_id) DO NOTHING",
        )
        .bind(incident_id)
        .bind(entry_id)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Ok(());
        }
    }
    crate::messenger::notify(conn).await
}

#[derive(FromRow)]
struct GroupTarget {
    number: i64,
    title: String,
    incident_id: Option<Uuid>,
    incident_number: Option<i64>,
}

/// Incident đích của lệnh gắn / gỡ (số và tiêu đề để ghi timeline).
#[derive(FromRow, Clone)]
pub struct IncidentRef {
    pub id: Uuid,
    pub number: i64,
    pub title: String,
}

/// Gắn nhóm vào Incident; nhóm đang thuộc Incident khác thì chuyển. Trả `false` nếu nhóm đã thuộc Incident này.
/// Tiến độ Escalation / Reminder của nhóm được xoá ngay (sweep cũng bỏ qua nhóm thuộc Incident chưa Resolved).
pub async fn attach_group(
    conn: &mut PgConnection,
    incident: &IncidentRef,
    group_id: Uuid,
    actor: Uuid,
) -> AppResult<bool> {
    let g: GroupTarget = sqlx::query_as(
        "SELECT g.number, g.title, g.incident_id, i.number AS incident_number \
         FROM alert_groups g LEFT JOIN incidents i ON i.id = g.incident_id WHERE g.id = $1 FOR UPDATE OF g",
    )
    .bind(group_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;
    if g.incident_id == Some(incident.id) {
        return Ok(false);
    }
    if let (Some(old_id), Some(old_number)) = (g.incident_id, g.incident_number) {
        let detail = json!({ "groupId": group_id, "number": g.number, "title": g.title, "movedTo": incident.number });
        event(conn, old_id, "group_detached", false, Some(actor), detail).await?;
        let detail = json!({ "incidentId": old_id, "incidentNumber": old_number, "movedTo": incident.number });
        groups::timeline(conn, group_id, "incident_detached", false, Some(actor), detail).await?;
    }
    sqlx::query(
        "UPDATE alert_groups SET incident_id = $2, escalation_step = NULL, escalation_round = NULL, \
           next_escalation_at = NULL, next_reminder_at = NULL, reminders_sent = 0, updated_at = now() WHERE id = $1",
    )
    .bind(group_id)
    .bind(incident.id)
    .execute(&mut *conn)
    .await?;
    // Sự cố bắt đầu từ nhóm gắn sớm nhất (MTTA / MTTR, L3 giai đoạn 3).
    sqlx::query(
        "UPDATE incidents SET started_at = LEAST(COALESCE(started_at, declared_at), \
           (SELECT created_at FROM alert_groups WHERE id = $2)) WHERE id = $1",
    )
    .bind(incident.id)
    .bind(group_id)
    .execute(&mut *conn)
    .await?;
    let detail = json!({ "groupId": group_id, "number": g.number, "title": g.title });
    event(conn, incident.id, "group_attached", true, Some(actor), detail).await?;
    let detail =
        json!({ "incidentId": incident.id, "incidentNumber": incident.number, "incidentTitle": incident.title });
    groups::timeline(conn, group_id, "incident_attached", false, Some(actor), detail).await?;
    Ok(true)
}

/// Gỡ nhóm khỏi Incident. Nhóm còn Firing thì lượt `sweep` kế tiếp chạy lại Escalation từ bước 1.
/// `record_incident`: ghi timeline Incident (không ghi khi Incident sắp bị xoá).
pub async fn detach_group(
    conn: &mut PgConnection,
    incident: &IncidentRef,
    group_id: Uuid,
    actor: Uuid,
    record_incident: bool,
) -> AppResult<()> {
    let g: GroupTarget = sqlx::query_as(
        "SELECT g.number, g.title, g.incident_id, NULL::bigint AS incident_number \
         FROM alert_groups g WHERE g.id = $1 FOR UPDATE OF g",
    )
    .bind(group_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;
    if g.incident_id != Some(incident.id) {
        return Err(bad(format!("Nhóm #{} không thuộc INC-{}.", g.number, incident.number)));
    }
    sqlx::query("UPDATE alert_groups SET incident_id = NULL, updated_at = now() WHERE id = $1")
        .bind(group_id)
        .execute(&mut *conn)
        .await?;
    if record_incident {
        let detail = json!({ "groupId": group_id, "number": g.number, "title": g.title });
        event(conn, incident.id, "group_detached", false, Some(actor), detail).await?;
    }
    let detail = json!({ "incidentId": incident.id, "incidentNumber": incident.number });
    groups::timeline(conn, group_id, "incident_detached", false, Some(actor), detail).await?;
    Ok(())
}

// ----------------------------------------------------------------------
// Người hỗ trợ (L3 giai đoạn 2).

/// Cách thêm người hỗ trợ.
pub enum ResponderVia {
    User,
    /// Người đang trực của lịch lúc thêm.
    Schedule {
        id: Uuid,
        name: String,
    },
}

#[derive(FromRow)]
struct UserRow {
    display_name: String,
    telegram_user_id: Option<i64>,
}

async fn user_row(conn: &mut PgConnection, user_id: Uuid) -> AppResult<UserRow> {
    sqlx::query_as("SELECT display_name, telegram_user_id FROM users WHERE id = $1 AND disabled_at IS NULL")
        .bind(user_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| bad("Người dùng không tồn tại hoặc đã bị khoá."))
}

async fn ensure_open(conn: &mut PgConnection, incident: &IncidentRef) -> AppResult<()> {
    let status: String = sqlx::query_scalar("SELECT status FROM incidents WHERE id = $1")
        .bind(incident.id)
        .fetch_one(&mut *conn)
        .await?;
    if status == "resolved" {
        return Err(AppError::Conflict(format!("INC-{} đã xử lý.", incident.number)));
    }
    Ok(())
}

/// Thêm người hỗ trợ: sự kiện loud (reply có mention) + tin riêng có nút Tham gia (khi đã liên kết Telegram và không
/// phải tự thêm chính mình). Gọi dưới `groups::lock`.
pub async fn add_responder(
    conn: &mut PgConnection,
    incident: &IncidentRef,
    user_id: Uuid,
    actor: Uuid,
    via: ResponderVia,
    source: Option<&str>,
) -> AppResult<()> {
    ensure_open(conn, incident).await?;
    let user = user_row(conn, user_id).await?;
    let (via_name, schedule_id, schedule_name) = match &via {
        ResponderVia::User => ("user", None, None),
        ResponderVia::Schedule { id, name } => ("schedule", Some(*id), Some(name.clone())),
    };
    let inserted = sqlx::query(
        "INSERT INTO incident_responders (incident_id, user_id, added_by, via, schedule_id, schedule_name) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
    )
    .bind(incident.id)
    .bind(user_id)
    .bind(actor)
    .bind(via_name)
    .bind(schedule_id)
    .bind(&schedule_name)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(AppError::Conflict(format!(
            "{} đã là người hỗ trợ của INC-{}.",
            user.display_name, incident.number
        )));
    }
    let mut detail = json!({
        "userId": user_id,
        "userName": user.display_name,
        "telegramUserId": user.telegram_user_id,
        "scheduleName": schedule_name,
    });
    if let Some(source) = source {
        detail["via"] = json!(source);
    }
    let entry = event(conn, incident.id, "responder_added", true, Some(actor), detail).await?;
    if let (Some(telegram), true) = (user.telegram_user_id, user_id != actor) {
        sqlx::query(
            "INSERT INTO direct_messages (incident_id, user_id, telegram_user_id, timeline_entry_id) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(incident.id)
        .bind(user_id)
        .bind(telegram)
        .bind(entry)
        .execute(&mut *conn)
        .await?;
        crate::messenger::notify(conn).await?;
    }
    Ok(())
}

/// Gỡ người hỗ trợ (quiet). Gọi dưới `groups::lock`.
pub async fn remove_responder(
    conn: &mut PgConnection,
    incident: &IncidentRef,
    user_id: Uuid,
    actor: Uuid,
) -> AppResult<String> {
    let name: String = sqlx::query_scalar(
        "DELETE FROM incident_responders r USING users u \
         WHERE r.incident_id = $1 AND r.user_id = $2 AND u.id = r.user_id RETURNING u.display_name",
    )
    .bind(incident.id)
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound("Người này không phải người hỗ trợ của Incident.".to_owned()))?;
    // Tin riêng chưa gửi thì thôi gửi.
    sqlx::query(
        "UPDATE direct_messages SET status = 'skipped' WHERE incident_id = $1 AND user_id = $2 AND status = 'pending'",
    )
    .bind(incident.id)
    .bind(user_id)
    .execute(&mut *conn)
    .await?;
    let detail = json!({ "userId": user_id, "userName": name });
    event(conn, incident.id, "responder_removed", false, Some(actor), detail).await?;
    Ok(name)
}

/// Người dùng tự tham gia Incident (chưa là người hỗ trợ thì thêm luôn). Trả `false` nếu đã tham gia từ trước.
/// Gọi dưới `groups::lock`.
pub async fn join(
    conn: &mut PgConnection,
    incident: &IncidentRef,
    user_id: Uuid,
    source: Option<&str>,
) -> AppResult<bool> {
    ensure_open(conn, incident).await?;
    let user = user_row(conn, user_id).await?;
    let joined: Option<Option<chrono::DateTime<chrono::Utc>>> =
        sqlx::query_scalar("SELECT joined_at FROM incident_responders WHERE incident_id = $1 AND user_id = $2")
            .bind(incident.id)
            .bind(user_id)
            .fetch_optional(&mut *conn)
            .await?;
    match joined {
        Some(Some(_)) => return Ok(false),
        Some(None) => {
            sqlx::query("UPDATE incident_responders SET joined_at = now() WHERE incident_id = $1 AND user_id = $2")
                .bind(incident.id)
                .bind(user_id)
                .execute(&mut *conn)
                .await?;
        }
        None => {
            sqlx::query(
                "INSERT INTO incident_responders (incident_id, user_id, added_by, via, joined_at) \
                 VALUES ($1, $2, $2, 'self', now())",
            )
            .bind(incident.id)
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
        }
    }
    let mut detail = json!({ "userId": user_id, "userName": user.display_name });
    if let Some(source) = source {
        detail["via"] = json!(source);
    }
    event(conn, incident.id, "responder_joined", false, Some(user_id), detail).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_suggestion_follows_group_level() {
        assert_eq!(suggested_severity("critical"), "sev2");
        assert_eq!(suggested_severity("warning"), "sev3");
        assert_eq!(suggested_severity("info"), "sev3");
    }

    #[test]
    fn open_statuses_move_freely_and_resolved_reopens_to_investigating() {
        assert!(check_transition("investigating", "monitoring").is_ok());
        assert!(check_transition("monitoring", "identified").is_ok());
        assert!(check_transition("identified", "resolved").is_ok());
        assert!(check_transition("resolved", "investigating").is_ok());
        assert!(check_transition("resolved", "monitoring").is_err());
        assert!(check_transition("monitoring", "monitoring").is_err());
        assert!(check_transition("monitoring", "closed").is_err());
    }

    #[test]
    fn validates_text_and_severity() {
        assert_eq!(text("  Sập DB  ", 200, "Tiêu đề").unwrap(), "Sập DB");
        assert!(text("   ", 200, "Tiêu đề").is_err());
        assert!(text(&"a".repeat(201), 200, "Tiêu đề").is_err());
        assert_eq!(severity("SEV1").unwrap(), "sev1");
        assert!(severity("critical").is_err());
    }
}
