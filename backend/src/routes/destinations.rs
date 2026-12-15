//! Destination (nơi nhận tin Telegram): GET/POST /api/destinations, PATCH/DELETE /api/destinations/{id},
//! POST /api/destinations/{id}/test. Xem được khi đăng nhập; thêm / sửa / xoá / gửi thử cần Admin.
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
}

const SELECT_DESTINATION: &str = "SELECT d.id, d.name, d.chat_id, d.message_thread_id, d.enabled, d.created_at, \
     d.updated_at, \
     COALESCE((SELECT array_agg(r.name ORDER BY r.is_default, r.position, r.name) FROM routes r \
               WHERE r.destination_id = d.id), '{}') AS routes, \
     (SELECT COUNT(*) FROM group_messages m WHERE m.destination_id = d.id AND m.blocked) AS blocked_messages \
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
const AUDIT_IGNORED: [&str; 2] = ["routes", "blockedMessages"];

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
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest("Tên Destination từ 1 đến 100 ký tự.".to_owned()));
    }
    Ok(())
}

fn validate_thread(thread: Option<i64>) -> AppResult<Option<i64>> {
    match thread {
        Some(t) if t <= 0 => Err(AppError::BadRequest("message_thread_id phải là số dương.".to_owned())),
        other => Ok(other),
    }
}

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
    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    sqlx::query("INSERT INTO destinations (id, name, chat_id, message_thread_id, enabled) VALUES ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(&name)
        .bind(chat_id)
        .bind(validate_thread(body.message_thread_id.flatten())?)
        .bind(body.enabled.unwrap_or(true))
        .execute(&mut *tx)
        .await?;
    let destination = fetch_one(&mut tx, id).await?;
    let entry = Entry::web(user.id, "destination.create", "destination", id, &destination.name).changes(audit::diff(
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

    sqlx::query(
        "UPDATE destinations SET name = $2, chat_id = $3, message_thread_id = $4, enabled = $5, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(chat_id)
    .bind(thread)
    .bind(body.enabled.unwrap_or(current.enabled))
    .execute(&mut *tx)
    .await?;
    if target_changed {
        // Sửa chat / topic sai: tin chưa gửi chuyển sang nơi mới, tin bị chặn được thử lại.
        messenger::release_destination(&mut tx, id).await?;
    }
    let after = fetch_one(&mut tx, id).await?;
    let entry = Entry::web(user.id, "destination.update", "destination", id, &after.name).changes(audit::diff(
        Some(&before),
        Some(&audit::json_of(&after)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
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
    let entry = Entry::web(user.id, "destination.delete", "destination", id, &current.name).changes(audit::diff(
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
    let entry = Entry::web(user.id, "destination.test", "destination", id, &destination.name);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "messageId": message_id })))
}
