//! Silence sync (L2 giai đoạn 3): POST /api/alert-groups/{id}/silence|unsilence, GET /api/silences,
//! DELETE /api/silences/{integrationId}/{silenceId}, POST /api/integrations/{id}/test-alertmanager.
//!
//! Gọi Alertmanager trước, rồi mới mở transaction + `groups::lock` để ghi nhóm (không gọi mạng khi giữ khoá).
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::silences::{build_matchers, NewSilence, SilenceMatcher, Target, MAX_SILENCE_MINUTES, SELECT_TARGET};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection, PgPool};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SilenceDto {
    integration_id: Uuid,
    integration_name: String,
    silence_id: String,
    matchers: DbJson<Vec<SilenceMatcher>>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    state: String,
    created_by: String,
    comment: String,
    alert_group_id: Option<Uuid>,
    alert_group_number: Option<i64>,
    synced_at: DateTime<Utc>,
}

const SELECT_SILENCE: &str = "SELECT s.integration_id, i.name AS integration_name, s.silence_id, s.matchers, \
     s.starts_at, s.ends_at, s.state, s.created_by, s.comment, s.alert_group_id, g.number AS alert_group_number, \
     s.synced_at FROM am_silences s JOIN integrations i ON i.id = s.integration_id \
     LEFT JOIN alert_groups g ON g.id = s.alert_group_id";

/// Silence còn hiệu lực do app tạo cho nhóm (hiện ở chi tiết nhóm).
pub async fn of_group(pool: &PgPool, group: Uuid) -> sqlx::Result<Vec<SilenceDto>> {
    sqlx::query_as(AssertSqlSafe(format!(
        "{SELECT_SILENCE} WHERE s.alert_group_id = $1 AND s.state IN ('active', 'pending') AND s.ends_at > now() \
         ORDER BY i.name"
    )))
    .bind(group)
    .fetch_all(pool)
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    integration_id: Option<Uuid>,
    /// active (mặc định, gồm cả pending) | expired | all
    state: Option<String>,
}

