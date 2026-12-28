//! Kênh gửi ra ngoài (Email / Webhook): GET/POST /api/channels, PATCH/DELETE /api/channels/{id},
//! POST /api/channels/{id}/test, POST /api/channels/{id}/retry-failed. Xem được khi đăng nhập; thêm / sửa / xoá / gửi
//! thử / gửi lại cần Admin. Log gửi của một nhóm: GET /api/alert-groups/{id}/deliveries.
//! Secret (HMAC webhook) chỉ nhận khi ghi, mã hoá lưu DB, không bao giờ trả ra.
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::channels::{self, crypto, send};
use crate::config::ChannelsConfig;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::routes::destinations::double_option;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use lettre::message::Mailbox;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDto {
    id: Uuid,
    name: String,
    /// `email` | `webhook`.
    kind: String,
    /// email: `{ to: [...] }`; webhook: `{ url }`.
    config: DbJson<Value>,
    /// Có secret HMAC (webhook). Giá trị không bao giờ trả ra.
    has_secret: bool,
    min_severity: String,
    enabled: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Tên các Route gửi tới kênh này.
    routes: Vec<String>,
    /// Số việc gửi đã thất bại và chưa được gửi lại.
    failed_deliveries: i64,
    /// Lỗi gần nhất của việc gửi thất bại.
    last_error: Option<String>,
}

const SELECT_CHANNEL: &str = "SELECT c.id, c.name, c.kind, c.config, (c.secret_enc IS NOT NULL) AS has_secret, \
     c.min_severity, c.enabled, c.created_at, c.updated_at, \
     COALESCE((SELECT array_agg(r.name ORDER BY r.is_default, r.position, r.name) FROM route_channels rc \
               JOIN routes r ON r.id = rc.route_id WHERE rc.channel_id = c.id), '{}') AS routes, \
     (SELECT COUNT(*) FROM channel_deliveries d WHERE d.channel_id = c.id AND d.status = 'failed') AS failed_deliveries, \
     (SELECT d.last_error FROM channel_deliveries d WHERE d.channel_id = c.id AND d.status = 'failed' \
       ORDER BY d.id DESC LIMIT 1) AS last_error \
     FROM notification_channels c";
// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.

/// Trường tính toán: không phải thay đổi của người dùng.
const AUDIT_IGNORED: [&str; 2] = ["routes", "failedDeliveries"];
const MAX_RECIPIENTS: usize = 10;
const MIN_SECRET_LEN: usize = 8;
const MAX_SECRET_LEN: usize = 500;

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<ChannelDto> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_CHANNEL} WHERE c.id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy kênh.".to_owned()))
}

pub async fn list(_user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<ChannelDto>>> {
    let items = sqlx::query_as(AssertSqlSafe(format!("{SELECT_CHANNEL} ORDER BY c.name")))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInput {
    name: Option<String>,
    kind: Option<String>,
    config: Option<Value>,
    /// Không gửi = giữ nguyên; `null` hoặc `""` = xoá secret; chuỗi = đặt secret mới (webhook).
    #[serde(default, deserialize_with = "double_option")]
    secret: Option<Option<String>>,
    min_severity: Option<String>,
    enabled: Option<bool>,
}

/// Danh sách địa chỉ email (hàm thuần): 1–10 địa chỉ hợp lệ, bỏ trùng.
pub fn validate_recipients(raw: &Value) -> Result<Vec<String>, String> {
    let items = raw
        .as_array()
        .ok_or_else(|| "Kênh email cần danh sách `to` (mảng địa chỉ).".to_owned())?;
    if items.is_empty() || items.len() > MAX_RECIPIENTS {
        return Err(format!("Kênh email gửi tới từ 1 đến {MAX_RECIPIENTS} địa chỉ."));
    }
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Địa chỉ email không hợp lệ.".to_owned())?;
        let mailbox: Mailbox = text
            .parse()
            .map_err(|_| format!("Địa chỉ email không hợp lệ: {text}"))?;
        let address = mailbox.email.to_string();
        if !out.contains(&address) {
            out.push(address);
        }
    }
    Ok(out)
}

/// URL webhook (hàm thuần): `https://` luôn được; `http://` chỉ khi `allow_http`.
pub fn validate_webhook_url(raw: &Value, allow_http: bool) -> Result<String, String> {
    let text = raw
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Kênh webhook cần URL.".to_owned())?;
    let url = reqwest::Url::parse(text).map_err(|_| "URL webhook không hợp lệ.".to_owned())?;
    match url.scheme() {
        "https" => {}
        "http" if allow_http => {}
        _ => {
            return Err("URL webhook phải là https:// (http:// chỉ khi Channels:AllowHttp=true).".to_owned());
        }
    }
    if url.host_str().is_none() {
        return Err("URL webhook thiếu tên máy chủ.".to_owned());
    }
    Ok(url.to_string())
}

/// Cấu hình đã kiểm theo loại kênh, dạng lưu trong DB.
fn build_config(kind: &str, raw: &Value, settings: &ChannelsConfig) -> AppResult<Value> {
    match kind {
        "email" => {
            let to = validate_recipients(raw.get("to").unwrap_or(&Value::Null)).map_err(AppError::BadRequest)?;
            Ok(json!({ "to": to }))
        }
        "webhook" => {
            let url = validate_webhook_url(raw.get("url").unwrap_or(&Value::Null), settings.allow_http)
                .map_err(AppError::BadRequest)?;
            Ok(json!({ "url": url }))
        }
        _ => Err(AppError::BadRequest("Loại kênh là email hoặc webhook.".to_owned())),
    }
}

fn validate_min_severity(level: String) -> AppResult<String> {
    match level.as_str() {
        "info" | "warning" | "critical" => Ok(level),
        _ => Err(AppError::BadRequest(
            "Mức tối thiểu là info, warning hoặc critical.".to_owned(),
        )),
    }
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest("Tên kênh từ 1 đến 100 ký tự.".to_owned()));
    }
    Ok(())
}

