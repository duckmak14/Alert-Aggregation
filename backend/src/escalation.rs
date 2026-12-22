//! Escalation (L2 giai đoạn 2): nhóm Firing thuộc Route có Escalation policy được báo lần lượt theo các bước.
//!
//! Tiến độ nằm trên `alert_groups` (`escalation_step`, `escalation_round`, `next_escalation_at`), do [`run`] ghi trong
//! `sweep` — tức là dưới `groups::lock`. Xem `design/plans/l2-escalation.md`.
use serde_json::{json, Value};
use sqlx::{FromRow, PgConnection};
use std::collections::hash_map::{Entry, HashMap};
use uuid::Uuid;

pub const MAX_STEPS: usize = 10;
pub const MAX_REPEAT: i32 = 5;
pub const MAX_WAIT_MINUTES: i32 = 1440;

/// Vị trí kế tiếp sau khi chạy bước `step` (đếm từ 0) của lượt `round`.
/// Hết bước mà còn lượt thì quay về bước 0; hết lượt thì trả `step = steps` (quá cuối = đã báo hết).
pub fn next_position(step: i32, round: i32, steps: i32, repeat: i32) -> (i32, i32) {
    if step + 1 < steps {
        (step + 1, round)
    } else if round < repeat {
        (0, round + 1)
    } else {
        (steps, round)
    }
}

#[derive(FromRow, Clone)]
pub struct StepRow {
    pub schedule_name: Option<String>,
    /// Người nhận: người cụ thể của bước, hoặc người đang trực của lịch (NULL = không ai trực).
    pub user_id: Option<Uuid>,
    pub user_name: Option<String>,
    pub telegram_user_id: Option<i64>,
    pub disabled: Option<bool>,
    pub wait_minutes: i32,
}

/// Các bước của policy kèm người nhận tại thời điểm gọi.
async fn steps_of(conn: &mut PgConnection, policy_id: Uuid) -> sqlx::Result<Vec<StepRow>> {
    sqlx::query_as(
        "SELECT s.name AS schedule_name, u.id AS user_id, u.display_name AS user_name, \
           u.telegram_user_id, (u.disabled_at IS NOT NULL) AS disabled, st.wait_minutes \
         FROM escalation_steps st \
         LEFT JOIN oncall_schedules s ON s.id = st.schedule_id \
         LEFT JOIN users u ON u.id = COALESCE(st.user_id, s.current_user_id) \
         WHERE st.policy_id = $1 ORDER BY st.position",
    )
    .bind(policy_id)
    .fetch_all(conn)
    .await
}

#[derive(FromRow)]
struct Due {
    id: Uuid,
    step: i32,
    round: i32,
    policy_id: Uuid,
    policy_name: String,
    repeat_count: i32,
}

/// Nội dung timeline `escalation` của một bước (cũng là dữ liệu dựng reply trong group).
pub fn step_detail(policy: &str, step: i32, steps: i32, round: i32, repeat: i32, row: &StepRow) -> Value {
    let reason = match (row.user_id, row.disabled) {
        (None, _) => Some("no_oncall"),
        (Some(_), Some(true)) => Some("disabled"),
        _ => None,
    };
    json!({
        "policy": policy,
        "step": step + 1,
        "steps": steps,
        "round": round + 1,
        "rounds": repeat + 1,
        "scheduleName": row.schedule_name,
        "userId": row.user_id,
        "userName": row.user_name,
        "telegramUserId": if reason.is_none() { row.telegram_user_id } else { None },
        "reason": reason,
    })
}

async fn timeline(conn: &mut PgConnection, group_id: Uuid, kind: &str, detail: Value) -> sqlx::Result<i64> {
    crate::groups::timeline(conn, group_id, kind, true, None, detail).await
}

