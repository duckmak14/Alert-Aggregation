//! Nhận thao tác từ Telegram bằng long polling `getUpdates` (giai đoạn 3 "Act"): bấm nút dưới tin gốc và `/link <mã>`;
//! L3: nút `🚨 Incident`, nút Tham gia trên tin riêng, lệnh `/update` trong group.
//!
//! Chỉ **một** replica poll: giữ advisory lock cấp session (`POLL_LOCK`, khác `groups::lock`) trên một kết nối riêng;
//! replica khác thử lại định kỳ và thay thế khi kết nối đó mất. Offset lưu trong `telegram_poll_state`.
//! Lệnh vào Alert Group đi qua `groups::execute` (có `groups::lock`) như API web; tin gốc được sửa qua dispatcher.
use super::actions::{self, Callback, Menu};
use super::commands::{self, UpdateCommand};
use super::render::escape;
use super::telegram::{Telegram, TgError};
use crate::audit::{self, Entry};
use crate::auth::{hash_token, CurrentUser};
use crate::error::AppError;
use crate::groups::{self, Command};
use crate::incidents;
use crate::routes::incidents as incident_api;
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::Value;
use sqlx::{Connection, PgPool};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

const POLL_LOCK: i64 = 0x0A1E_7E1E;
/// Long polling: Telegram giữ request tối đa chừng này giây khi chưa có update.
const WAIT_SECONDS: u64 = 25;
const RETRY: Duration = Duration::from_secs(5);
const LOCK_RETRY: Duration = Duration::from_secs(15);
const NOT_LINKED: &str = "Tài khoản Telegram của bạn chưa liên kết. Trên web: menu tài khoản → Liên kết Telegram.";
const STALE: &str = "Nút này không còn hiệu lực.";
const DISABLED: &str = "Tài khoản đã bị khoá.";

pub struct Poller {
    pub pool: PgPool,
    pub telegram: Arc<Telegram>,
}

pub fn spawn(poller: Poller) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = run(&poller).await {
                tracing::error!(error = format!("{error:#}"), "poller Telegram dừng, chạy lại sau 5 s");
            }
            tokio::time::sleep(RETRY).await;
        }
    });
}

async fn run(p: &Poller) -> anyhow::Result<()> {
    // Kết nối riêng, tách khỏi pool: drop là đóng hẳn, Postgres nhả lock session (không trả lock về pool).
    let mut lock_conn = p.pool.acquire().await?.detach();
    loop {
        let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(POLL_LOCK)
            .fetch_one(&mut lock_conn)
            .await?;
        if got {
            break;
        }
        tokio::time::sleep(LOCK_RETRY).await;
    }
    tracing::info!("đang nhận thao tác Telegram (getUpdates)");
    // Lệnh `/update@bot` gửi cho bot khác thì bỏ qua; không lấy được username thì nhận mọi `/update@…`.
    let bot = p.telegram.bot_username().await.ok();

    loop {
        // Mất kết nối giữ lock thì dừng, để không có hai replica cùng poll.
        lock_conn.ping().await?;
        let offset: i64 = sqlx::query_scalar("SELECT update_offset FROM telegram_poll_state")
            .fetch_one(&p.pool)
            .await?;
        let updates = match p.telegram.get_updates(offset, WAIT_SECONDS).await {
            Ok(updates) => updates,
            Err(TgError::RetryAfter(s)) => {
                tokio::time::sleep(Duration::from_secs(s)).await;
                continue;
            }
            Err(error) => {
                tracing::warn!(error = %error, "getUpdates lỗi");
                tokio::time::sleep(RETRY).await;
                continue;
            }
        };
        for update in updates {
            let Some(update_id) = update.get("update_id").and_then(Value::as_i64) else {
                continue;
            };
            if let Err(error) = handle(p, &update, bot.as_deref()).await {
                tracing::warn!(update_id, error = format!("{error:#}"), "xử lý update Telegram lỗi");
            }
            // Xử lý xong (hay lỗi) đều bỏ qua update này: lệnh lặp lại không đáng bằng việc kẹt mãi một update.
            sqlx::query("UPDATE telegram_poll_state SET update_offset = $1")
                .bind(update_id + 1)
                .execute(&p.pool)
                .await?;
        }
    }
}