/// Mã hoá secret bằng `Channels:Secret`. Thiếu khoá thì báo rõ, không lưu secret trần.
fn seal(settings: &ChannelsConfig, secret: &str) -> AppResult<Vec<u8>> {
    let master = settings.secret.as_deref().ok_or_else(|| {
        AppError::BadRequest("Chưa cấu hình Channels__Secret trên backend nên không lưu được secret.".to_owned())
    })?;
    crypto::encrypt(&crypto::key_from(master), secret.as_bytes()).map_err(AppError::Internal)
}

fn validate_secret(kind: &str, secret: &str) -> AppResult<()> {
    if kind != "webhook" {
        return Err(AppError::BadRequest("Chỉ kênh webhook có secret.".to_owned()));
    }
    let len = secret.chars().count();
    if !(MIN_SECRET_LEN..=MAX_SECRET_LEN).contains(&len) {
        return Err(AppError::BadRequest(format!(
            "Secret từ {MIN_SECRET_LEN} đến {MAX_SECRET_LEN} ký tự."
        )));
    }
    Ok(())
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<ChannelInput>,
) -> AppResult<(StatusCode, Json<ChannelDto>)> {
    user.require_admin()?;
    let name = body.name.unwrap_or_default().trim().to_owned();
    validate_name(&name)?;
    let kind = body.kind.unwrap_or_default();
    let config = build_config(&kind, &body.config.unwrap_or(Value::Null), &state.channels)?;
    let min_severity = validate_min_severity(body.min_severity.unwrap_or_else(|| "info".to_owned()))?;
    let secret_blob = match body.secret.flatten().filter(|s| !s.is_empty()) {
        None => None,
        Some(secret) => {
            validate_secret(&kind, &secret)?;
            Some(seal(&state.channels, &secret)?)
        }
    };
    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO notification_channels (id, name, kind, config, secret_enc, min_severity, enabled) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(DbJson(&config))
    .bind(secret_blob.as_deref())
    .bind(&min_severity)
    .bind(body.enabled.unwrap_or(true))
    .execute(&mut *tx)
    .await?;
    let channel = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "channel.create", "channel", id, &channel.name).changes(audit::diff(
        None,
        Some(&audit::json_of(&channel)),
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(channel)))
}

pub async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ChannelInput>,
) -> AppResult<Json<ChannelDto>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let current = fetch_one(&mut tx, id).await?;
    let before = audit::json_of(&current);
    if body.kind.as_deref().is_some_and(|k| k != current.kind) {
        return Err(AppError::BadRequest("Không đổi loại kênh: tạo kênh mới.".to_owned()));
    }
    let name = body.name.map(|n| n.trim().to_owned()).unwrap_or(current.name.clone());
    validate_name(&name)?;
    let config = match body.config {
        Some(raw) => build_config(&current.kind, &raw, &state.channels)?,
        None => current.config.0.clone(),
    };
    let min_severity = validate_min_severity(body.min_severity.unwrap_or_else(|| current.min_severity.clone()))?;
    // None = giữ secret đã lưu; Some(None) = xoá; Some(Some) = đặt mới.
    let (secret_changed, secret_blob) = match body.secret {
        None => (false, None),
        Some(None) => (true, None),
        Some(Some(secret)) if secret.is_empty() => (true, None),
        Some(Some(secret)) => {
            validate_secret(&current.kind, &secret)?;
            (true, Some(seal(&state.channels, &secret)?))
        }
    };
    sqlx::query(
        "UPDATE notification_channels SET name = $2, config = $3, \
           secret_enc = CASE WHEN $4 THEN $5 ELSE secret_enc END, \
           min_severity = $6, enabled = $7, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(DbJson(&config))
    .bind(secret_changed)
    .bind(secret_blob.as_deref())
    .bind(&min_severity)
    .bind(body.enabled.unwrap_or(current.enabled))
    .execute(&mut *tx)
    .await?;
    let after = fetch_one(&mut tx, id).await?;
    let mut changes = audit::diff(Some(&before), Some(&audit::json_of(&after)), &AUDIT_IGNORED);
    if secret_changed {
        // Không ghi giá trị secret, chỉ ghi việc đã đổi.
        if let Some(map) = changes.as_object_mut() {
            map.insert("secretChanged".to_owned(), json!({ "to": true }));
        }
    }
    let entry = Entry::user(&user, "channel.update", "channel", id, &after.name).changes(changes);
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
            "Kênh đang được Route dùng: {}. Bỏ kênh khỏi các Route đó trước.",
            current.routes.join(", ")
        )));
    }
    sqlx::query("DELETE FROM notification_channels WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::user(&user, "channel.delete", "channel", id, &current.name).changes(audit::diff(
        Some(&audit::json_of(&current)),
        None,
        &AUDIT_IGNORED,
    ));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gửi một tin thử ngay tới kênh (kể cả kênh đang tắt). Trả lỗi gửi cho Admin thấy ngay.
