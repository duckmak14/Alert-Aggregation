//! Nhận thao tác từ Telegram bằng long polling `getUpdates` (giai đoạn 3 "Act"): bấm nút dưới tin gốc và `/link <mã>`.
//!
//! Chỉ **một** replica poll: giữ advisory lock cấp session (`POLL_LOCK`, khác `groups::lock`) trên một kết nối riêng;
//! replica khác thử lại định kỳ và thay thế khi kết nối đó mất. Offset lưu trong `telegram_poll_state`.
//! Lệnh vào Alert Group đi qua `groups::execute` (có `groups::lock`) như API web; tin gốc được sửa qua dispatcher.
use super::actions::{self, Callback};
use super::render::escape;
use super::telegram::{Telegram, TgError};
use crate::audit::{self, Entry};
use crate::auth::hash_token;
use crate::error::AppError;
use crate::groups::{self, Command};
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
            if let Err(error) = handle(p, &update).await {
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

async fn handle(p: &Poller, update: &Value) -> anyhow::Result<()> {
    if let Some(cq) = update.get("callback_query") {
        return handle_callback(p, cq).await;
    }
    if let Some(message) = update.get("message") {
        return handle_message(p, message).await;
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

async fn handle_message(p: &Poller, message: &Value) -> anyhow::Result<()> {
    // Chỉ trả lời chat riêng; trong group bot chỉ thấy lệnh và không cần trả lời.
    if message.pointer("/chat/type").and_then(Value::as_str) != Some("private") {
        return Ok(());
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
// Bấm nút dưới tin gốc.

#[derive(sqlx::FromRow)]
struct Target {
    alert_group_id: Uuid,
    number: i64,
    status: String,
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
    // Không tin callback_data: nút phải nằm đúng trên tin gốc đã gửi cho group_messages này.
    let target: Option<Target> = sqlx::query_as(
        "SELECT m.alert_group_id, g.number, g.status FROM group_messages m \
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
    let from_id = cq.pointer("/from/id").and_then(Value::as_i64).unwrap_or(0);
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
        Callback::SnoozeMenu | Callback::Back => {
            let menu = callback == Callback::SnoozeMenu;
            let keyboard = actions::keyboard(&target.status, gm_id, menu);
            let result = p
                .telegram
                .edit_message_reply_markup(chat_id, message_id, keyboard.as_ref())
                .await;
            answer("", false).await;
            return result.map_err(Into::into);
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
            let keyboard = actions::keyboard(&target.status, gm_id, false);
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
