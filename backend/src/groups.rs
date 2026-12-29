//! "Groups writer": xử lý snapshot, định tuyến, gom Alert Group, vòng đời và lệnh của người dùng.
//! Mọi thay đổi Alert Group chạy trong transaction giữ `GROUPS_LOCK` (advisory lock), nên chỉ một nơi ghi tại một thời điểm.
use crate::alertmanager::{
    heartbeat_lost_alert, is_heartbeat, severity_level, severity_rank, Incoming, Labels, WebhookPayload,
    HEARTBEAT_LOST_FINGERPRINT, HEARTBEAT_LOST_MINUTES,
};
use crate::error::{AppError, AppResult};
use crate::matchers::{self, Route};
use crate::messenger;
use anyhow::Context;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, PgConnection, PgPool};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use uuid::Uuid;

const GROUPS_LOCK: i64 = 0x0A1E_47A6;
/// Alert vắng mặt trong snapshot của groupKey lâu chừng này (và vẫn vắng ở snapshot sau) → resolve "gone".
const GONE_MIN_ABSENCE_MINUTES: i32 = 15;
/// Sau khi người dùng resolve tay, alert còn firing được giữ yên chừng này rồi mới mở nhóm mới.
const GRACE_PERIOD_MINUTES: i32 = 10;
const SNAPSHOT_RETENTION_DAYS: i32 = 14;
/// Reminder: nhắc tối đa chừng này lần cho mỗi lần nhóm Firing chưa ai nhận.
const MAX_REMINDERS: i32 = 3;

pub async fn lock(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(GROUPS_LOCK)
        .execute(conn)
        .await?;
    Ok(())
}

/// Ghi sự kiện timeline, đánh dấu tin Telegram cần đối chiếu; trả id sự kiện. Gọi dưới `groups::lock`.
pub async fn timeline(
    conn: &mut PgConnection,
    group_id: Uuid,
    kind: &str,
    loud: bool,
    actor: Option<Uuid>,
    detail: Value,
) -> sqlx::Result<i64> {
    let entry_id: i64 = sqlx::query_scalar(
        "INSERT INTO timeline_entries (alert_group_id, kind, loud, actor_id, detail) VALUES ($1, $2, $3, $4, $5) \
         RETURNING id",
    )
    .bind(group_id)
    .bind(kind)
    .bind(loud)
    .bind(actor)
    .bind(DbJson(detail))
    .fetch_one(&mut *conn)
    .await?;
    // Mọi sự kiện đều có thể đổi nội dung tin gốc trên Telegram.
    messenger::mark_dirty(conn, group_id, Some(entry_id)).await?;
    // Email / Webhook: chỉ xếp hàng (cùng transaction), việc gửi do worker channels::dispatch làm ngoài lock.
    crate::channels::enqueue(conn, group_id, kind).await?;
    Ok(entry_id)
}

#[derive(FromRow)]
struct RouteRow {
    id: Uuid,
    name: String,
    matchers: Vec<String>,
    group_by: Vec<String>,
    reopen_window_minutes: i32,
}

pub async fn load_routes(conn: &mut PgConnection) -> anyhow::Result<Vec<Route>> {
    let rows: Vec<RouteRow> = sqlx::query_as(
        "SELECT id, name, matchers, group_by, reopen_window_minutes FROM routes \
         WHERE enabled OR is_default ORDER BY is_default, position, name",
    )
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(Route {
                matchers: matchers::parse_all(&r.matchers).map_err(anyhow::Error::msg)?,
                id: r.id,
                name: r.name,
                group_by: r.group_by,
                reopen_window_minutes: r.reopen_window_minutes,
            })
        })
        .collect()
}

// ----------------------------------------------------------------------
// Snapshot

#[derive(FromRow)]
pub struct SnapshotRow {
    pub id: i64,
    pub integration_id: Uuid,
    pub body: String,
}

#[derive(Default, Debug)]
pub struct Outcome {
    pub alerts: usize,
    pub dropped: usize,
}

#[derive(FromRow)]
struct ExistingAlert {
    id: Uuid,
    status: String,
    resolved_reason: Option<String>,
    starts_at: DateTime<Utc>,
    alert_group_id: Option<Uuid>,
}

#[derive(FromRow)]
struct ResolvedAlert {
    id: Uuid,
    alertname: String,
    alert_group_id: Option<Uuid>,
}