async fn handle(p: &Poller, update: &Value, bot: Option<&str>) -> anyhow::Result<()> {
    if let Some(cq) = update.get("callback_query") {
        return handle_callback(p, cq).await;
    }
    if let Some(message) = update.get("message") {
        return handle_message(p, message, bot).await;
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Liên kết tài khoản: nhắn riêng `/link <mã>` cho bot.

/// Mã liên kết: 8 ký tự, bỏ các ký tự dễ nhầm (0/O, 1/I/L).
pub fn new_link_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    Uuid::new_v4()
        .as_bytes()
        .iter()
        .take(8)
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

pub fn hash_link_code(code: &str) -> String {
    hash_token(&code.trim().to_uppercase())
}

async fn handle_message(p: &Poller, message: &Value, bot: Option<&str>) -> anyhow::Result<()> {
    // Trong group chỉ nhận `/update` (L3); chat riêng nhận `/link`.
    match message.pointer("/chat/type").and_then(Value::as_str) {
        Some("group" | "supergroup") => return handle_group_command(p, message, bot).await,
        Some("private") => {}
        _ => return Ok(()),
    }
    let (Some(chat_id), Some(from_id)) = (
        message.pointer("/chat/id").and_then(Value::as_i64),
        message.pointer("/from/id").and_then(Value::as_i64),
    ) else {
        return Ok(());
    };
    let text = message.get("text").and_then(Value::as_str).unwrap_or("").trim();
    let reply = match text.strip_prefix("/link") {
        Some(code) if !code.trim().is_empty() => link(&p.pool, from_id, code).await?,
        _ => "Để bấm nút trên tin cảnh báo, hãy liên kết tài khoản: trên web mở menu tài khoản → \
              <b>Liên kết Telegram</b>, rồi gửi <code>/link MÃ</code> cho bot."
            .to_owned(),
    };
    p.telegram.send_message(chat_id, None, &reply, None, None).await?;
    Ok(())
}

async fn link(pool: &PgPool, telegram_user_id: i64, code: &str) -> anyhow::Result<String> {
    let mut tx = pool.begin().await?;
    let user: Option<(Uuid, String)> = sqlx::query_as(
        "WITH used AS (DELETE FROM telegram_link_codes WHERE code_hash = $1 AND expires_at > now() RETURNING user_id) \
         SELECT u.id, u.email FROM users u JOIN used ON used.user_id = u.id WHERE u.disabled_at IS NULL",
    )
    .bind(hash_link_code(code))
    .fetch_optional(&mut *tx)
    .await?;
    let Some((user_id, email)) = user else {
        return Ok("Mã không đúng hoặc đã hết hạn. Tạo mã mới trên web rồi thử lại.".to_owned());
    };
    // Một Telegram user chỉ gắn với một tài khoản: liên kết mới thay liên kết cũ.
    sqlx::query("UPDATE users SET telegram_user_id = NULL WHERE telegram_user_id = $1 AND id <> $2")
        .bind(telegram_user_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE users SET telegram_user_id = $1 WHERE id = $2")
        .bind(telegram_user_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    let entry = Entry::web(user_id, "telegram.link", "user", user_id, email.as_str()).via("telegram");
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(%user_id, "đã liên kết tài khoản Telegram");
    Ok(format!("Đã liên kết với <b>{}</b>.", escape(&email)))
}

// ----------------------------------------------------------------------
// Lệnh `/update` trong group (L3): reply vào tin gốc Incident.

const UPDATE_USAGE: &str = "Cú pháp: <code>/update [investigating|identified|monitoring|resolved] nội dung</code>, \
     gửi bằng cách reply vào tin gốc của Incident.";

async fn handle_group_command(p: &Poller, message: &Value, bot: Option<&str>) -> anyhow::Result<()> {
    let text = message.get("text").and_then(Value::as_str).unwrap_or("");
    let Some(command) = commands::parse_update(text, bot) else {
        return Ok(());
    };
    let (Some(chat_id), Some(message_id)) = (
        message.pointer("/chat/id").and_then(Value::as_i64),
        message.get("message_id").and_then(Value::as_i64),
    ) else {
        return Ok(());
    };
    let from_id = message.pointer("/from/id").and_then(Value::as_i64).unwrap_or(0);
    let reply_to = message.pointer("/reply_to_message/message_id").and_then(Value::as_i64);
    // Thành công thì reply cập nhật của Incident đã đủ; chỉ trả lời khi lỗi.
    if let Err(error) = group_update(p, chat_id, reply_to, from_id, command).await? {
        let thread = message.get("message_thread_id").and_then(Value::as_i64);
        p.telegram
            .send_message(chat_id, thread, &error, Some(message_id), None)
            .await?;
    }
    Ok(())
}

/// Người dùng đã liên kết Telegram `from_id`: `Err` = câu báo cho người bấm / gõ.
async fn linked_user(pool: &PgPool, from_id: i64) -> anyhow::Result<Result<Uuid, String>> {
    let user: Option<(Uuid, bool)> =
        sqlx::query_as("SELECT id, disabled_at IS NOT NULL FROM users WHERE telegram_user_id = $1")
            .bind(from_id)
            .fetch_optional(pool)
            .await?;
    Ok(match user {
        None => Err(NOT_LINKED.to_owned()),
        Some((_, true)) => Err(DISABLED.to_owned()),
        Some((id, false)) => Ok(id),
    })
}

/// Lỗi nghiệp vụ → câu báo (chữ thường, chưa escape HTML); lỗi khác → lỗi hệ thống.
fn user_error(error: AppError) -> anyhow::Result<String> {
    match error {
        AppError::BadRequest(m) | AppError::Conflict(m) | AppError::NotFound(m) => Ok(m),
        other => Err(anyhow::anyhow!("{other:?}")),
    }
}

fn telegram_user(id: Uuid) -> CurrentUser {
    CurrentUser {
        id,
        roles: Vec::new(),
        token_id: None,
    }
}

async fn group_update(
    p: &Poller,
    chat_id: i64,
    reply_to: Option<i64>,
    from_id: i64,
    command: UpdateCommand,
) -> anyhow::Result<Result<(), String>> {
    let user_id = match linked_user(&p.pool, from_id).await? {
        Ok(id) => id,
        Err(message) => return Ok(Err(message)),
    };
    if command.text.is_empty() {
        return Ok(Err(UPDATE_USAGE.to_owned()));
    }
    // Incident: tin được reply là tin gốc Incident; không thì Incident đang mở duy nhất có tin gốc trong chat này.
    let replied: Option<Uuid> = match reply_to {
        Some(message_id) => {
            sqlx::query_scalar("SELECT incident_id FROM incident_messages WHERE chat_id = $1 AND message_id = $2")
                .bind(chat_id)
                .bind(message_id)
                .fetch_optional(&p.pool)
                .await?
        }
        None => None,
    };
    let incident_id = match replied {
        Some(id) => id,
        None => {
            let open: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT m.incident_id FROM incident_messages m JOIN incidents i ON i.id = m.incident_id \
                 WHERE m.chat_id = $1 AND m.message_id IS NOT NULL AND i.status <> 'resolved' LIMIT 2",
            )
            .bind(chat_id)
            .fetch_all(&p.pool)
            .await?;
            match open.as_slice() {
                [id] => *id,
                [] => return Ok(Err("Chat này không có Incident đang mở.".to_owned())),
                _ => return Ok(Err(format!("Có nhiều Incident đang mở. {UPDATE_USAGE}"))),
            }
        }
    };
    let mut tx = p.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let user = telegram_user(user_id);
    match incident_api::add_update(
        &mut tx,
        &user,
        Some("telegram"),
        incident_id,
        &command.text,
        command.status,
    )
    .await
    {
        Ok(()) => {
            tx.commit().await?;
            Ok(Ok(()))
        }
        Err(error) => Ok(Err(escape(&user_error(error)?))),
    }
}

// ----------------------------------------------------------------------
// Nút Tham gia trên tin riêng báo người hỗ trợ (L3).

async fn join_from_telegram(
    p: &Poller,
    direct_message_id: i64,
    chat_id: i64,
    message_id: i64,
    from_id: i64,
) -> anyhow::Result<String> {
    // Không tin callback_data: nút phải nằm đúng trên tin riêng đã gửi, cho đúng người bấm.
    let target: Option<Uuid> = sqlx::query_scalar(
        "SELECT incident_id FROM direct_messages \
         WHERE id = $1 AND incident_id IS NOT NULL AND message_id = $2 AND telegram_user_id = $3 AND $3 = $4",
    )
    .bind(direct_message_id)
    .bind(message_id)
    .bind(chat_id)
    .bind(from_id)
    .fetch_optional(&p.pool)
    .await?;
    let Some(incident_id) = target else {
        return Ok(STALE.to_owned());
    };
    let user_id = match linked_user(&p.pool, from_id).await? {
        Ok(id) => id,
        Err(message) => return Ok(message),
    };
    let mut tx = p.pool.begin().await?;
    groups::lock(&mut tx).await?;
    let incident = match incident_api::lock_incident(&mut tx, incident_id).await {
        Ok(incident) => incident,
        Err(_) => return Ok(STALE.to_owned()),
    };
    let text = match incidents::join(&mut tx, &incident, user_id, Some("telegram")).await {
        Ok(true) => format!("Đã tham gia INC-{}", incident.number),
        Ok(false) => format!("Bạn đã tham gia INC-{} rồi.", incident.number),
        Err(error) => return user_error(error),
    };
    tx.commit().await?;
    if let Err(error) = p.telegram.edit_message_reply_markup(chat_id, message_id, None).await {
        tracing::warn!(error = %error, "bỏ nút Tham gia lỗi");
    }
    Ok(text)
}

/// Khai báo Incident từ nút dưới tin gốc nhóm. `Err` = câu báo.
async fn declare_from_telegram(
    p: &Poller,
    group_id: Uuid,
    destination_id: Option<Uuid>,
    user_id: Uuid,
) -> anyhow::Result<Result<i64, String>> {
    let mut tx = p.pool.begin().await?;
    groups::lock(&mut tx).await?;
    // Bấm trùng / người khác vừa khai báo: kiểm lại dưới lock.
    let open: Option<i64> = sqlx::query_scalar(
        "SELECT i.number FROM alert_groups g JOIN incidents i ON i.id = g.incident_id AND i.status <> 'resolved' \
         WHERE g.id = $1",
    )
    .bind(group_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(number) = open {
        return Ok(Err(format!("Nhóm đã thuộc INC-{number}.")));
    }
    let user = telegram_user(user_id);
    let body = incident_api::CreateInput::from_group(group_id, destination_id);
    match incident_api::declare(&mut tx, &user, Some("telegram"), body).await {
        Ok((_, number)) => {
            tx.commit().await?;
            Ok(Ok(number))
        }
        Err(error) => Ok(Err(user_error(error)?)),
    }
}

// ----------------------------------------------------------------------
// Bấm nút dưới tin gốc.

#[derive(sqlx::FromRow)]
struct Target {
    alert_group_id: Uuid,
    /// Destination của tin vừa bấm: khai báo Incident gửi về đúng chat này.
    destination_id: Option<Uuid>,
    number: i64,
    status: String,
    can_declare: bool,
}

async fn handle_callback(p: &Poller, cq: &Value) -> anyhow::Result<()> {
    let Some(callback_id) = cq.get("id").and_then(Value::as_str) else {
        return Ok(());
    };
    let answer = |text: &str, alert: bool| {
        let text = text.to_owned();
        async move {
            if let Err(error) = p.telegram.answer_callback_query(callback_id, &text, alert).await {
                tracing::warn!(error = %error, "answerCallbackQuery lỗi");
            }
        }
    };

    let parsed = cq.get("data").and_then(Value::as_str).and_then(actions::parse);
    let chat_id = cq.pointer("/message/chat/id").and_then(Value::as_i64);
    let message_id = cq.pointer("/message/message_id").and_then(Value::as_i64);
    let (Some((gm_id, callback)), Some(chat_id), Some(message_id)) = (parsed, chat_id, message_id) else {
        answer(STALE, false).await;
        return Ok(());
    };
    let from_id = cq.pointer("/from/id").and_then(Value::as_i64).unwrap_or(0);
    if callback == Callback::Join {
        let text = join_from_telegram(p, gm_id, chat_id, message_id, from_id).await?;
        answer(&text, false).await;
        return Ok(());
    }
    // Không tin callback_data: nút phải nằm đúng trên tin gốc đã gửi cho group_messages này.
    let target: Option<Target> = sqlx::query_as(
        "SELECT m.alert_group_id, m.destination_id, g.number, g.status, \
           NOT EXISTS (SELECT 1 FROM incidents i WHERE i.id = g.incident_id AND i.status <> 'resolved') AS can_declare \
         FROM group_messages m \
         JOIN alert_groups g ON g.id = m.alert_group_id \
         WHERE m.id = $1 AND m.chat_id = $2 AND m.message_id = $3",
    )
    .bind(gm_id)
    .bind(chat_id)
    .bind(message_id)
    .fetch_optional(&p.pool)
    .await?;
    let Some(target) = target else {
        answer(STALE, false).await;
        return Ok(());
    };
    let user: Option<(Uuid, bool)> =
        sqlx::query_as("SELECT id, disabled_at IS NOT NULL FROM users WHERE telegram_user_id = $1")
            .bind(from_id)
            .fetch_optional(&p.pool)
            .await?;
    let Some((user_id, disabled)) = user else {
        answer(NOT_LINKED, true).await;
        return Ok(());
    };
    // Tài khoản bị khoá: giữ liên kết (mở khoá là dùng lại được) nhưng không cho thao tác.
    if disabled {
        answer(DISABLED, true).await;
        return Ok(());
    }

    let n = target.number;
    let (command, done) = match callback {
        Callback::SnoozeMenu | Callback::Back | Callback::IncidentMenu => {
            let menu = match callback {
                Callback::SnoozeMenu => Menu::Snooze,
                Callback::IncidentMenu => Menu::Incident,
                _ => Menu::None,
            };
            let keyboard = actions::keyboard(&target.status, gm_id, menu, target.can_declare);
            let result = p
                .telegram
                .edit_message_reply_markup(chat_id, message_id, keyboard.as_ref())
                .await;
            let note = if callback == Callback::IncidentMenu && !target.can_declare {
                "Nhóm đã thuộc một Incident đang mở."
            } else {
                ""
            };
            answer(note, false).await;
            return result.map_err(Into::into);
        }
        Callback::Declare => {
            let text = match declare_from_telegram(p, target.alert_group_id, target.destination_id, user_id).await? {
                // Tin gốc nhóm được dispatcher sửa (dòng "Thuộc INC-N", bỏ nút).
                Ok(number) => format!("Đã khai báo INC-{number} cho #{n}"),
                Err(message) => {
                    let keyboard = actions::keyboard(&target.status, gm_id, Menu::None, false);
                    p.telegram
                        .edit_message_reply_markup(chat_id, message_id, keyboard.as_ref())
                        .await?;
                    message
                }
            };
            answer(&text, false).await;
            return Ok(());
        }
        Callback::Join => {
            answer(STALE, false).await;
            return Ok(());
        }
        Callback::Ack => (Command::Ack, format!("Đã ack #{n}")),
        Callback::Unack => (Command::Unack, format!("Đã bỏ ack #{n}")),
        Callback::Snooze(minutes) => (
            Command::Snooze(Some(Utc::now() + ChronoDuration::minutes(minutes))),
            format!("Đã snooze #{n} trong {} giờ", minutes / 60),
        ),
        Callback::Unsnooze => (Command::Unsnooze, format!("Đã bỏ snooze #{n}")),
        Callback::Resolve => (Command::Resolve, format!("Đã resolve #{n}")),
    };
    match groups::execute(&p.pool, target.alert_group_id, user_id, command, Some("telegram")).await {
        Ok(()) => {
            answer(&done, false).await;
            Ok(())
        }
        Err(AppError::BadRequest(m) | AppError::Conflict(m) | AppError::NotFound(m)) => {
            // Bấm nút cũ / bấm trùng: báo lại và trả bàn phím về đúng trạng thái hiện tại.
            answer(&m, false).await;
            let keyboard = actions::keyboard(&target.status, gm_id, Menu::None, target.can_declare);
            p.telegram
                .edit_message_reply_markup(chat_id, message_id, keyboard.as_ref())
                .await?;
            Ok(())
        }
        Err(error) => {
            answer("Lỗi hệ thống.", false).await;
            Err(anyhow::anyhow!("{error:?}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_code_shape() {
        for _ in 0..100 {
            let code = new_link_code();
            assert_eq!(code.len(), 8);
            assert!(code.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
            assert!(!code.contains(['0', 'O', '1', 'I', 'L']));
        }
    }

    #[test]
    fn link_code_hash_ignores_case_and_spaces() {
        assert_eq!(hash_link_code(" abcd2345 "), hash_link_code("ABCD2345"));
        assert_ne!(hash_link_code("ABCD2345"), hash_link_code("ABCD2346"));
    }
}