pub async fn test(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    user.require_admin()?;
    let mut conn = state.pool.acquire().await?;
    let channel = fetch_one(&mut conn, id).await?;
    let secret_blob: Option<Vec<u8>> = sqlx::query_scalar("SELECT secret_enc FROM notification_channels WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    drop(conn);
    let group = send::GroupInfo {
        id: Uuid::nil(),
        number: 0,
        title: format!("Tin thử từ Alert Aggregation tới kênh {}", channel.name),
        status: "firing".to_owned(),
        severity: "info".to_owned(),
        firing_count: 0,
        route: None,
        owner: None,
    };
    let message = send::build(&group, "test", state.channels.public_url.as_deref(), Utc::now());
    let http = send::http_client()?;
    let result = send::to_channel(
        &state.channels,
        &http,
        &channel.kind,
        &channel.config.0,
        secret_blob.as_deref(),
        &message,
    )
    .await;
    if let Err(error) = result {
        return Err(AppError::BadRequest(format!("Gửi thử thất bại: {error}")));
    }
    let mut tx = state.pool.begin().await?;
    audit::record(
        &mut tx,
        &Entry::user(&user, "channel.test", "channel", id, &channel.name),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// Đưa mọi việc gửi thất bại của kênh về hàng đợi để thử lại ngay (sau khi Admin đã sửa cấu hình).
pub async fn retry_failed(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let channel = fetch_one(&mut tx, id).await?;
    let requeued = sqlx::query(
        "UPDATE channel_deliveries SET status = 'pending', attempts = 0, last_error = NULL, \
           next_attempt_at = now(), claimed_until = NULL \
         WHERE channel_id = $1 AND status = 'failed'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if requeued > 0 {
        channels::notify(&mut tx).await?;
    }
    let mut entry = Entry::user(&user, "channel.retry", "channel", id, &channel.name);
    entry.changes = json!({ "requeued": { "to": requeued } });
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "requeued": requeued })))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryDto {
    id: i64,
    channel: String,
    kind: String,
    event: String,
    status: String,
    attempts: i32,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    sent_at: Option<DateTime<Utc>>,
}

/// Log gửi ra kênh của một nhóm, cũ trước.
pub async fn group_deliveries(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Vec<DeliveryDto>>> {
    let items = sqlx::query_as(
        "SELECT d.id, c.name AS channel, c.kind, d.event, d.status, d.attempts, d.last_error, d.created_at, d.sent_at \
         FROM channel_deliveries d JOIN notification_channels c ON c.id = d.channel_id \
         WHERE d.alert_group_id = $1 ORDER BY d.id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipients_are_checked_and_deduplicated() {
        let ok = validate_recipients(&json!([
            "ops@example.com",
            " ops@example.com ",
            "Team <team@example.com>"
        ]));
        assert_eq!(ok.unwrap(), vec!["ops@example.com", "team@example.com"]);
        assert!(validate_recipients(&json!([])).is_err());
        assert!(validate_recipients(&json!(["khong-phai-email"])).is_err());
        assert!(validate_recipients(&json!("a@example.com")).is_err());
        let eleven: Vec<String> = (0..11).map(|i| format!("u{i}@example.com")).collect();
        assert!(validate_recipients(&json!(eleven)).unwrap_err().contains("từ 1 đến 10"));
    }

    #[test]
    fn webhook_url_needs_https_unless_allowed() {
        assert!(validate_webhook_url(&json!("https://hooks.example.com/aa"), false).is_ok());
        assert!(validate_webhook_url(&json!("http://hooks.example.com/aa"), false).is_err());
        assert!(validate_webhook_url(&json!("http://hooks.example.com/aa"), true).is_ok());
        assert!(validate_webhook_url(&json!("ftp://example.com"), true).is_err());
        assert!(validate_webhook_url(&json!("không phải url"), false).is_err());
        assert!(validate_webhook_url(&json!(""), false).is_err());
    }
}