/// Fingerprint của alert firing thuộc `am_group_key`, vắng mặt trong snapshot nhưng khớp một silence còn hiệu lực của
/// cùng Integration.
async fn silenced_absent(
    conn: &mut PgConnection,
    integration: Uuid,
    am_group_key: &str,
    listed: &[String],
) -> sqlx::Result<Vec<String>> {
    let silences: Vec<DbJson<Vec<crate::silences::SilenceMatcher>>> = sqlx::query_scalar(
        // `pending` đã tới giờ bắt đầu: bản đồng bộ cũ hơn đồng hồ, Alertmanager đã coi là active.
        "SELECT matchers FROM am_silences WHERE integration_id = $1 AND state IN ('active', 'pending') \
           AND starts_at <= now() AND ends_at > now()",
    )
    .bind(integration)
    .fetch_all(&mut *conn)
    .await?;
    if silences.is_empty() {
        return Ok(Vec::new());
    }
    let absent: Vec<(String, DbJson<Labels>)> = sqlx::query_as(
        "SELECT fingerprint, labels FROM alerts \
         WHERE integration_id = $1 AND am_group_key = $2 AND status = 'firing' AND fingerprint <> ALL($3)",
    )
    .bind(integration)
    .bind(am_group_key)
    .bind(listed)
    .fetch_all(&mut *conn)
    .await?;
    Ok(absent
        .into_iter()
        .filter(|(_, labels)| {
            silences
                .iter()
                .any(|s| crate::silences::silence_matches(&s.0, &labels.0))
        })
        .map(|(fingerprint, _)| fingerprint)
        .collect())
}

pub async fn process_snapshot(conn: &mut PgConnection, snap: &SnapshotRow) -> anyhow::Result<Outcome> {
    let payload: WebhookPayload =
        serde_json::from_str(&snap.body).context("body không phải payload webhook Alertmanager")?;
    let static_labels: DbJson<Labels> = sqlx::query_scalar("SELECT static_labels FROM integrations WHERE id = $1")
        .bind(snap.integration_id)
        .fetch_one(&mut *conn)
        .await?;
    let routes = load_routes(conn).await?;

    let all_resolved = payload.all_resolved();
    let complete = payload.truncated_alerts == 0;
    let am_group_key = payload.group_key.clone();
    let mut touched: BTreeSet<Uuid> = BTreeSet::new();
    let mut listed: Vec<String> = Vec::new();
    let mut heartbeat = false;
    let mut outcome = Outcome::default();

    for raw in payload.alerts {
        let alert = raw.into_incoming(&static_labels.0);
        if is_heartbeat(&alert.alertname) {
            heartbeat |= alert.firing;
            continue;
        }
        outcome.alerts += 1;
        listed.push(alert.fingerprint.clone());

        let existing: Option<ExistingAlert> = sqlx::query_as(
            "SELECT id, status, resolved_reason, starts_at, alert_group_id FROM alerts \
             WHERE integration_id = $1 AND fingerprint = $2 FOR UPDATE",
        )
        .bind(snap.integration_id)
        .bind(&alert.fingerprint)
        .fetch_optional(&mut *conn)
        .await?;

        match (existing, alert.firing) {
            (None, true) => {
                let id = insert_alert(conn, snap.integration_id, am_group_key.as_deref(), &alert).await?;
                touched.insert(route_alert(conn, &routes, id, &alert.labels, &alert.alertname, None).await?);
            }
            (None, false) => outcome.dropped += 1,
            (Some(e), true) if e.status == "firing" => {
                refresh_alert(conn, e.id, am_group_key.as_deref(), &alert).await?;
                match e.alert_group_id {
                    Some(gid) => {
                        touched.insert(gid);
                    }
                    // Nhóm đã bị xoá: định tuyến lại.
                    None => {
                        touched.insert(route_alert(conn, &routes, e.id, &alert.labels, &alert.alertname, None).await?);
                    }
                }
            }
            (Some(e), true) => {
                // Bản gửi lại của lần firing đã được Alertmanager resolve → bỏ qua.
                let replay = e.starts_at == alert.starts_at && e.resolved_reason.as_deref() == Some("alertmanager");
                if replay {
                    outcome.dropped += 1;
                    continue;
                }
                refresh_alert(conn, e.id, am_group_key.as_deref(), &alert).await?;
                touched.insert(route_alert(conn, &routes, e.id, &alert.labels, &alert.alertname, None).await?);
            }
            (Some(e), false) if e.status == "firing" && alert.starts_at >= e.starts_at => {
                let resolved: Vec<ResolvedAlert> = sqlx::query_as(
                    "UPDATE alerts SET status = 'resolved', resolved_reason = 'alertmanager', \
                       ends_at = COALESCE($2, now()), missing_since = NULL, last_seen_at = now(), \
                       annotations = $3 \
                     WHERE id = $1 RETURNING id, alertname, alert_group_id",
                )
                .bind(e.id)
                .bind(alert.ends_at)
                .bind(DbJson(&alert.annotations))
                .fetch_all(&mut *conn)
                .await?;
                note_resolved(conn, &resolved, "alertmanager", &mut touched).await?;
            }
            (Some(_), false) => outcome.dropped += 1,
        }
    }

    if let Some(key) = am_group_key.as_deref() {
        // Alertmanager không gửi alert đang bị silence: alert khớp silence còn hiệu lực không phải bằng chứng vắng
        // mặt; bỏ mốc vắng để hết silence thì tính lại từ đầu.
        let silenced = silenced_absent(conn, snap.integration_id, key, &listed).await?;
        if !silenced.is_empty() {
            sqlx::query("UPDATE alerts SET missing_since = NULL WHERE integration_id = $1 AND fingerprint = ANY($2)")
                .bind(snap.integration_id)
                .bind(&silenced)
                .execute(&mut *conn)
                .await?;
            listed.extend(silenced);
        }
        if all_resolved {
            // "All alerts resolved": resolve cả alert không có tên trong danh sách (trừ alert đang bị silence).
            let resolved: Vec<ResolvedAlert> = sqlx::query_as(
                "UPDATE alerts SET status = 'resolved', resolved_reason = 'all_resolved', ends_at = now(), \
                   missing_since = NULL \
                 WHERE integration_id = $1 AND am_group_key = $2 AND status = 'firing' AND fingerprint <> ALL($3) \
                 RETURNING id, alertname, alert_group_id",
            )
            .bind(snap.integration_id)
            .bind(key)
            .bind(&listed)
            .fetch_all(&mut *conn)
            .await?;
            note_resolved(conn, &resolved, "all_resolved", &mut touched).await?;
        } else if complete {
            // Vắng mặt: đánh dấu lần đầu; vẫn vắng sau GONE_MIN_ABSENCE → resolve "gone".
            sqlx::query(
                "UPDATE alerts SET missing_since = COALESCE(missing_since, now()) \
                 WHERE integration_id = $1 AND am_group_key = $2 AND status = 'firing' AND fingerprint <> ALL($3)",
            )
            .bind(snap.integration_id)
            .bind(key)
            .bind(&listed)
            .execute(&mut *conn)
            .await?;
            let resolved: Vec<ResolvedAlert> = sqlx::query_as(
                "UPDATE alerts SET status = 'resolved', resolved_reason = 'gone', ends_at = now(), missing_since = NULL \
                 WHERE integration_id = $1 AND am_group_key = $2 AND status = 'firing' \
                   AND missing_since <= now() - make_interval(mins => $3) \
                 RETURNING id, alertname, alert_group_id",
            )
            .bind(snap.integration_id)
            .bind(key)
            .bind(GONE_MIN_ABSENCE_MINUTES)
            .fetch_all(&mut *conn)
            .await?;
            note_resolved(conn, &resolved, "gone", &mut touched).await?;
        }
    }

    if heartbeat {
        sqlx::query("UPDATE integrations SET last_heartbeat_at = now() WHERE id = $1")
            .bind(snap.integration_id)
            .execute(&mut *conn)
            .await?;
    }

    for gid in touched {
        refresh_group(conn, gid).await?;
    }
    Ok(outcome)
}