/// Một vòng escalation trong `sweep` (đang giữ `groups::lock`).
pub async fn run(conn: &mut PgConnection) -> sqlx::Result<()> {
    // Nhóm rời Firing, Route bỏ policy, hoặc nhóm thuộc Incident chưa Resolved (L3): xoá tiến độ. Quay lại Firing, gỡ
    // khỏi Incident hoặc Incident Resolved sau đó thì chạy lại từ bước 1.
    sqlx::query(
        "UPDATE alert_groups g SET escalation_step = NULL, escalation_round = NULL, next_escalation_at = NULL \
         WHERE g.escalation_step IS NOT NULL \
           AND (g.status <> 'firing' \
             OR EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved') \
             OR NOT EXISTS ( \
             SELECT 1 FROM routes r WHERE r.id = g.route_id AND r.escalation_policy_id IS NOT NULL))",
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE alert_groups g SET escalation_step = 0, escalation_round = 0, next_escalation_at = now() \
         FROM routes r WHERE r.id = g.route_id AND r.escalation_policy_id IS NOT NULL \
           AND g.status = 'firing' AND g.escalation_step IS NULL \
           AND NOT EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved')",
    )
    .execute(&mut *conn)
    .await?;

    let due: Vec<Due> = sqlx::query_as(
        "SELECT g.id, g.escalation_step AS step, g.escalation_round AS round, p.id AS policy_id, \
           p.name AS policy_name, p.repeat_count \
         FROM alert_groups g JOIN routes r ON r.id = g.route_id \
         JOIN escalation_policies p ON p.id = r.escalation_policy_id \
         WHERE g.status = 'firing' AND g.next_escalation_at <= now() \
         ORDER BY g.next_escalation_at FOR UPDATE OF g",
    )
    .fetch_all(&mut *conn)
    .await?;

    let mut cache: HashMap<Uuid, Vec<StepRow>> = HashMap::new();
    for g in due {
        let steps = match cache.entry(g.policy_id) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(steps_of(conn, g.policy_id).await?),
        };
        let count = steps.len() as i32;

        let Some(row) = usize::try_from(g.step).ok().and_then(|i| steps.get(i)).cloned() else {
            // Quá bước cuối (hết lượt, hoặc policy bị bớt bước): dừng.
            sqlx::query("UPDATE alert_groups SET next_escalation_at = NULL WHERE id = $1")
                .bind(g.id)
                .execute(&mut *conn)
                .await?;
            let detail = json!({ "policy": g.policy_name, "steps": count, "rounds": g.repeat_count + 1 });
            timeline(conn, g.id, "escalation_exhausted", detail).await?;
            continue;
        };

        let detail = step_detail(&g.policy_name, g.step, count, g.round, g.repeat_count, &row);
        let notify = detail.get("telegramUserId").and_then(Value::as_i64);
        let entry_id = timeline(conn, g.id, "escalation", detail).await?;
        if let (Some(telegram_user_id), Some(user_id)) = (notify, row.user_id) {
            sqlx::query(
                "INSERT INTO direct_messages (alert_group_id, user_id, telegram_user_id, timeline_entry_id) \
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(g.id)
            .bind(user_id)
            .bind(telegram_user_id)
            .bind(entry_id)
            .execute(&mut *conn)
            .await?;
        }
        let (step, round) = next_position(g.step, g.round, count, g.repeat_count);
        sqlx::query(
            "UPDATE alert_groups SET escalation_step = $2, escalation_round = $3, \
               next_escalation_at = now() + make_interval(mins => $4) WHERE id = $1",
        )
        .bind(g.id)
        .bind(step)
        .bind(round)
        .bind(row.wait_minutes)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_steps_then_rounds_then_stops() {
        // 3 bước, lặp thêm 1 lượt.
        assert_eq!(next_position(0, 0, 3, 1), (1, 0));
        assert_eq!(next_position(1, 0, 3, 1), (2, 0));
        assert_eq!(next_position(2, 0, 3, 1), (0, 1));
        assert_eq!(next_position(2, 1, 3, 1), (3, 1));
    }

    #[test]
    fn single_step_without_repeat_stops_after_one() {
        assert_eq!(next_position(0, 0, 1, 0), (1, 0));
    }

    fn row(user: Option<Uuid>, disabled: Option<bool>, tg: Option<i64>) -> StepRow {
        StepRow {
            schedule_name: Some("Ops".to_owned()),
            user_id: user,
            user_name: user.map(|_| "An".to_owned()),
            telegram_user_id: tg,
            disabled,
            wait_minutes: 5,
        }
    }

    #[test]
    fn detail_marks_reason_and_hides_telegram_when_not_notifiable() {
        let id = Uuid::new_v4();
        let d = step_detail("P", 1, 3, 0, 1, &row(Some(id), Some(false), Some(42)));
        assert_eq!(d["step"], 2);
        assert_eq!(d["rounds"], 2);
        assert_eq!(d["telegramUserId"], 42);
        assert!(d["reason"].is_null());

        let d = step_detail("P", 0, 1, 0, 0, &row(None, None, None));
        assert_eq!(d["reason"], "no_oncall");

        let d = step_detail("P", 0, 1, 0, 0, &row(Some(id), Some(true), Some(42)));
        assert_eq!(d["reason"], "disabled");
        assert!(d["telegramUserId"].is_null());
    }
}
