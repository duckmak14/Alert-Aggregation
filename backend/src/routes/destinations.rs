//! Destination (nơi nhận tin Telegram): GET/POST /api/destinations, PATCH/DELETE /api/destinations/{id},
//! POST /api/destinations/{id}/test. Xem được khi đăng nhập; thêm / sửa / xoá / gửi thử cần Admin. `minSeverity`: nhóm
//! dưới mức này không có tin gốc trên Destination (xem `messenger::mark_dirty`).
use crate::alertmanager::severity_rank;
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::messenger::{self, telegram::TgError};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DestinationDto {
    id: Uuid,
    name: String,
    chat_id: i64,
    message_thread_id: Option<i64>,
    enabled: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Tên các Route đang gửi về Destination này.
    routes: Vec<String>,
    /// Số tin đang bị chặn (lỗi 400/403) — Admin cần sửa rồi gửi thử.
    blocked_messages: i64,
    /// Ngưỡng bão: >= chừng này nhóm mới trong `storm_window_minutes` phút → nhóm mới tiếp theo gộp vào tin tóm tắt. 0 = tắt.
    storm_threshold: i32,
    storm_window_minutes: i32,
    /// Bão đang diễn ra: `{ id, startedAt, groupCount }`.
    active_storm: Option<DbJson<Value>>,
    /// Mức tối thiểu để nhóm có tin gốc: `info` (tất cả) | `warning` | `critical`.
    min_severity: String,
    /// Chỉ có trong trả lời PATCH: số nhóm đang mở được gửi bù tin gốc vì vừa hạ `minSeverity`.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    attached_groups: Option<u64>,
}

const SELECT_DESTINATION: &str = "SELECT d.id, d.name, d.chat_id, d.message_thread_id, d.enabled, d.created_at, \
     d.updated_at, \
     COALESCE((SELECT array_agg(r.name ORDER BY r.is_default, r.position, r.name) FROM routes r \
               JOIN route_destinations rd ON rd.route_id = r.id WHERE rd.destination_id = d.id), '{}') AS routes, \
     (SELECT COUNT(*) FROM group_messages m WHERE m.destination_id = d.id AND m.blocked) \
       + (SELECT COUNT(*) FROM storms s WHERE s.destination_id = d.id AND s.blocked AND NOT s.finished) AS blocked_messages, \
     d.storm_threshold, d.storm_window_minutes, \
     (SELECT json_build_object('id', s.id, 'startedAt', s.started_at, \
               'groupCount', (SELECT COUNT(*) FROM group_messages m WHERE m.storm_id = s.id)) \
      FROM storms s WHERE s.destination_id = d.id AND s.ended_at IS NULL) AS active_storm, \
     d.min_severity \
     FROM destinations d";
// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<DestinationDto> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_DESTINATION} WHERE d.id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Destination.".to_owned()))
}

/// Trường tính toán: không phải thay đổi của người dùng.
const AUDIT_IGNORED: [&str; 4] = ["routes", "blockedMessages", "activeStorm", "attachedGroups"];

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<DestinationDto>>> {
    let items = sqlx::query_as(AssertSqlSafe(format!("{SELECT_DESTINATION} ORDER BY d.name")))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(items))
}

/// Phân biệt "không gửi trường" (`None`) với "gửi null" (`Some(None)`) khi PATCH.
pub fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationInput {
    name: Option<String>,
    chat_id: Option<i64>,
    #[serde(default, deserialize_with = "double_option")]
    message_thread_id: Option<Option<i64>>,
    enabled: Option<bool>,
    storm_threshold: Option<i32>,
    storm_window_minutes: Option<i32>,
    min_severity: Option<String>,
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest("Tên Destination từ 1 đến 100 ký tự.".to_owned()));
    }
    Ok(())
}

fn validate_storm(threshold: i32, window: i32) -> AppResult<(i32, i32)> {
    if !(0..=1000).contains(&threshold) {
        return Err(AppError::BadRequest("Ngưỡng bão từ 0 (tắt) đến 1000 nhóm.".to_owned()));
    }
    if !(1..=60).contains(&window) {
        return Err(AppError::BadRequest("Cửa sổ đếm bão từ 1 đến 60 phút.".to_owned()));
    }
    Ok((threshold, window))
}

fn validate_min_severity(level: String) -> AppResult<String> {
    match level.as_str() {
        "info" | "warning" | "critical" => Ok(level),
        _ => Err(AppError::BadRequest(
            "Mức tối thiểu là info, warning hoặc critical.".to_owned(),
        )),
    }
}

fn validate_thread(thread: Option<i64>) -> AppResult<Option<i64>> {
    match thread {
        Some(t) if t <= 0 => Err(AppError::BadRequest("message_thread_id phải là số dương.".to_owned())),
        other => Ok(other),
    }
}

