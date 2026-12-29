//! Destination (nơi nhận tin): GET/POST /api/destinations, PATCH/DELETE /api/destinations/{id},
//! POST /api/destinations/{id}/test, POST /api/destinations/{id}/retry-failed, POST /api/destinations/email-preview,
//! POST /api/destinations/webhook-preview. Log gửi theo sự kiện của một nhóm:
//! GET /api/alert-groups/{id}/deliveries. Xem được khi đăng nhập; thêm / sửa / xoá / gửi thử / gửi lại cần Admin.
//! Xem `design/plans/destination-kinds.md`.
//!
//! Loại (`kind`, không đổi sau khi tạo):
//! - `telegram`: tin sống (`messenger`), có `chatId` / `messageThreadId`, ngưỡng bão.
//! - `email` (`config.to`, mẫu thư riêng tuỳ chọn `config.template`), `webhook` (`config.url`, body JSON riêng tuỳ chọn
//!   `config.template`, secret HMAC tuỳ chọn), `msteams` (URL flow Workflows): gửi theo sự
//!   kiện (`channels`).
//!
//! `config` chỉ trả cho Admin. Secret HMAC và URL Teams mã hoá trong `secret_enc`, không bao giờ trả ra, không ghi Audit.
//! `minSeverity`: nhóm dưới mức này không gửi tới Destination.
use crate::alertmanager::severity_rank;
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::channels::template::{self, JsonTemplate, Template};
use crate::channels::{self, crypto, send};
use crate::config::ChannelsConfig;
use crate::error::{AppError, AppResult};
use crate::groups;
use crate::messenger::{self, telegram::TgError};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use lettre::message::Mailbox;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as DbJson;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};
use uuid::Uuid;

pub const KINDS: [&str; 4] = ["telegram", "email", "webhook", "msteams"];

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DestinationDto {
    id: Uuid,
    name: String,
    /// `telegram` | `email` | `webhook` | `msteams`.
    kind: String,
    /// Chỉ Telegram.
    chat_id: Option<i64>,
    message_thread_id: Option<i64>,
    /// Chỉ trả cho Admin (người dùng thường nhận `null`): email `{ to: [...], template? }`, webhook `{ url, template? }`, loại khác `{}`.
    config: Option<DbJson<Value>>,
    /// Có secret đã lưu: HMAC (webhook) hoặc URL flow (msteams). Giá trị không bao giờ trả ra.
    has_secret: bool,
    enabled: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Tên các Route đang gửi về Destination này.
    routes: Vec<String>,
    /// Số tin Telegram đang bị chặn (lỗi 400/403) — Admin cần sửa rồi gửi thử.
    blocked_messages: i64,
    /// Ngưỡng bão (chỉ Telegram): >= chừng này nhóm mới trong `storm_window_minutes` phút → nhóm mới tiếp theo gộp vào tin
    /// tóm tắt. 0 = tắt.
    storm_threshold: i32,
    storm_window_minutes: i32,
    /// Bão đang diễn ra: `{ id, startedAt, groupCount }`.
    active_storm: Option<DbJson<Value>>,
    /// Mức tối thiểu để nhóm được gửi tới: `info` (tất cả) | `warning` | `critical`.
    min_severity: String,
    /// Loại gửi theo sự kiện: số lần gửi thất bại chưa gửi lại, và lỗi gần nhất.
    failed_deliveries: i64,
    last_error: Option<String>,
    /// Chỉ có trong trả lời PATCH: số nhóm đang mở được gửi bù tin gốc vì vừa hạ `minSeverity`.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    attached_groups: Option<u64>,
}