async fn insert_alert(
    conn: &mut PgConnection,
    integration_id: Uuid,
    am_group_key: Option<&str>,
    a: &Incoming,
) -> sqlx::Result<Uuid> {
    sqlx::query_scalar(
        "INSERT INTO alerts (id, integration_id, fingerprint, am_group_key, alertname, severity, namespace, instance, \
           status, labels, annotations, generator_url, starts_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'firing', $9, $10, $11, $12) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(integration_id)
    .bind(&a.fingerprint)
    .bind(am_group_key)
    .bind(&a.alertname)
    .bind(&a.severity)
    .bind(&a.namespace)
    .bind(&a.instance)
    .bind(DbJson(&a.labels))
    .bind(DbJson(&a.annotations))
    .bind(&a.generator_url)
    .bind(a.starts_at)
    .fetch_one(conn)
    .await
}

/// Alert firing được nhắc lại (hoặc firing lại): cập nhật label, đánh dấu có mặt.
async fn refresh_alert(
    conn: &mut PgConnection,
    id: Uuid,
    am_group_key: Option<&str>,
    a: &Incoming,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE alerts SET status = 'firing', resolved_reason = NULL, ends_at = NULL, missing_since = NULL, \
           last_seen_at = now(), am_group_key = COALESCE($2, am_group_key), alertname = $3, severity = $4, \
           namespace = $5, instance = $6, labels = $7, annotations = $8, generator_url = $9, starts_at = $10 \
         WHERE id = $1",
    )
    .bind(id)
    .bind(am_group_key)
    .bind(&a.alertname)
    .bind(&a.severity)
    .bind(&a.namespace)
    .bind(&a.instance)
    .bind(DbJson(&a.labels))
    .bind(DbJson(&a.annotations))
    .bind(&a.generator_url)
    .bind(a.starts_at)
    .execute(conn)
    .await?;
    Ok(())
}

