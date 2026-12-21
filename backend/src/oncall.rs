//! Lịch trực (L2 giai đoạn 1): tính người trực từ vòng xoay + ca thay tạm, cache người đang trực vào
//! `oncall_schedules.current_user_id` và đánh dấu sửa tin gốc khi người trực đổi. Xem design/L2.md.
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveTime, TimeZone, Utc};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

/// Giờ Việt Nam (không có giờ mùa hè), dùng cho giờ bàn giao và ngày bắt đầu.
pub fn vn_offset() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset hợp lệ")
}

pub struct Rotation {
    pub start: DateTime<Utc>,
    pub shift: Duration,
    pub members: Vec<Uuid>,
}

impl Rotation {
    pub fn new(start_date: NaiveDate, handoff: NaiveTime, shift_days: i32, members: Vec<Uuid>) -> Self {
        let start = vn_offset()
            .from_local_datetime(&start_date.and_time(handoff))
            .single()
            .expect("offset cố định luôn có một giờ duy nhất")
            .with_timezone(&Utc);
        Self {
            start,
            shift: Duration::days(i64::from(shift_days.max(1))),
            members,
        }
    }

    /// Người trực vòng xoay tại `at`: `(user, đầu ca, cuối ca)`. Chưa tới ngày bắt đầu hoặc không có ai: `None`.
    fn shift_at(&self, at: DateTime<Utc>) -> Option<(Uuid, DateTime<Utc>, DateTime<Utc>)> {
        if self.members.is_empty() || at < self.start {
            return None;
        }
        let k = (at - self.start).num_seconds() / self.shift.num_seconds();
        let begin = self.start + self.shift * k as i32;
        let user = self.members[(k as usize) % self.members.len()];
        Some((user, begin, begin + self.shift))
    }

    /// Mốc bàn giao đầu tiên sau `at` (kể cả mốc bắt đầu vòng xoay).
    fn next_boundary(&self, at: DateTime<Utc>) -> DateTime<Utc> {
        if at < self.start {
            return self.start;
        }
        let k = (at - self.start).num_seconds() / self.shift.num_seconds() + 1;
        self.start + self.shift * k as i32
    }
}

#[derive(Clone, FromRow)]
pub struct Override {
    pub id: Uuid,
    pub user_id: Uuid,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

/// Một đoạn thời gian liền mạch có cùng người trực.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub user_id: Uuid,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// `Some`: người trực thay theo ca thay tạm này.
    pub override_id: Option<Uuid>,
}

/// `overrides` theo thứ tự tạo (cũ trước): ca tạo sau thắng khi chồng nhau.
fn who_at(rotation: &Rotation, overrides: &[Override], at: DateTime<Utc>) -> Option<(Uuid, Option<Uuid>)> {
    if let Some(o) = overrides.iter().rev().find(|o| o.starts_at <= at && at < o.ends_at) {
        return Some((o.user_id, Some(o.id)));
    }
    rotation.shift_at(at).map(|(user, _, _)| (user, None))
}

/// Các đoạn trực trong `[from, to)`, đã gộp đoạn liền nhau cùng người. Khoảng không ai trực bị bỏ qua.
pub fn segments(rotation: &Rotation, overrides: &[Override], from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Segment> {
    let mut points = vec![from, to];
    let mut b = rotation.next_boundary(from);
    // Ca tối thiểu 1 ngày, khoảng xem tối đa vài chục ngày: số mốc nhỏ.
    while b < to && !rotation.members.is_empty() {
        points.push(b);
        b += rotation.shift;
    }
    for o in overrides {
        for t in [o.starts_at, o.ends_at] {
            if from < t && t < to {
                points.push(t);
            }
        }
    }
    points.sort_unstable();
    points.dedup();

    let mut out: Vec<Segment> = Vec::new();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let Some((user_id, override_id)) = who_at(rotation, overrides, start) else {
            continue;
        };
        match out.last_mut() {
            Some(last) if last.end == start && last.user_id == user_id && last.override_id == override_id => {
                last.end = end;
            }
            _ => out.push(Segment {
                user_id,
                start,
                end,
                override_id,
            }),
        }
    }
    out
}

/// Đoạn trực đang diễn ra và đoạn kế tiếp (nhìn tối đa 60 ngày).
pub fn current_and_next(
    rotation: &Rotation,
    overrides: &[Override],
    now: DateTime<Utc>,
) -> (Option<Segment>, Option<Segment>) {
    // Xem lùi 32 ngày để ca hiện tại mang giờ bắt đầu thật: ca dài tối đa 28 ngày, ca thay tạm tối đa 31 ngày.
    let list = segments(rotation, overrides, now - Duration::days(32), now + Duration::days(60));
    let mut it = list.into_iter().skip_while(|s| s.end <= now);
    match it.next() {
        Some(first) if first.start <= now => (Some(first), it.next()),
        Some(first) => (None, Some(first)),
        None => (None, None),
    }
}