const SELECT_DESTINATION: &str = "SELECT d.id, d.name, d.kind, d.chat_id, d.message_thread_id, d.config, \
     (d.secret_enc IS NOT NULL) AS has_secret, d.enabled, d.created_at, d.updated_at, \
     COALESCE((SELECT array_agg(r.name ORDER BY r.is_default, r.position, r.name) FROM routes r \
               JOIN route_destinations rd ON rd.route_id = r.id WHERE rd.destination_id = d.id), '{}') AS routes, \
     (SELECT COUNT(*) FROM group_messages m WHERE m.destination_id = d.id AND m.blocked) \
       + (SELECT COUNT(*) FROM storms s WHERE s.destination_id = d.id AND s.blocked AND NOT s.finished) AS blocked_messages, \
     d.storm_threshold, d.storm_window_minutes, \
     (SELECT json_build_object('id', s.id, 'startedAt', s.started_at, \
               'groupCount', (SELECT COUNT(*) FROM group_messages m WHERE m.storm_id = s.id)) \
      FROM storms s WHERE s.destination_id = d.id AND s.ended_at IS NULL) AS active_storm, \
     d.min_severity, \
     (SELECT COUNT(*) FROM channel_deliveries c WHERE c.destination_id = d.id AND c.status = 'failed') AS failed_deliveries, \
     (SELECT c.last_error FROM channel_deliveries c WHERE c.destination_id = d.id AND c.status = 'failed' \
       ORDER BY c.id DESC LIMIT 1) AS last_error \
     FROM destinations d";
// Chỉ ghép với hằng số và literal (tham số luôn đi qua `bind`), nên bọc `AssertSqlSafe` an toàn.

async fn fetch_one(conn: &mut PgConnection, id: Uuid) -> AppResult<DestinationDto> {
    sqlx::query_as(AssertSqlSafe(format!("{SELECT_DESTINATION} WHERE d.id = $1")))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::NotFound("Không tìm thấy Destination.".to_owned()))
}

/// Trường tính toán hoặc nhạy cảm: không ghi vào diff Audit. `config` (URL, địa chỉ email) chỉ ghi là "đã đổi".
const AUDIT_IGNORED: [&str; 7] = [
    "routes",
    "blockedMessages",
    "activeStorm",
    "attachedGroups",
    "config",
    "failedDeliveries",
    "lastError",
];