pub async fn list(
    _user: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<SilenceDto>>> {
    let filter = match q.state.as_deref().unwrap_or("active") {
        "active" => "s.state IN ('active', 'pending') AND s.ends_at > now()",
        "expired" => "(s.state = 'expired' OR s.ends_at <= now())",
        "all" => "TRUE",
        _ => {
            return Err(AppError::BadRequest(
                "state phải là active, expired hoặc all.".to_owned(),
            ))
        }
    };
    let items = sqlx::query_as(AssertSqlSafe(format!(
        "{SELECT_SILENCE} WHERE {filter} AND ($1::uuid IS NULL OR s.integration_id = $1) \
         ORDER BY s.ends_at DESC LIMIT 500"
    )))
    .bind(q.integration_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

async fn target(conn: &mut PgConnection, id: Uuid) -> AppResult<Target> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_TARGET} WHERE id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Integration.".to_owned()))
}

// ----------------------------------------------------------------------
// Silence một nhóm

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SilenceBody {
    minutes: Option<i64>,
    until: Option<DateTime<Utc>>,
    comment: Option<String>,
}

#[derive(FromRow)]
struct GroupRow {
    number: i64,
    status: String,
    group_key: DbJson<BTreeMap<String, String>>,
}

/// Alertmanager của nhóm: mỗi Integration có alert firing trong nhóm, kèm các alertname.
#[derive(FromRow)]
struct GroupSource {
    integration_id: Uuid,
    alertnames: Vec<String>,
}

pub async fn silence(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<SilenceBody>,
) -> AppResult<StatusCode> {
    let now = Utc::now();
    let ends_at = match (body.until, body.minutes) {
        (Some(t), _) => t,
        (None, Some(m)) if m >= 1 => now + Duration::minutes(m),
        _ => return Err(AppError::BadRequest("Chọn thời hạn silence.".to_owned())),
    };
    if ends_at <= now || ends_at > now + Duration::minutes(MAX_SILENCE_MINUTES) {
        return Err(AppError::BadRequest(
            "Thời hạn silence từ 1 phút đến 7 ngày.".to_owned(),
        ));
    }
    let note = body.comment.unwrap_or_default().trim().to_owned();
    if note.chars().count() > 500 {
        return Err(AppError::BadRequest("Ghi chú không quá 500 ký tự.".to_owned()));
    }

    let mut conn = state.pool.acquire().await?;
    let group: GroupRow = sqlx::query_as("SELECT number, status, group_key FROM alert_groups WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;
    if group.status == "resolved" {
        return Err(AppError::BadRequest("Nhóm đã resolve.".to_owned()));
    }
    let sources: Vec<GroupSource> = sqlx::query_as(
        "SELECT a.integration_id, array_agg(DISTINCT a.alertname) AS alertnames \
         FROM alert_group_alerts ga JOIN alerts a ON a.id = ga.alert_id \
         WHERE ga.alert_group_id = $1 AND a.status = 'firing' GROUP BY a.integration_id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    if sources.is_empty() {
        return Err(AppError::BadRequest("Nhóm không còn cảnh báo nào firing.".to_owned()));
    }
    let author: String = sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&mut *conn)
        .await?;

    // Chuẩn bị đủ trước khi gọi: một Integration thiếu URL / matcher thì không tạo silence nào.
    let mut plans: Vec<(Target, Vec<SilenceMatcher>)> = Vec::new();
    for source in &sources {
        let target = target(&mut conn, source.integration_id).await?;
        if target.alertmanager_url.is_none() {
            return Err(AppError::BadRequest(format!(
                "Integration {} chưa cấu hình Alertmanager URL.",
                target.name
            )));
        }
        let matchers = build_matchers(&group.group_key.0, &target.static_labels.0, &source.alertnames)
            .map_err(AppError::BadRequest)?;
        plans.push((target, matchers));
    }
    drop(conn);

    let comment = if note.is_empty() {
        format!("Alert Aggregation #{}", group.number)
    } else {
        format!("Alert Aggregation #{}: {note}", group.number)
    };
    let mut created: Vec<(&Target, &[SilenceMatcher], String)> = Vec::new();
    for (target, matchers) in &plans {
        let request = NewSilence {
            matchers,
            // Alertmanager đổi startsAt trong quá khứ thành giờ của nó: lùi 1 phút để silence có hiệu lực ngay dù
            // đồng hồ máy này nhanh hơn Alertmanager vài giây (nếu không sẽ là `pending`).
            starts_at: now - Duration::minutes(1),
            ends_at,
            created_by: &author,
            comment: &comment,
        };
        match state.silences.create(target, &request).await {
            Ok(silence_id) => created.push((target, matchers, silence_id)),
            Err(error) => {
                rollback(&state, &created).await;
                return Err(AppError::Upstream(error));
            }
        }
    }

    let saved = save_silence(
        &state,
        &user,
        id,
        &Request {
            number: group.number,
            ends_at,
            note: &note,
            comment: &comment,
        },
        &created,
    )
    .await;
    if let Err(error) = saved {
        rollback(&state, &created).await;
        return Err(error);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Ghi DB lỗi / Alertmanager khác lỗi sau khi đã tạo vài silence: gỡ lại (cố một lần).
async fn rollback(state: &AppState, created: &[(&Target, &[SilenceMatcher], String)]) {
    for (target, _, silence_id) in created {
        if let Err(error) = state.silences.expire(target, silence_id).await {
            tracing::warn!(integration = %target.name, silence = %silence_id, %error, "không gỡ được silence vừa tạo");
        }
    }
}

struct Request<'a> {
    number: i64,
    ends_at: DateTime<Utc>,
    note: &'a str,
    comment: &'a str,
}

async fn save_silence(
    state: &AppState,
    user: &CurrentUser,
    id: Uuid,
    req: &Request<'_>,
    created: &[(&Target, &[SilenceMatcher], String)],
) -> AppResult<()> {
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM alert_groups WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    match status.as_deref() {
        None => return Err(AppError::NotFound("Không tìm thấy Alert Group.".to_owned())),
        Some("resolved") => return Err(AppError::Conflict("Nhóm vừa được resolve.".to_owned())),
        _ => {}
    }
    for (target, matchers, silence_id) in created {
        sqlx::query(
            "INSERT INTO am_silences (integration_id, silence_id, matchers, starts_at, ends_at, state, created_by, \
               comment, alert_group_id, created_by_user_id) \
             SELECT $1, $2, $3, now(), $4, 'active', u.display_name, $5, $6, u.id FROM users u WHERE u.id = $7 \
             ON CONFLICT (integration_id, silence_id) DO UPDATE SET alert_group_id = EXCLUDED.alert_group_id, \
               created_by_user_id = EXCLUDED.created_by_user_id",
        )
        .bind(target.id)
        .bind(silence_id)
        .bind(DbJson(matchers))
        .bind(req.ends_at)
        .bind(req.comment)
        .bind(id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }
    // Silence = Snooze tới lúc silence hết hạn (giữ Owner như Snooze).
    sqlx::query(
        "UPDATE alert_groups SET status = 'snoozed', snoozed_until = $2, acked_at = NULL, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(req.ends_at)
    .execute(&mut *tx)
    .await?;
    let detail: Vec<Value> = created
        .iter()
        .map(|(t, m, s)| {
            json!({
                "integration": t.name,
                "silenceId": s,
                "matchers": m.iter().map(ToString::to_string).collect::<Vec<_>>(),
            })
        })
        .collect();
    groups::timeline(
        &mut tx,
        id,
        "silenced",
        true,
        Some(user.id),
        json!({ "until": req.ends_at, "comment": req.note, "silences": detail }),
    )
    .await?;
    let entry = Entry::user(user, "silence.create", "alert_group", id, format!("#{}", req.number))
        .changes(json!({ "until": req.ends_at, "comment": req.note, "silences": detail }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(())
}

// ----------------------------------------------------------------------
// Gỡ silence

#[derive(FromRow)]
struct OwnSilence {
    integration_id: Uuid,
    silence_id: String,
}

/// Gỡ các silence app đã tạo cho nhóm; nhóm về Firing nếu đang Snoozed.
pub async fn unsilence(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let mut conn = state.pool.acquire().await?;
    let number: i64 = sqlx::query_scalar("SELECT number FROM alert_groups WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Alert Group.".to_owned()))?;
    let own: Vec<OwnSilence> = sqlx::query_as(
        "SELECT integration_id, silence_id FROM am_silences \
         WHERE alert_group_id = $1 AND state IN ('active', 'pending') AND ends_at > now()",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    if own.is_empty() {
        return Err(AppError::BadRequest(
            "Nhóm không có silence nào đang hiệu lực.".to_owned(),
        ));
    }
    let mut expired = Vec::new();
    for s in &own {
        let target = target(&mut conn, s.integration_id).await?;
        state
            .silences
            .expire(&target, &s.silence_id)
            .await
            .map_err(AppError::Upstream)?;
        expired.push(json!({ "integration": target.name, "silenceId": s.silence_id }));
    }
    drop(conn);

    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    for s in &own {
        mark_expired(&mut tx, s.integration_id, &s.silence_id).await?;
    }
    crate::silences::release_group(&mut tx, id, Some(user.id), "unsilenced").await?;
    let entry = Entry::user(&user, "silence.expire", "alert_group", id, format!("#{number}"))
        .changes(json!({ "silences": expired }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn mark_expired(conn: &mut PgConnection, integration: Uuid, silence_id: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE am_silences SET state = 'expired', ends_at = LEAST(ends_at, now()) \
         WHERE integration_id = $1 AND silence_id = $2",
    )
    .bind(integration)
    .bind(silence_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Admin: expire một silence bất kỳ (kể cả tạo ngoài app).
pub async fn remove(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((integration, silence_id)): Path<(Uuid, String)>,
) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut conn = state.pool.acquire().await?;
    let target = target(&mut conn, integration).await?;
    let group: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT alert_group_id FROM am_silences WHERE integration_id = $1 AND silence_id = $2")
            .bind(integration)
            .bind(&silence_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(group) = group else {
        return Err(AppError::NotFound("Không tìm thấy silence.".to_owned()));
    };
    drop(conn);
    state
        .silences
        .expire(&target, &silence_id)
        .await
        .map_err(AppError::Upstream)?;

    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    mark_expired(&mut tx, integration, &silence_id).await?;
    if let Some(group) = group {
        crate::silences::release_group(&mut tx, group, Some(user.id), "unsilenced").await?;
    }
    let entry = Entry::user(&user, "silence.expire", "silence", &silence_id, &target.name)
        .changes(json!({ "integration": target.name, "alertGroupId": group }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertmanagerStatus {
    version: Option<String>,
    cluster: Option<String>,
    uptime: Option<String>,
}

/// Admin: thử gọi `GET /api/v2/status` của Alertmanager đã cấu hình.
pub async fn test(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<AlertmanagerStatus>> {
    user.require_admin()?;
    let mut conn = state.pool.acquire().await?;
    let target = target(&mut conn, id).await?;
    drop(conn);
    let status = state.silences.status(&target).await.map_err(AppError::Upstream)?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_owned);
    Ok(Json(AlertmanagerStatus {
        version: text(status.pointer("/versionInfo/version")),
        cluster: text(status.pointer("/cluster/status")),
        uptime: text(status.get("uptime")),
    }))
}