#[derive(FromRow)]
struct ScheduleRow {
    id: Uuid,
    shift_days: i32,
    handoff_time: NaiveTime,
    start_date: NaiveDate,
    current_user_id: Option<Uuid>,
}

/// Vòng xoay và các ca thay tạm chưa kết thúc của một lịch.
pub async fn load(conn: &mut PgConnection, schedule_id: Uuid) -> sqlx::Result<Option<(Rotation, Vec<Override>)>> {
    let Some(row): Option<ScheduleRow> = sqlx::query_as(
        "SELECT id, shift_days, handoff_time, start_date, current_user_id FROM oncall_schedules WHERE id = $1",
    )
    .bind(schedule_id)
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    Ok(Some(load_row(conn, &row).await?))
}

async fn load_row(conn: &mut PgConnection, row: &ScheduleRow) -> sqlx::Result<(Rotation, Vec<Override>)> {
    let members: Vec<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM oncall_schedule_members WHERE schedule_id = $1 ORDER BY position")
            .bind(row.id)
            .fetch_all(&mut *conn)
            .await?;
    let overrides: Vec<Override> = sqlx::query_as(
        "SELECT id, user_id, starts_at, ends_at FROM oncall_overrides \
         WHERE schedule_id = $1 AND ends_at > now() ORDER BY created_at, id",
    )
    .bind(row.id)
    .fetch_all(&mut *conn)
    .await?;
    Ok((
        Rotation::new(row.start_date, row.handoff_time, row.shift_days, members),
        overrides,
    ))
}

/// Tính lại người đang trực của một lịch (`Some`) hoặc mọi lịch (`None`). Người trực đổi → cập nhật cache và đánh dấu
/// sửa tin gốc các nhóm đang mở của Route dùng lịch. Gọi dưới `groups::lock`.
pub async fn refresh(conn: &mut PgConnection, schedule_id: Option<Uuid>) -> sqlx::Result<()> {
    let rows: Vec<ScheduleRow> = sqlx::query_as(
        "SELECT id, shift_days, handoff_time, start_date, current_user_id FROM oncall_schedules \
         WHERE $1::uuid IS NULL OR id = $1",
    )
    .bind(schedule_id)
    .fetch_all(&mut *conn)
    .await?;
    let now = Utc::now();
    for row in rows {
        let (rotation, overrides) = load_row(conn, &row).await?;
        let current = who_at(&rotation, &overrides, now).map(|(user, _)| user);
        if current == row.current_user_id {
            continue;
        }
        sqlx::query("UPDATE oncall_schedules SET current_user_id = $2 WHERE id = $1")
            .bind(row.id)
            .bind(current)
            .execute(&mut *conn)
            .await?;
        mark_open_groups(conn, row.id).await?;
    }
    Ok(())
}

/// Đánh dấu sửa tin gốc các nhóm đang mở thuộc Route dùng lịch `schedule_id`. Gọi dưới `groups::lock`.
pub async fn mark_open_groups(conn: &mut PgConnection, schedule_id: Uuid) -> sqlx::Result<()> {
    let groups: Vec<Uuid> = sqlx::query_scalar(
        "SELECT g.id FROM alert_groups g JOIN routes r ON r.id = g.route_id \
         WHERE r.oncall_schedule_id = $1 AND g.status <> 'resolved'",
    )
    .bind(schedule_id)
    .fetch_all(&mut *conn)
    .await?;
    for gid in groups {
        crate::messenger::mark_dirty(conn, gid, None).await?;
    }
    Ok(())
}