pub async fn list(user: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Vec<DestinationDto>>> {
    let mut items: Vec<DestinationDto> = sqlx::query_as(AssertSqlSafe(format!("{SELECT_DESTINATION} ORDER BY d.name")))
        .fetch_all(&state.pool)
        .await?;
    if user.require_admin().is_err() {
        for item in &mut items {
            item.config = None;
        }
    }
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
    /// Chỉ khi tạo; mặc định `telegram`. PATCH gửi loại khác loại đang có → 400.
    kind: Option<String>,
    chat_id: Option<i64>,
    #[serde(default, deserialize_with = "double_option")]
    message_thread_id: Option<Option<i64>>,
    enabled: Option<bool>,
    storm_threshold: Option<i32>,
    storm_window_minutes: Option<i32>,
    min_severity: Option<String>,
    /// email: `{ to: [...], template? }`; webhook: `{ url, template? }`; msteams: `{ url }` (URL được mã hoá, không lưu trong
    /// `config`). `template` = `{ subject, body }` (email) / `{ body }` (webhook): không gửi = giữ mẫu cũ, `null` = về mẫu mặc định.
    /// Không gửi = giữ nguyên.
    config: Option<Value>,
    /// Chỉ webhook. Không gửi = giữ nguyên; `null` hoặc `""` = xoá; chuỗi = đặt secret mới.
    #[serde(default, deserialize_with = "double_option")]
    secret: Option<Option<String>>,
}

const MAX_RECIPIENTS: usize = 10;
const MIN_SECRET_LEN: usize = 8;
const MAX_SECRET_LEN: usize = 500;
/// Mặc định của migration `storm_summary`.
const DEFAULT_STORM_THRESHOLD: i32 = 10;
const DEFAULT_STORM_WINDOW_MINUTES: i32 = 5;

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

/// Danh sách địa chỉ email (hàm thuần): 1–10 địa chỉ hợp lệ, bỏ trùng.
pub fn validate_recipients(raw: &Value) -> Result<Vec<String>, String> {
    let items = raw
        .as_array()
        .ok_or_else(|| "Destination email cần danh sách `to` (mảng địa chỉ).".to_owned())?;
    if items.is_empty() || items.len() > MAX_RECIPIENTS {
        return Err(format!("Destination email gửi tới từ 1 đến {MAX_RECIPIENTS} địa chỉ."));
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

/// URL gửi tới (hàm thuần, webhook và MS Teams): `https://` luôn được; `http://` chỉ khi `allow_http`.
pub fn validate_webhook_url(raw: &Value, allow_http: bool) -> Result<String, String> {
    let text = raw
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Nhập URL.".to_owned())?;
    let url = reqwest::Url::parse(text).map_err(|_| "URL không hợp lệ.".to_owned())?;
    match url.scheme() {
        "https" => {}
        "http" if allow_http => {}
        _ => {
            return Err("URL phải là https:// (http:// chỉ khi Channels:AllowHttp=true).".to_owned());
        }
    }
    if url.host_str().is_none() {
        return Err("URL thiếu tên máy chủ.".to_owned());
    }
    Ok(url.to_string())
}

/// Mã hoá bằng `Channels:Secret`. Thiếu khoá thì báo rõ, không lưu bản rõ.
fn seal(settings: &ChannelsConfig, secret: &str) -> AppResult<Vec<u8>> {
    let master = settings.secret.as_deref().ok_or_else(|| {
        AppError::BadRequest(
            "Chưa cấu hình Channels__Secret trên backend nên không lưu được secret / URL Teams.".to_owned(),
        )
    })?;
    crypto::encrypt(&crypto::key_from(master), secret.as_bytes()).map_err(AppError::Internal)
}

fn validate_secret(secret: &str) -> AppResult<()> {
    let len = secret.chars().count();
    if !(MIN_SECRET_LEN..=MAX_SECRET_LEN).contains(&len) {
        return Err(AppError::BadRequest(format!(
            "Secret từ {MIN_SECRET_LEN} đến {MAX_SECRET_LEN} ký tự."
        )));
    }
    Ok(())
}

/// Thay đổi `secret_enc`.
enum SecretChange {
    Keep,
    Clear,
    Set(Vec<u8>),
}

/// Phần theo loại của một Destination, đã kiểm, dạng ghi DB.
struct Target {
    chat_id: Option<i64>,
    thread: Option<i64>,
    config: Value,
    secret: SecretChange,
    /// `config` hoặc secret có đổi (ghi Audit "đã đổi", không ghi giá trị).
    config_changed: bool,
}

/// Ghép mẫu riêng vào `config`: không gửi `template` = giữ mẫu đang có, `null` = về mặc định.
fn with_template(
    mut config: Value,
    raw: Option<&Value>,
    current: Option<&Value>,
    check: impl Fn(&Value) -> Result<Value, String>,
) -> AppResult<Value> {
    let template = match raw.and_then(|r| r.get("template")) {
        None => current.and_then(|c| c.get("template")).cloned(),
        Some(Value::Null) => None,
        Some(t) => Some(check(t).map_err(AppError::BadRequest)?),
    };
    if let Some(template) = template.filter(|t| !t.is_null()) {
        config["template"] = template;
    }
    Ok(config)
}

/// Kiểm phần theo loại của yêu cầu. `current`: Destination đang có (PATCH), `None` khi tạo.
fn resolve_target(
    kind: &str,
    body: &DestinationInput,
    current: Option<&DestinationDto>,
    settings: &ChannelsConfig,
) -> AppResult<Target> {
    let current_config = current.and_then(|c| c.config.as_ref()).map(|c| c.0.clone());
    if kind == "telegram" {
        if body.config.is_some() || body.secret.is_some() {
            return Err(AppError::BadRequest(
                "Destination Telegram không có config / secret.".to_owned(),
            ));
        }
        let chat_id = body
            .chat_id
            .or(current.and_then(|c| c.chat_id))
            .ok_or_else(|| AppError::BadRequest("Nhập chat_id.".to_owned()))?;
        let thread = validate_thread(
            body.message_thread_id
                .unwrap_or(current.and_then(|c| c.message_thread_id)),
        )?;
        return Ok(Target {
            chat_id: Some(chat_id),
            thread,
            config: json!({}),
            secret: SecretChange::Keep,
            config_changed: false,
        });
    }
    if body.chat_id.is_some() || body.message_thread_id.is_some_and(|t| t.is_some()) {
        return Err(AppError::BadRequest(
            "Chỉ Destination Telegram có chat_id / topic.".to_owned(),
        ));
    }
    if kind != "webhook" && body.secret.is_some() {
        return Err(AppError::BadRequest("Chỉ Destination Webhook có secret.".to_owned()));
    }
    let raw = body.config.as_ref();
    let field = |name: &str| raw.and_then(|r| r.get(name)).cloned().unwrap_or(Value::Null);
    let (config, mut secret) = match (kind, raw) {
        (_, None) => match &current_config {
            Some(config) => (config.clone(), SecretChange::Keep),
            None => {
                return Err(AppError::BadRequest(match kind {
                    "email" => "Nhập danh sách địa chỉ email.".to_owned(),
                    "msteams" => "Nhập URL flow Teams.".to_owned(),
                    _ => "Nhập URL webhook.".to_owned(),
                }))
            }
        },
        ("email", Some(_)) => {
            let to = validate_recipients(&field("to")).map_err(AppError::BadRequest)?;
            let config = with_template(json!({ "to": to }), raw, current_config.as_ref(), |t| {
                Template::from_value(t).map(|t| json!(t))
            })?;
            (config, SecretChange::Keep)
        }
        ("webhook", Some(_)) => {
            let url = validate_webhook_url(&field("url"), settings.allow_http).map_err(AppError::BadRequest)?;
            let config = with_template(json!({ "url": url }), raw, current_config.as_ref(), |t| {
                JsonTemplate::from_value(t).map(|t| json!(t))
            })?;
            (config, SecretChange::Keep)
        }
        // URL flow Teams là bí mật (ai có URL là post được vào channel): chỉ lưu bản mã hoá.
        (_, Some(_)) => {
            let url = validate_webhook_url(&field("url"), settings.allow_http).map_err(AppError::BadRequest)?;
            (json!({}), SecretChange::Set(seal(settings, &url)?))
        }
    };
    if kind == "webhook" {
        secret = match &body.secret {
            None => SecretChange::Keep,
            Some(None) => SecretChange::Clear,
            Some(Some(s)) if s.is_empty() => SecretChange::Clear,
            Some(Some(s)) => {
                validate_secret(s)?;
                SecretChange::Set(seal(settings, s)?)
            }
        };
    }
    let config_changed = current_config.as_ref() != Some(&config) || !matches!(secret, SecretChange::Keep);
    Ok(Target {
        chat_id: None,
        thread: None,
        config,
        secret,
        config_changed,
    })
}

/// Diff Audit, kèm dấu "đã đổi cấu hình" khi `config` / secret đổi (không ghi giá trị).
fn audit_changes(before: Option<&Value>, after: Option<&Value>, config_changed: bool) -> Value {
    let mut changes = audit::diff(before, after, &AUDIT_IGNORED);
    if config_changed && let Some(map) = changes.as_object_mut() {
        map.insert("configChanged".to_owned(), json!({ "to": true }));
    }
    changes
}

pub async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<DestinationInput>,
) -> AppResult<(StatusCode, Json<DestinationDto>)> {
    user.require_admin()?;
    let name = body.name.clone().unwrap_or_default().trim().to_owned();
    validate_name(&name)?;
    let kind = body.kind.clone().unwrap_or_else(|| "telegram".to_owned());
    if !KINDS.contains(&kind.as_str()) {
        return Err(AppError::BadRequest(
            "Loại Destination là telegram, email, webhook hoặc msteams.".to_owned(),
        ));
    }
    let target = resolve_target(&kind, &body, None, &state.channels)?;
    let (threshold, window) = validate_storm(
        body.storm_threshold.unwrap_or(DEFAULT_STORM_THRESHOLD),
        body.storm_window_minutes.unwrap_or(DEFAULT_STORM_WINDOW_MINUTES),
    )?;
    let min_severity = validate_min_severity(body.min_severity.clone().unwrap_or_else(|| "info".to_owned()))?;
    let secret_blob = match &target.secret {
        SecretChange::Set(blob) => Some(blob.as_slice()),
        SecretChange::Keep | SecretChange::Clear => None,
    };
    let id = Uuid::new_v4();
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "INSERT INTO destinations (id, name, kind, chat_id, message_thread_id, config, secret_enc, enabled, \
           storm_threshold, storm_window_minutes, min_severity) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(&name)
    .bind(&kind)
    .bind(target.chat_id)
    .bind(target.thread)
    .bind(DbJson(&target.config))
    .bind(secret_blob)
    .bind(body.enabled.unwrap_or(true))
    .bind(threshold)
    .bind(window)
    .bind(&min_severity)
    .execute(&mut *tx)
    .await?;
    let destination = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "destination.create", "destination", id, &destination.name).changes(audit_changes(
        None,
        Some(&audit::json_of(&destination)),
        target.config_changed,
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
    if body.kind.as_deref().is_some_and(|k| k != current.kind) {
        return Err(AppError::BadRequest(
            "Không đổi loại Destination: tạo Destination mới.".to_owned(),
        ));
    }
    let before = audit::json_of(&current);
    let name = body
        .name
        .as_ref()
        .map(|n| n.trim().to_owned())
        .unwrap_or_else(|| current.name.clone());
    validate_name(&name)?;
    let telegram = current.kind == "telegram";
    let target = resolve_target(&current.kind, &body, Some(&current), &state.channels)?;
    let target_changed = telegram && (target.chat_id != current.chat_id || target.thread != current.message_thread_id);
    let (threshold, window) = validate_storm(
        body.storm_threshold.unwrap_or(current.storm_threshold),
        body.storm_window_minutes.unwrap_or(current.storm_window_minutes),
    )?;
    let min_severity = validate_min_severity(
        body.min_severity
            .clone()
            .unwrap_or_else(|| current.min_severity.clone()),
    )?;
    let lowered = telegram && severity_rank(&min_severity) < severity_rank(&current.min_severity);
    let (secret_changed, secret_blob) = match &target.secret {
        SecretChange::Keep => (false, None),
        SecretChange::Clear => (true, None),
        SecretChange::Set(blob) => (true, Some(blob.as_slice())),
    };

    sqlx::query(
        "UPDATE destinations SET name = $2, chat_id = $3, message_thread_id = $4, enabled = $5, storm_threshold = $6, \
           storm_window_minutes = $7, min_severity = $8, config = $9, \
           secret_enc = CASE WHEN $10 THEN $11 ELSE secret_enc END, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(target.chat_id)
    .bind(target.thread)
    .bind(body.enabled.unwrap_or(current.enabled))
    .bind(threshold)
    .bind(window)
    .bind(&min_severity)
    .bind(DbJson(&target.config))
    .bind(secret_changed)
    .bind(secret_blob)
    .execute(&mut *tx)
    .await?;
    if target_changed {
        // Sửa chat / topic sai: tin chưa gửi chuyển sang nơi mới, tin bị chặn được thử lại. Bão đang mở kết thúc:
        // nhóm mới sau đó tính lại từ đầu ở nơi mới.
        messenger::storm::end_for_destination(&mut tx, id).await?;
        messenger::release_destination(&mut tx, id).await?;
    }
    // Hạ ngưỡng (Telegram): nhóm đang mở nay đủ mức được gửi bù tin gốc. Nâng ngưỡng: tin đã có giữ nguyên.
    // Loại gửi theo sự kiện không gửi bù.
    let attached = if lowered {
        Some(messenger::attach_destination_groups(&mut tx, id).await?)
    } else {
        None
    };
    let mut after = fetch_one(&mut tx, id).await?;
    let entry = Entry::user(&user, "destination.update", "destination", id, &after.name).changes(audit_changes(
        Some(&before),
        Some(&audit::json_of(&after)),
        target.config_changed,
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

/// Gửi tin thử ngay, kể cả Destination đang tắt (và khi `Telegram:Enabled=false`). Telegram: thành công thì mở lại các
/// tin đang bị chặn. Lỗi gửi trả ra cho Admin thấy ngay.
pub async fn test(user: CurrentUser, State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    user.require_admin()?;
    let mut conn = state.pool.acquire().await?;
    let destination = fetch_one(&mut conn, id).await?;
    let secret_blob: Option<Vec<u8>> = sqlx::query_scalar("SELECT secret_enc FROM destinations WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    drop(conn);

    let result = if destination.kind == "telegram" {
        let telegram = state
            .telegram
            .clone()
            .ok_or_else(|| AppError::BadRequest("Chưa cấu hình Telegram__BotToken trên backend.".to_owned()))?;
        let text = format!(
            "✅ Tin thử từ Alert Aggregation tới Destination <b>{}</b>.",
            messenger::render::escape(&destination.name)
        );
        let chat_id = destination.chat_id.unwrap_or_default();
        let message_id = telegram
            .send_message(chat_id, destination.message_thread_id, &text, None, None)
            .await
            .map_err(|e| match e {
                TgError::RetryAfter(s) => AppError::BadRequest(format!("Telegram yêu cầu chờ {s} giây rồi thử lại.")),
                other => AppError::BadRequest(format!("Telegram báo lỗi: {other}")),
            })?;
        json!({ "messageId": message_id })
    } else {
        let group = send::GroupInfo {
            id: Uuid::nil(),
            number: 0,
            title: format!("Tin thử từ Alert Aggregation tới Destination {}", destination.name),
            status: "firing".to_owned(),
            severity: "info".to_owned(),
            firing_count: 0,
            route: None,
            owner: None,
        };
        let (public_url, now) = (state.channels.public_url.as_deref(), Utc::now());
        let mut message = send::build(&group, "test", public_url, now);
        let config = destination.config.as_ref().map(|c| c.0.clone()).unwrap_or_default();
        // Có mẫu riêng: dùng mẫu với dữ liệu mẫu. Đánh dấu để không nhầm với sự cố thật: tiêu đề thư có `[Tin thử]`,
        // webhook có `event` = tin thử, `event_code` = test.
        if let Some(raw) = send::custom_template(&destination.kind, &config) {
            let event = if destination.kind == "email" { "opened" } else { "test" };
            let vars = sample_vars(event, public_url, now);
            send::apply_template(&mut message, &destination.kind, raw, &vars).map_err(AppError::BadRequest)?;
            message.subject = format!("[Tin thử] {}", message.subject);
        }
        send::to_channel(
            &state.channels,
            &send::http_client()?,
            &destination.kind,
            &config,
            secret_blob.as_deref(),
            &message,
        )
        .await
        .map_err(|error| AppError::BadRequest(format!("Gửi thử thất bại: {error}")))?;
        json!({ "ok": true })
    };

    let mut tx = state.pool.begin().await?;
    if destination.kind == "telegram" {
        groups::lock(&mut tx).await?;
        messenger::release_destination(&mut tx, id).await?;
    }
    let entry = Entry::user(&user, "destination.test", "destination", id, &destination.name);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(result))
}

fn sample_vars(event: &str, public_url: Option<&str>, now: DateTime<Utc>) -> template::Vars {
    let (group, details) = template::sample(event, now);
    let url = send::group_url(&group, public_url);
    template::vars(&group, &details, event, url.as_deref(), now)
}

fn check_preview_event(event: &str) -> AppResult<()> {
    if ["opened", "severity_raised", "resolved"].contains(&event) {
        return Ok(());
    }
    Err(AppError::BadRequest(
        "event phải là opened, severity_raised hoặc resolved.".to_owned(),
    ))
}

#[derive(Deserialize)]
pub struct EmailPreviewInput {
    subject: String,
    body: String,
    /// `opened` | `severity_raised` | `resolved`.
    event: String,
}

/// Dựng thử mẫu email bằng dữ liệu mẫu, không gửi thư, không lưu. Cùng hàm dựng với lúc gửi thật.
pub async fn email_preview(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<EmailPreviewInput>,
) -> AppResult<Json<Value>> {
    user.require_admin()?;
    check_preview_event(&body.event)?;
    let vars = sample_vars(&body.event, state.channels.public_url.as_deref(), Utc::now());
    let (subject, text, html) = Template::checked(&body.subject, &body.body)
        .and_then(|t| t.render(&vars))
        .map_err(AppError::BadRequest)?;
    Ok(Json(json!({ "subject": subject, "text": text, "html": html })))
}

#[derive(Deserialize)]
pub struct WebhookPreviewInput {
    /// Body tự soạn; `null` / không gửi = body mặc định.
    body: Option<String>,
    /// `opened` | `severity_raised` | `resolved`.
    event: String,
}

/// JSON webhook sẽ gửi, dựng bằng dữ liệu mẫu; không gọi URL nào.
pub async fn webhook_preview(
    user: CurrentUser,
    State(state): State<AppState>,
    Json(input): Json<WebhookPreviewInput>,
) -> AppResult<Json<Value>> {
    user.require_admin()?;
    check_preview_event(&input.event)?;
    let (public_url, now) = (state.channels.public_url.as_deref(), Utc::now());
    let body = match &input.body {
        Some(body) => JsonTemplate::checked(body)
            .and_then(|t| t.render(&sample_vars(&input.event, public_url, now)))
            .map_err(AppError::BadRequest)?,
        None => send::build(&template::sample(&input.event, now).0, &input.event, public_url, now).json,
    };
    Ok(Json(json!({ "body": body })))
}

/// Đưa mọi lần gửi thất bại của Destination (loại gửi theo sự kiện) về hàng đợi để thử lại ngay, sau khi Admin đã sửa
/// cấu hình.
pub async fn retry_failed(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    user.require_admin()?;
    let mut tx = state.pool.begin().await?;
    let destination = fetch_one(&mut tx, id).await?;
    let requeued = sqlx::query(
        "UPDATE channel_deliveries SET status = 'pending', attempts = 0, last_error = NULL, \
           next_attempt_at = now(), claimed_until = NULL \
         WHERE destination_id = $1 AND status = 'failed'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if requeued > 0 {
        channels::notify(&mut tx).await?;
    }
    let mut entry = Entry::user(&user, "destination.retry", "destination", id, &destination.name);
    entry.changes = json!({ "requeued": { "to": requeued } });
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "requeued": requeued })))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryDto {
    id: i64,
    destination_id: Uuid,
    destination: String,
    kind: String,
    event: String,
    status: String,
    attempts: i32,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    sent_at: Option<DateTime<Utc>>,
}

/// Log gửi theo sự kiện (Email / Webhook / MS Teams) của một nhóm, cũ trước.
pub async fn group_deliveries(
    _user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Vec<DeliveryDto>>> {
    let items = sqlx::query_as(
        "SELECT c.id, d.id AS destination_id, d.name AS destination, d.kind, c.event, c.status, c.attempts, \
           c.last_error, c.created_at, c.sent_at \
         FROM channel_deliveries c JOIN destinations d ON d.id = c.destination_id \
         WHERE c.alert_group_id = $1 ORDER BY c.id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(items))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with(secret: Option<&str>) -> ChannelsConfig {
        ChannelsConfig {
            secret: secret.map(str::to_owned),
            smtp: None,
            public_url: None,
            rate_per_minute: 30,
            allow_http: false,
        }
    }

    fn settings() -> ChannelsConfig {
        settings_with(Some("khoa-thu-cho-unit-test"))
    }

    fn input(value: Value) -> DestinationInput {
        serde_json::from_value(value).unwrap()
    }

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

    #[test]
    fn telegram_needs_chat_and_rejects_config() {
        let s = settings();
        let t = resolve_target(
            "telegram",
            &input(json!({ "chatId": -100, "messageThreadId": 7 })),
            None,
            &s,
        )
        .unwrap();
        assert_eq!((t.chat_id, t.thread), (Some(-100), Some(7)));
        assert!(resolve_target("telegram", &input(json!({})), None, &s).is_err());
        let with_config = input(json!({ "chatId": -1, "config": { "url": "https://x.example" } }));
        assert!(resolve_target("telegram", &with_config, None, &s).is_err());
    }

    #[test]
    fn event_kinds_validate_config_and_secret() {
        let s = settings();
        let email = resolve_target(
            "email",
            &input(json!({ "config": { "to": ["a@example.com"] } })),
            None,
            &s,
        )
        .unwrap();
        assert_eq!(email.config, json!({ "to": ["a@example.com"] }));
        assert!(email.chat_id.is_none());
        // Thiếu cấu hình khi tạo, chat_id ở loại khác Telegram, secret ở email → 400.
        assert!(resolve_target("email", &input(json!({})), None, &s).is_err());
        assert!(resolve_target(
            "webhook",
            &input(json!({ "chatId": 1, "config": { "url": "https://h.example" } })),
            None,
            &s
        )
        .is_err());
        assert!(resolve_target(
            "email",
            &input(json!({ "config": { "to": ["a@example.com"] }, "secret": "12345678" })),
            None,
            &s
        )
        .is_err());
        let hook = resolve_target(
            "webhook",
            &input(json!({ "config": { "url": "https://h.example/x" }, "secret": "12345678" })),
            None,
            &s,
        )
        .unwrap();
        assert!(matches!(hook.secret, SecretChange::Set(_)));
        assert!(resolve_target(
            "webhook",
            &input(json!({ "config": { "url": "https://h.example" }, "secret": "ngan" })),
            None,
            &s
        )
        .is_err());
    }

    #[test]
    fn teams_url_is_sealed_not_stored_in_config() {
        let s = settings();
        let url = "https://prod.example.logic.azure.com/workflows/abc?sig=bi-mat";
        let t = resolve_target("msteams", &input(json!({ "config": { "url": url } })), None, &s).unwrap();
        assert_eq!(t.config, json!({}));
        let SecretChange::Set(blob) = t.secret else {
            panic!("URL Teams phải được mã hoá");
        };
        assert!(!String::from_utf8_lossy(&blob).contains("bi-mat"));
        let plain = crypto::decrypt(&crypto::key_from("khoa-thu-cho-unit-test"), &blob).unwrap();
        assert_eq!(String::from_utf8(plain).unwrap(), url);
        // Không có Channels:Secret thì không lưu được.
        let none = settings_with(None);
        assert!(resolve_target("msteams", &input(json!({ "config": { "url": url } })), None, &none).is_err());
    }
}
