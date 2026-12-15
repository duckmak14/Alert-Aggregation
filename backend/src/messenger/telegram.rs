//! Client Bot API của Telegram: gửi / sửa tin, bàn phím, callback, long polling `getUpdates`.
//! Bot token nằm trong URL gọi API: **không bao giờ log URL** (lỗi reqwest được bỏ URL trước khi đưa ra ngoài).
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub enum TgError {
    /// 429: chờ chừng này giây rồi thử lại.
    RetryAfter(u64),
    /// Sửa tin mà nội dung không đổi: coi như thành công.
    NotModified,
    /// Tin gốc không còn (bị xoá): gửi tin gốc mới.
    MessageGone,
    /// Lỗi do cấu hình Destination (sai chat_id, bot bị kick...): dừng thử tới khi Admin sửa.
    Fatal(String),
    /// Lỗi mạng, 5xx, token sai...: thử lại sau.
    Transient(String),
}

impl std::fmt::Display for TgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TgError::RetryAfter(s) => write!(f, "429: Telegram yêu cầu chờ {s} s"),
            TgError::NotModified => write!(f, "message is not modified"),
            TgError::MessageGone => write!(f, "tin gốc không còn"),
            TgError::Fatal(m) | TgError::Transient(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for TgError {}

/// Phân loại phản hồi lỗi của Bot API (`ok: false`).
pub fn classify(status: u16, description: &str, retry_after: Option<u64>) -> TgError {
    let lower = description.to_lowercase();
    let message = format!("{status}: {description}");
    if status == 429 {
        return TgError::RetryAfter(retry_after.unwrap_or(5).max(1));
    }
    if lower.contains("message is not modified") {
        return TgError::NotModified;
    }
    if lower.contains("message to edit not found")
        || lower.contains("message to be replied not found")
        || lower.contains("message_id_invalid")
    {
        return TgError::MessageGone;
    }
    match status {
        // 401: bot token sai — lỗi cấu hình chung, không chặn riêng Destination nào.
        400 | 403 => TgError::Fatal(message),
        _ => TgError::Transient(message),
    }
}

pub struct Telegram {
    http: reqwest::Client,
    /// `{ApiBase}/bot{token}` — chứa token, không log.
    base: String,
}

impl Telegram {
    pub fn new(api_base: &str, token: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?;
        Ok(Self {
            http,
            base: format!("{api_base}/bot{token}"),
        })
    }

    async fn call(&self, method: &str, body: Value) -> Result<Value, TgError> {
        self.call_with_timeout(method, body, None).await
    }

    /// `timeout`: ghi đè thời gian chờ mặc định (10 s), dùng cho long polling `getUpdates`.
    async fn call_with_timeout(&self, method: &str, body: Value, timeout: Option<Duration>) -> Result<Value, TgError> {
        let mut request = self.http.post(format!("{}/{method}", self.base)).json(&body);
        if let Some(t) = timeout {
            request = request.timeout(t);
        }
        let response = request
            .send()
            .await
            .map_err(|e| TgError::Transient(format!("{method}: {}", e.without_url())))?;
        let status = response.status().as_u16();
        let value: Value = response
            .json()
            .await
            .map_err(|e| TgError::Transient(format!("{method} ({status}): {}", e.without_url())))?;
        if value.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("lỗi không rõ");
        let retry_after = value.pointer("/parameters/retry_after").and_then(Value::as_u64);
        Err(classify(status, description, retry_after))
    }

    /// Gửi tin, trả `message_id`.
    pub async fn send_message(
        &self,
        chat_id: i64,
        thread_id: Option<i64>,
        text: &str,
        reply_to: Option<i64>,
        reply_markup: Option<&Value>,
    ) -> Result<i64, TgError> {
        let mut body = json!({
            "chat_id": chat_id,
            "text": text,
            "parse_mode": "HTML",
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(thread) = thread_id {
            body["message_thread_id"] = json!(thread);
        }
        if let Some(message_id) = reply_to {
            body["reply_parameters"] = json!({ "message_id": message_id, "allow_sending_without_reply": false });
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = markup.clone();
        }
        let result = self.call("sendMessage", body).await?;
        result
            .get("message_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| TgError::Transient("sendMessage: phản hồi thiếu message_id".to_owned()))
    }

    /// Sửa nội dung tin. `reply_markup = None` thì Telegram bỏ bàn phím đang có.
    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        reply_markup: Option<&Value>,
    ) -> Result<(), TgError> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "parse_mode": "HTML",
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(markup) = reply_markup {
            body["reply_markup"] = markup.clone();
        }
        match self.call("editMessageText", body).await {
            Ok(_) | Err(TgError::NotModified) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Chỉ đổi bàn phím (mở / đóng menu snooze), không đụng nội dung.
    pub async fn edit_message_reply_markup(
        &self,
        chat_id: i64,
        message_id: i64,
        reply_markup: Option<&Value>,
    ) -> Result<(), TgError> {
        let markup = reply_markup
            .cloned()
            .unwrap_or_else(|| json!({ "inline_keyboard": [] }));
        let body = json!({ "chat_id": chat_id, "message_id": message_id, "reply_markup": markup });
        match self.call("editMessageReplyMarkup", body).await {
            Ok(_) | Err(TgError::NotModified) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Trả lời một lần bấm nút (bắt buộc, nếu không client Telegram hiện vòng chờ). `text` rỗng = không hiện gì.
    pub async fn answer_callback_query(&self, callback_id: &str, text: &str, alert: bool) -> Result<(), TgError> {
        let body = json!({ "callback_query_id": callback_id, "text": text, "show_alert": alert });
        self.call("answerCallbackQuery", body).await.map(|_| ())
    }

    /// Long polling: chờ tối đa `wait` giây cho update mới từ `offset`.
    pub async fn get_updates(&self, offset: i64, wait: u64) -> Result<Vec<Value>, TgError> {
        let body = json!({
            "offset": offset,
            "timeout": wait,
            "allowed_updates": ["message", "callback_query"],
        });
        let result = self
            .call_with_timeout("getUpdates", body, Some(Duration::from_secs(wait + 10)))
            .await?;
        Ok(result.as_array().cloned().unwrap_or_default())
    }

    /// `username` của bot (không kèm `@`), để hướng dẫn người dùng nhắn `/link`.
    pub async fn bot_username(&self) -> Result<String, TgError> {
        let result = self.call("getMe", json!({})).await?;
        result
            .get("username")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| TgError::Transient("getMe: phản hồi thiếu username".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_errors() {
        assert_eq!(
            classify(429, "Too Many Requests: retry after 17", Some(17)),
            TgError::RetryAfter(17)
        );
        assert_eq!(classify(429, "Too Many Requests", None), TgError::RetryAfter(5));
        assert_eq!(
            classify(
                400,
                "Bad Request: message is not modified: specified new message content ...",
                None
            ),
            TgError::NotModified
        );
        assert_eq!(
            classify(400, "Bad Request: message to edit not found", None),
            TgError::MessageGone
        );
        assert_eq!(
            classify(400, "Bad Request: message to be replied not found", None),
            TgError::MessageGone
        );
        assert!(matches!(
            classify(400, "Bad Request: chat not found", None),
            TgError::Fatal(_)
        ));
        assert!(matches!(
            classify(403, "Forbidden: bot was kicked from the group chat", None),
            TgError::Fatal(_)
        ));
        assert!(matches!(classify(401, "Unauthorized", None), TgError::Transient(_)));
        assert!(matches!(classify(502, "Bad Gateway", None), TgError::Transient(_)));
    }

    #[test]
    fn display_has_no_token() {
        let t = Telegram::new("https://api.telegram.org", "123:SECRET").unwrap();
        assert!(t.base.ends_with("123:SECRET"));
        // Thông báo lỗi chỉ gồm mã + description, không có base URL.
        assert!(!format!("{}", classify(400, "Bad Request: chat not found", None)).contains("SECRET"));
    }
}