/// Đánh dấu sửa tin gốc các nhóm đang mở của một Route (vừa gắn / bỏ / đổi lịch). Gọi dưới `groups::lock`.
pub async fn mark_route_groups(conn: &mut PgConnection, route_id: Uuid) -> sqlx::Result<()> {
    let groups: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM alert_groups WHERE route_id = $1 AND status <> 'resolved'")
            .bind(route_id)
            .fetch_all(&mut *conn)
            .await?;
    for gid in groups {
        crate::messenger::mark_dirty(conn, gid, None).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn ids(n: u128) -> Vec<Uuid> {
        (1..=n).map(Uuid::from_u128).collect()
    }

    /// Bắt đầu 01/12/2026 09:00 giờ VN (= 02:00 UTC), ca 7 ngày, 3 người.
    fn weekly() -> Rotation {
        Rotation::new(
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            7,
            ids(3),
        )
    }

    #[test]
    fn start_uses_vietnam_time() {
        assert_eq!(weekly().start, t("2026-12-01T02:00:00Z"));
    }

    #[test]
    fn rotation_hands_off_exactly_at_handoff_time() {
        let r = weekly();
        assert_eq!(
            who_at(&r, &[], t("2026-12-08T01:59:59Z")),
            Some((Uuid::from_u128(1), None))
        );
        assert_eq!(
            who_at(&r, &[], t("2026-12-08T02:00:00Z")),
            Some((Uuid::from_u128(2), None))
        );
        // Hết một vòng quay lại người đầu.
        assert_eq!(
            who_at(&r, &[], t("2026-12-22T02:00:00Z")),
            Some((Uuid::from_u128(1), None))
        );
    }

    #[test]
    fn nobody_before_start_or_without_members() {
        assert_eq!(who_at(&weekly(), &[], t("2026-12-01T01:59:59Z")), None);
        let empty = Rotation::new(
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            1,
            vec![],
        );
        assert_eq!(who_at(&empty, &[], t("2026-12-05T00:00:00Z")), None);
        assert!(segments(&empty, &[], t("2026-12-05T00:00:00Z"), t("2026-12-10T00:00:00Z")).is_empty());
    }

    #[test]
    fn later_override_wins() {
        let a = Override {
            id: Uuid::from_u128(100),
            user_id: Uuid::from_u128(7),
            starts_at: t("2026-12-03T00:00:00Z"),
            ends_at: t("2026-12-05T00:00:00Z"),
        };
        let b = Override {
            id: Uuid::from_u128(101),
            user_id: Uuid::from_u128(8),
            starts_at: t("2026-12-04T00:00:00Z"),
            ends_at: t("2026-12-04T12:00:00Z"),
        };
        let list = [a.clone(), b.clone()];
        assert_eq!(
            who_at(&weekly(), &list, t("2026-12-03T05:00:00Z")),
            Some((a.user_id, Some(a.id)))
        );
        assert_eq!(
            who_at(&weekly(), &list, t("2026-12-04T06:00:00Z")),
            Some((b.user_id, Some(b.id)))
        );
        // Ca thay tạm kết thúc đúng mốc `ends_at` (không tính mốc cuối).
        assert_eq!(
            who_at(&weekly(), &list, t("2026-12-05T00:00:00Z")),
            Some((Uuid::from_u128(1), None))
        );
    }

    #[test]
    fn segments_split_by_override_and_handoff() {
        let o = Override {
            id: Uuid::from_u128(100),
            user_id: Uuid::from_u128(9),
            starts_at: t("2026-12-07T00:00:00Z"),
            ends_at: t("2026-12-09T00:00:00Z"),
        };
        let got = segments(
            &weekly(),
            std::slice::from_ref(&o),
            t("2026-12-06T00:00:00Z"),
            t("2026-12-10T00:00:00Z"),
        );
        let want = vec![
            Segment {
                user_id: Uuid::from_u128(1),
                start: t("2026-12-06T00:00:00Z"),
                end: t("2026-12-07T00:00:00Z"),
                override_id: None,
            },
            // Ca thay tạm vắt qua mốc bàn giao 08/12 02:00 UTC: vẫn một đoạn.
            Segment {
                user_id: o.user_id,
                start: t("2026-12-07T00:00:00Z"),
                end: t("2026-12-09T00:00:00Z"),
                override_id: Some(o.id),
            },
            Segment {
                user_id: Uuid::from_u128(2),
                start: t("2026-12-09T00:00:00Z"),
                end: t("2026-12-10T00:00:00Z"),
                override_id: None,
            },
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn current_and_next_before_start() {
        let (current, next) = current_and_next(&weekly(), &[], t("2026-11-30T00:00:00Z"));
        assert!(current.is_none());
        let next = next.unwrap();
        assert_eq!(next.user_id, Uuid::from_u128(1));
        assert_eq!(next.start, t("2026-12-01T02:00:00Z"));
        assert_eq!(next.end, t("2026-12-08T02:00:00Z"));
    }

    #[test]
    fn current_and_next_during_rotation() {
        let (current, next) = current_and_next(&weekly(), &[], t("2026-12-10T00:00:00Z"));
        let current = current.unwrap();
        assert_eq!(current.user_id, Uuid::from_u128(2));
        // Giờ bắt đầu thật của ca (08/12 09:00 giờ VN), không phải thời điểm hỏi.
        assert_eq!(current.start, t("2026-12-08T02:00:00Z"));
        assert_eq!(current.end, t("2026-12-15T02:00:00Z"));
        assert_eq!(next.unwrap().user_id, Uuid::from_u128(3));
    }
}