/// Mặc định của migration `storm_summary`.
const DEFAULT_STORM_THRESHOLD: i32 = 10;
const DEFAULT_STORM_WINDOW_MINUTES: i32 = 5;

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<DestinationInput>,
) -> AppResult<(StatusCode, Json<DestinationDto>)> {
    user.require_admin()?;
    let name = body.name.unwrap_or_default().trim().to_owned();
    validate_name(&name)?;
    let chat_id = body
        .chat_id
        .ok_or_else(|| AppError::BadRequest("Nhập chat_id.".to_owned()))?;
    let (threshold, window) = validate_storm(
        body.storm_threshold.unwrap_or(DEFAULT_STORM_THRESHOLD),
        body.storm_window_minutes.unwrap_or(DEFAULT_STORM_WINDOW_MINUTES),
    )?;
    let min_severity = validate_min_severity(body.min_severity.unwrap_or_else(|| "info".to_owned()))?;
    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO destinations (id, name, chat_id, message_thread_id, enabled, storm_threshold, storm_window_minutes, \
           min_severity) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&name)
    .bind(chat_id)
    .bind(validate_thread(body.message_thread_id.flatten())?)
    .bind(body.enabled.unwrap_or(true))
    .bind(threshold)
    .bind(window)
    .bind(&min_severity)
    .execute(&mut *tx)
    .await?;
    let destination = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "destination.create", "destination", id, &destination.name).changes(audit::diff(
        None,
        Some(&audit::json_of(&destination)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(destination)))
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<DestinationInput>,
) -> AppResult<Json<DestinationDto>> {
    user.require_admin()?;
    // Mọi đường sửa Destination đều qua groups::lock: đọc bản trước sau khi có lock là đủ nhất quán.
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let current = fetch_one(&mut tx, id).await?;
    let before = audit::json_of(&current);
    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name);
    validate_name(&name)?;
    let chat_id = body.chat_id.unwrap_or(current.chat_id);
    let thread = validate_thread(body.message_thread_id.unwrap_or(current.message_thread_id))?;
    let target_changed = chat_id != current.chat_id || thread != current.message_thread_id;
    let (threshold, window) = validate_storm(
        body.storm_threshold.unwrap_or(current.storm_threshold),
        body.storm_window_minutes.unwrap_or(current.storm_window_minutes),
    )?;
    let min_severity = validate_min_severity(body.min_severity.unwrap_or_else(|| current.min_severity.clone()))?;
    let lowered = severity_rank(&min_severity) < severity_rank(&current.min_severity);

    sqlx::query(
        "UPDATE destinations SET name = $2, chat_id = $3, message_thread_id = $4, enabled = $5, storm_threshold = $6, \
           storm_window_minutes = $7, min_severity = $8, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(chat_id)
    .bind(thread)
    .bind(body.enabled.unwrap_or(current.enabled))
    .bind(threshold)
    .bind(window)
    .bind(&min_severity)
    .execute(&mut *tx)
    .await?;
    if target_changed {
        // Sửa chat / topic sai: tin chưa gửi chuyển sang nơi mới, tin bị chặn được thử lại. Bão đang mở kết thúc:
        // nhóm mới sau đó tính lại từ đầu ở nơi mới.
        messenger::storm::end_for_destination(&mut tx, id).await?;
        messenger::release_destination(&mut tx, id).await?;
    }
    // Hạ ngưỡng: nhóm đang mở nay đủ mức được gửi bù tin gốc. Nâng ngưỡng: tin đã có giữ nguyên.
    let attached = if lowered {
        Some(messenger::attach_destination_groups(&mut tx, id).await?)
    } else {
        None
    };
    let mut after = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "destination.update", "destination", id, &after.name).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&after)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    after.attached_groups = attached;
    Ok(Json(after))
}

pub async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let current = fetch_one(&mut tx, id).await?;
    if !current.routes.is_empty() {
        return Err(AppError::Conflict(format!(
            "Destination đang được Route dùng: {}. Bỏ Destination khỏi các Route đó trước.",
            current.routes.join(", ")
        )));
    }
    sqlx::query("DELETE FROM destinations WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::user(&user, "destination.delete", "destination", id, &current.name).changes(audit::diff(
        Some(&audit::json_of(&current)),
        None,
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gửi tin thử ngay (kể cả khi `Telegram:Enabled=false`). Thành công thì mở lại các tin đang bị chặn.
pub async fn test(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    user.require_admin()?;
    let telegram = state
        .telegram
        .clone()
        .ok_or_else(|| AppError::BadRequest("Chưa cấu hình Telegram__BotToken trên backend.".to_owned()))?;
    let destination = fetch_one(&mut *state.pool.acquire().await?, id).await?;
    let text = format!(
        "✅ Tin thử từ Alert Aggregation tới Destination <b>{}</b>.",
        messenger::render::escape(&destination.name)
    );
    let message_id = telegram
        .send_message(destination.chat_id, destination.message_thread_id, &text, None, None)
        .await
        .map_err(|e| match e {
            TgError::RetryAfter(s) => AppError::BadRequest(format!("Telegram yêu cầu chờ {s} giây rồi thử lại.")),
            other => AppError::BadRequest(format!("Telegram báo lỗi: {other}")),
        })?;

    let mut tx = state.pool.begin().await?;
    groups::lock(&mut tx).await?;
    messenger::release_destination(&mut tx, id).await?;
    let entry = Entry::user(&user, "destination.test", "destination", id, &destination.name);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "messageId": message_id })))
}