async fn note_resolved(
    conn: &mut PgConnection,
    resolved: &[ResolvedAlert],
    reason: &str,
    touched: &mut BTreeSet<Uuid>,
) -> sqlx::Result<()> {
    for r in resolved {
        if let Some(gid) = r.alert_group_id {
            touched.insert(gid);
            timeline(
                conn,
                gid,
                "alert_resolved",
                false,
                None,
                json!({ "alertId": r.id, "alertname": r.alertname, "reason": reason }),
            )
            .await?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Định tuyến + gom nhóm

#[derive(FromRow)]
struct ReopenCandidate {
    id: Uuid,
    status_before_resolve: Option<String>,
    owner_id: Option<Uuid>,
}

/// Gắn một alert mới firing vào Alert Group (nhóm đang mở → Reopen → nhóm mới). Trả id nhóm.
async fn route_alert(
    conn: &mut PgConnection,
    routes: &[Route],
    alert_id: Uuid,
    labels: &Labels,
    alertname: &str,
    after_manual_resolve_of: Option<i64>,
) -> anyhow::Result<Uuid> {
    let route = matchers::select(routes, labels).context("không có Route nào khớp (thiếu Route mặc định?)")?;
    let key = route.group_key(labels);
    // Sự kiện tạo / reopen quyết định có tạo tin gốc không (`min_severity` của Destination) trước khi `refresh_group`
    // tính lại mức: alert `info` thì nhóm mang mức `info` ngay từ đầu. Mức khác giữ cách cũ (mặc định `warning`, tăng
    // lên `critical` qua `severity_raised`) để timeline không đổi.
    let starts_info = severity_level(labels.get("severity").map(String::as_str)) == "info";

    let open: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM alert_groups WHERE route_id = $1 AND group_key_hash = $2 AND status <> 'resolved'",
    )
    .bind(route.id)
    .bind(&key.hash)
    .fetch_optional(&mut *conn)
    .await?;

    let group_id = if let Some(gid) = open {
        timeline(
            conn,
            gid,
            "alert_added",
            false,
            None,
            json!({ "alertId": alert_id, "alertname": alertname }),
        )
        .await?;
        gid
    } else {
        let reopen: Option<ReopenCandidate> = sqlx::query_as(
            "SELECT id, status_before_resolve, owner_id FROM alert_groups \
             WHERE route_id = $1 AND group_key_hash = $2 AND status = 'resolved' AND resolved_by = 'system' \
               AND resolved_at > now() - make_interval(mins => $3) \
             ORDER BY resolved_at DESC LIMIT 1",
        )
        .bind(route.id)
        .bind(&key.hash)
        .bind(route.reopen_window_minutes)
        .fetch_optional(&mut *conn)
        .await?;

        if let Some(g) = reopen.filter(|_| after_manual_resolve_of.is_none()) {
            // Giữ Owner nếu nhóm đã được ack trước khi hệ thống resolve.
            let acked = g.status_before_resolve.as_deref() == Some("acknowledged") && g.owner_id.is_some();
            sqlx::query(
                "UPDATE alert_groups SET status = $2, owner_id = CASE WHEN $2 = 'acknowledged' THEN owner_id END, \
                   acked_at = CASE WHEN $2 = 'acknowledged' THEN now() END, \
                   resolved_by = NULL, resolved_at = NULL, status_before_resolve = NULL, snoozed_until = NULL, \
                   reopen_count = reopen_count + 1, updated_at = now(), \
                   severity = CASE WHEN $3 THEN 'info' ELSE severity END \
                 WHERE id = $1",
            )
            .bind(g.id)
            .bind(if acked { "acknowledged" } else { "firing" })
            .bind(starts_info)
            .execute(&mut *conn)
            .await?;
            timeline(
                conn,
                g.id,
                "reopened",
                true,
                None,
                json!({ "alertId": alert_id, "alertname": alertname }),
            )
            .await?;
            g.id
        } else {
            let gid = Uuid::new_v4();
            let number: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(number), 0) + 1 FROM alert_groups")
                .fetch_one(&mut *conn)
                .await?;
            sqlx::query(
                "INSERT INTO alert_groups (id, number, route_id, group_key, group_key_hash, title, status, severity) \
                 VALUES ($1, $2, $3, $4, $5, $6, 'firing', CASE WHEN $7 THEN 'info' ELSE 'warning' END)",
            )
            .bind(gid)
            .bind(number)
            .bind(route.id)
            .bind(DbJson(&key.values))
            .bind(&key.hash)
            .bind(route.title(&key, alertname))
            .bind(starts_info)
            .execute(&mut *conn)
            .await?;
            timeline(
                conn,
                gid,
                "created",
                true,
                None,
                json!({
                    "alertId": alert_id, "alertname": alertname, "route": route.name,
                    "groupKey": key.values, "afterManualResolveOf": after_manual_resolve_of,
                }),
            )
            .await?;
            gid
        }
    };

    sqlx::query("UPDATE alerts SET alert_group_id = $2 WHERE id = $1")
        .bind(alert_id)
        .bind(group_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO alert_group_alerts (alert_group_id, alert_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(group_id)
        .bind(alert_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE alert_groups SET last_alert_at = now(), updated_at = now() WHERE id = $1")
        .bind(group_id)
        .execute(&mut *conn)
        .await?;
    Ok(group_id)
}

#[derive(FromRow)]
struct GroupState {
    status: String,
    severity: String,
    firing_count: i32,
}

/// Tính lại số alert firing và mức độ; hết alert firing thì hệ thống resolve nhóm.
async fn refresh_group(conn: &mut PgConnection, group_id: Uuid) -> sqlx::Result<()> {
    let Some(group): Option<GroupState> =
        sqlx::query_as("SELECT status, severity, firing_count FROM alert_groups WHERE id = $1 FOR UPDATE")
            .bind(group_id)
            .fetch_optional(&mut *conn)
            .await?
    else {
        return Ok(());
    };
    let severities: Vec<Option<String>> =
        sqlx::query_scalar("SELECT severity FROM alerts WHERE alert_group_id = $1 AND status = 'firing'")
            .bind(group_id)
            .fetch_all(&mut *conn)
            .await?;

    if severities.is_empty() {
        if group.firing_count != 0 {
            messenger::mark_dirty(conn, group_id, None).await?;
        }
        sqlx::query("UPDATE alert_groups SET firing_count = 0, updated_at = now() WHERE id = $1")
            .bind(group_id)
            .execute(&mut *conn)
            .await?;
        // Nhóm đã được người dùng resolve: giữ nguyên.
        if group.status != "resolved" {
            sqlx::query(
                "UPDATE alert_groups SET status_before_resolve = status, status = 'resolved', resolved_by = 'system', \
                   resolved_at = now(), snoozed_until = NULL WHERE id = $1",
            )
            .bind(group_id)
            .execute(&mut *conn)
            .await?;
            timeline(conn, group_id, "resolved", true, None, json!({ "by": "system" })).await?;
        }
        return Ok(());
    }

    let level = severities
        .iter()
        .map(|s| severity_level(s.as_deref()))
        .max_by_key(|l| severity_rank(l))
        .unwrap_or("warning");
    sqlx::query("UPDATE alert_groups SET firing_count = $2, severity = $3, updated_at = now() WHERE id = $1")
        .bind(group_id)
        .bind(severities.len() as i32)
        .bind(level)
        .execute(&mut *conn)
        .await?;
    // Số alert / mức độ đổi mà không kèm sự kiện timeline: tin gốc vẫn cần sửa.
    if group.firing_count != severities.len() as i32 || group.severity != level {
        messenger::mark_dirty(conn, group_id, None).await?;
    }
    if group.status != "resolved" && severity_rank(level) > severity_rank(&group.severity) {
        let loud = level == "critical";
        timeline(
            conn,
            group_id,
            "severity_raised",
            loud,
            None,
            json!({ "from": group.severity, "to": level }),
        )
        .await?;
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Việc định kỳ

#[derive(FromRow)]
struct GraceAlert {
    id: Uuid,
    alertname: String,
    labels: DbJson<Labels>,
    number: Option<i64>,
}

/// Hết hạn snooze, hết grace period sau resolve tay, nhóm mở không còn alert firing, dọn snapshot cũ.
/// `started`: lúc worker của process này khởi động (xem `heartbeats`).
pub async fn sweep(pool: &PgPool, started: Instant) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    lock(&mut tx).await?;

    let expired: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE alert_groups SET status = 'firing', snoozed_until = NULL, owner_id = NULL, updated_at = now() \
         WHERE status = 'snoozed' AND snoozed_until <= now() RETURNING id",
    )
    .fetch_all(&mut *tx)
    .await?;
    for gid in expired {
        timeline(&mut tx, gid, "snooze_ended", true, None, json!({})).await?;
    }

    ack_timeouts(&mut tx).await?;
    reminders(&mut tx).await?;
    heartbeats(&mut tx, started).await?;
    // Tới giờ bàn giao / ca thay tạm bắt đầu hoặc kết thúc: cập nhật người đang trực, sửa tin gốc nhóm đang mở.
    crate::oncall::refresh(&mut tx, None).await?;
    // Sau khi cập nhật người đang trực, để bước escalation báo đúng người trực mới.
    crate::escalation::run(&mut tx).await?;
    crate::messenger::storm::end_quiet(&mut tx).await?;

    // Alert vẫn firing sau grace period của nhóm bị resolve tay (hoặc mất nhóm) → định tuyến lại.
    let leftovers: Vec<GraceAlert> = sqlx::query_as(
        "SELECT a.id, a.alertname, a.labels, g.number FROM alerts a \
         LEFT JOIN alert_groups g ON g.id = a.alert_group_id \
         WHERE a.status = 'firing' AND (g.id IS NULL OR (g.status = 'resolved' AND g.resolved_by = 'user' \
           AND g.resolved_at <= now() - make_interval(mins => $1)))",
    )
    .bind(GRACE_PERIOD_MINUTES)
    .fetch_all(&mut *tx)
    .await?;
    if !leftovers.is_empty() {
        let routes = load_routes(&mut tx).await?;
        let mut touched = BTreeSet::new();
        for a in leftovers {
            // Mất nhóm (số None): coi như alert mới, cho phép Reopen.
            let gid = route_alert(&mut tx, &routes, a.id, &a.labels.0, &a.alertname, a.number).await?;
            touched.insert(gid);
        }
        for gid in touched {
            refresh_group(&mut tx, gid).await?;
        }
    }

    // Nhóm mở mà không còn alert firing (vd Integration bị xoá).
    let empty: Vec<Uuid> = sqlx::query_scalar(
        "SELECT g.id FROM alert_groups g WHERE g.status <> 'resolved' \
         AND NOT EXISTS (SELECT 1 FROM alerts a WHERE a.alert_group_id = g.id AND a.status = 'firing')",
    )
    .fetch_all(&mut *tx)
    .await?;
    for gid in empty {
        refresh_group(&mut tx, gid).await?;
    }

    sqlx::query("DELETE FROM snapshots WHERE status <> 'pending' AND received_at < now() - make_interval(days => $1)")
        .bind(SNAPSHOT_RETENTION_DAYS)
        .execute(&mut *tx)
        .await?;
    // Audit log quá hạn: xoá theo lô (lượt sau xoá tiếp), không giữ lock lâu.
    sqlx::query(
        "DELETE FROM audit_log WHERE id IN (SELECT id FROM audit_log WHERE at < now() - make_interval(days => $1) \
         ORDER BY id LIMIT $2)",
    )
    .bind(crate::audit::RETENTION_DAYS)
    .bind(crate::audit::RETENTION_BATCH)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

#[derive(FromRow)]
struct LostHeartbeat {
    id: Uuid,
    name: String,
    static_labels: DbJson<Labels>,
    last_heartbeat_at: DateTime<Utc>,
    alert_id: Option<Uuid>,
}

/// Internal alert khi mất Heartbeat: Integration (đang bật, đã từng có Heartbeat) không nhận Watchdog quá
/// `HEARTBEAT_LOST_MINUTES` → alert `HeartbeatLost` firing, định tuyến như alert mới; Heartbeat về, Integration bị tắt
/// hoặc không còn theo dõi heartbeat (`heartbeat_monitored = false`) → resolve lý do `heartbeat`.
///
/// Không tạo mới khi process mới chạy chưa đủ `HEARTBEAT_LOST_MINUTES` (backend vừa tắt lâu thì mọi Heartbeat đều cũ),
/// hoặc Integration còn snapshot `pending` (Watchdog có thể đang chờ xử lý).
async fn heartbeats(conn: &mut PgConnection, started: Instant) -> anyhow::Result<()> {
    let mut touched = BTreeSet::new();

    let resolved: Vec<ResolvedAlert> = sqlx::query_as(
        "UPDATE alerts a SET status = 'resolved', resolved_reason = 'heartbeat', ends_at = now(), missing_since = NULL \
         FROM integrations i \
         WHERE a.integration_id = i.id AND a.fingerprint = $1 AND a.status = 'firing' \
           AND (NOT i.enabled OR NOT i.heartbeat_monitored OR i.last_heartbeat_at > now() - make_interval(mins => $2)) \
         RETURNING a.id, a.alertname, a.alert_group_id",
    )
    .bind(HEARTBEAT_LOST_FINGERPRINT)
    .bind(HEARTBEAT_LOST_MINUTES)
    .fetch_all(&mut *conn)
    .await?;
    note_resolved(conn, &resolved, "heartbeat", &mut touched).await?;

    let warmed_up = started.elapsed() >= Duration::from_secs(60 * HEARTBEAT_LOST_MINUTES as u64);
    if warmed_up {
        let lost: Vec<LostHeartbeat> = sqlx::query_as(
            "SELECT i.id, i.name, i.static_labels, i.last_heartbeat_at, a.id AS alert_id FROM integrations i \
             LEFT JOIN alerts a ON a.integration_id = i.id AND a.fingerprint = $1 \
             WHERE i.enabled AND i.heartbeat_monitored AND i.last_heartbeat_at <= now() - make_interval(mins => $2) \
               AND (a.id IS NULL OR a.status <> 'firing') \
               AND NOT EXISTS (SELECT 1 FROM snapshots s WHERE s.integration_id = i.id AND s.status = 'pending')",
        )
        .bind(HEARTBEAT_LOST_FINGERPRINT)
        .bind(HEARTBEAT_LOST_MINUTES)
        .fetch_all(&mut *conn)
        .await?;
        if !lost.is_empty() {
            let routes = load_routes(conn).await?;
            for i in lost {
                let alert = heartbeat_lost_alert(&i.name, &i.static_labels.0, i.last_heartbeat_at, Utc::now());
                let alert_id = match i.alert_id {
                    Some(id) => {
                        refresh_alert(conn, id, None, &alert).await?;
                        id
                    }
                    None => insert_alert(conn, i.id, None, &alert).await?,
                };
                tracing::warn!(integration = %i.name, "mất Heartbeat, tạo alert nội bộ HeartbeatLost");
                touched.insert(route_alert(conn, &routes, alert_id, &alert.labels, &alert.alertname, None).await?);
            }
        }
    }

    for gid in touched {
        refresh_group(conn, gid).await?;
    }
    Ok(())
}

/// Nhóm đã ack quá `routes.ack_timeout_minutes` mà chưa xong → về Firing, bỏ Owner, báo lại (loud).
async fn ack_timeouts(conn: &mut PgConnection) -> sqlx::Result<()> {
    // Nhóm ack trước khi có cột `acked_at` (hoặc dữ liệu cũ): bắt đầu tính từ bây giờ.
    sqlx::query("UPDATE alert_groups SET acked_at = now() WHERE status = 'acknowledged' AND acked_at IS NULL")
        .execute(&mut *conn)
        .await?;
    let due: Vec<(Uuid, Option<Uuid>, i32)> = sqlx::query_as(
        "WITH due AS ( \
           SELECT g.id, g.owner_id, r.ack_timeout_minutes AS minutes FROM alert_groups g JOIN routes r ON r.id = g.route_id \
           WHERE g.status = 'acknowledged' AND r.ack_timeout_minutes IS NOT NULL \
             AND g.acked_at <= now() - make_interval(mins => r.ack_timeout_minutes) FOR UPDATE OF g) \
         UPDATE alert_groups g SET status = 'firing', owner_id = NULL, acked_at = NULL, updated_at = now() \
         FROM due WHERE g.id = due.id RETURNING due.id, due.owner_id, due.minutes",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (gid, owner, minutes) in due {
        let detail = json!({ "previousOwner": owner, "minutes": minutes });
        timeline(conn, gid, "ack_timeout", true, None, detail).await?;
    }
    Ok(())
}

/// Nhóm Firing chưa ai nhận: nhắc lại (loud) mỗi `routes.reminder_minutes`, tối đa `MAX_REMINDERS` lần cho mỗi lần Firing.
/// Chu kỳ bắt đầu ở lần quét đầu tiên thấy nhóm Firing (trễ tối đa một chu kỳ quét) và đặt lại khi nhóm rời Firing.
/// Route có Escalation policy thì không nhắc (escalation thay cho Reminder). Nhóm thuộc Incident chưa Resolved (L3) cũng
/// không nhắc: đã có người chỉ huy.
async fn reminders(conn: &mut PgConnection) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE alert_groups g SET next_reminder_at = NULL, reminders_sent = 0 \
         WHERE (g.status <> 'firing' \
             OR EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved')) \
           AND (g.next_reminder_at IS NOT NULL OR g.reminders_sent > 0)",
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE alert_groups g SET next_reminder_at = now() + make_interval(mins => r.reminder_minutes) \
         FROM routes r WHERE r.id = g.route_id AND r.reminder_minutes IS NOT NULL AND r.escalation_policy_id IS NULL \
           AND g.status = 'firing' AND g.next_reminder_at IS NULL AND g.reminders_sent = 0 \
           AND NOT EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved')",
    )
    .execute(&mut *conn)
    .await?;
    let due: Vec<(Uuid, i32, i32)> = sqlx::query_as(
        "WITH due AS ( \
           SELECT g.id, g.reminders_sent + 1 AS sent, r.reminder_minutes AS minutes \
           FROM alert_groups g JOIN routes r ON r.id = g.route_id \
           WHERE g.status = 'firing' AND r.reminder_minutes IS NOT NULL AND r.escalation_policy_id IS NULL \
             AND g.next_reminder_at <= now() AND g.reminders_sent < $1 FOR UPDATE OF g) \
         UPDATE alert_groups g SET reminders_sent = due.sent, \
           next_reminder_at = CASE WHEN due.sent < $1 THEN now() + make_interval(mins => due.minutes) END \
         FROM due WHERE g.id = due.id RETURNING due.id, due.sent, due.minutes",
    )
    .bind(MAX_REMINDERS)
    .fetch_all(&mut *conn)
    .await?;
    for (gid, sent, minutes) in due {
        let detail = json!({ "count": sent, "max": MAX_REMINDERS, "minutes": minutes });
        timeline(conn, gid, "reminder", true, None, detail).await?;
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Lệnh của người dùng

pub enum Command {
    Ack,
    Unack,
    Snooze(Option<DateTime<Utc>>),
    Unsnooze,
    Resolve,
    Unresolve,
    Note(String),
}

#[derive(FromRow)]
struct CommandTarget {
    status: String,
    owner_id: Option<Uuid>,
    resolved_by: Option<String>,
    route_id: Option<Uuid>,
    group_key_hash: String,
}

fn bad(message: &str) -> AppError {
    AppError::BadRequest(message.to_owned())
}

/// Chạy lệnh của người dùng. `via`: nguồn thao tác ghi vào timeline (vd. `telegram`); `None` = web.
pub async fn execute(pool: &PgPool, group_id: Uuid, actor: Uuid, command: Command, via: Option<&str>) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    lock(&mut tx).await?;
    let g: CommandTarget = sqlx::query_as(
        "SELECT status, owner_id, resolved_by, route_id, group_key_hash FROM alert_groups WHERE id = $1 FOR UPDATE",
    )
    .bind(group_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;
    let open = g.status != "resolved";

    // (trạng thái mới, owner mới, snoozed_until, loại sự kiện, chi tiết)
    let (status, owner, until, kind, detail): (&str, Option<Uuid>, Option<DateTime<Utc>>, &str, Value) = match command {
        Command::Ack => {
            if !open {
                return Err(bad("Nhóm đã resolve."));
            }
            if g.status == "acknowledged" && g.owner_id == Some(actor) {
                return Ok(());
            }
            let takeover = g.status == "acknowledged" && g.owner_id.is_some();
            let kind = if takeover { "taken_over" } else { "acknowledged" };
            (
                "acknowledged",
                Some(actor),
                None,
                kind,
                json!({ "previousOwner": g.owner_id }),
            )
        }
        Command::Unack => {
            if g.status != "acknowledged" {
                return Err(bad("Nhóm chưa được ack."));
            }
            ("firing", None, None, "unacknowledged", json!({}))
        }
        Command::Snooze(until) => {
            if !open {
                return Err(bad("Nhóm đã resolve."));
            }
            if until.is_some_and(|t| t <= Utc::now()) {
                return Err(bad("Thời điểm hết snooze phải ở tương lai."));
            }
            ("snoozed", g.owner_id, until, "snoozed", json!({ "until": until }))
        }
        Command::Unsnooze => {
            if g.status != "snoozed" {
                return Err(bad("Nhóm không ở trạng thái snooze."));
            }
            ("firing", None, None, "unsnoozed", json!({}))
        }
        Command::Resolve => {
            if !open {
                return Err(bad("Nhóm đã resolve."));
            }
            ("resolved", g.owner_id, None, "resolved", json!({ "by": "user" }))
        }
        Command::Unresolve => {
            if open || g.resolved_by.as_deref() != Some("user") {
                return Err(bad("Chỉ mở lại được nhóm do người dùng resolve."));
            }
            let firing: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM alerts WHERE alert_group_id = $1 AND status = 'firing'")
                    .bind(group_id)
                    .fetch_one(&mut *tx)
                    .await?;
            if firing == 0 {
                return Err(bad("Không còn cảnh báo nào firing trong nhóm."));
            }
            let newer: Option<i64> = sqlx::query_scalar(
                "SELECT number FROM alert_groups WHERE route_id = $1 AND group_key_hash = $2 AND status <> 'resolved'",
            )
            .bind(g.route_id)
            .bind(&g.group_key_hash)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(n) = newer {
                return Err(AppError::Conflict(format!("Đã có nhóm #{n} đang mở cho cùng khoá.")));
            }
            ("firing", None, None, "unresolved", json!({}))
        }
        Command::Note(text) => {
            let text = text.trim();
            if text.is_empty() || text.chars().count() > 2000 {
                return Err(bad("Ghi chú phải có nội dung và không quá 2000 ký tự."));
            }
            timeline(
                &mut tx,
                group_id,
                "note",
                false,
                Some(actor),
                with_via(json!({ "text": text }), via),
            )
            .await?;
            sqlx::query("UPDATE alert_groups SET updated_at = now() WHERE id = $1")
                .bind(group_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            return Ok(());
        }
    };

    sqlx::query(
        "UPDATE alert_groups SET \
           status_before_resolve = CASE WHEN $2 = 'resolved' THEN status END, \
           status = $2, owner_id = $3, snoozed_until = $4, \
           acked_at = CASE WHEN $2 = 'acknowledged' THEN now() END, \
           resolved_by = CASE WHEN $2 = 'resolved' THEN 'user' END, \
           resolved_at = CASE WHEN $2 = 'resolved' THEN now() END, \
           updated_at = now() \
         WHERE id = $1",
    )
    .bind(group_id)
    .bind(status)
    .bind(owner)
    .bind(until)
    .execute(&mut *tx)
    .await?;
    timeline(&mut tx, group_id, kind, false, Some(actor), with_via(detail, via)).await?;
    tx.commit().await?;
    Ok(())
}

fn with_via(mut detail: Value, via: Option<&str>) -> Value {
    if let (Some(via), Some(map)) = (via, detail.as_object_mut()) {
        map.insert("via".to_owned(), json!(via));
    }
    detail
}
