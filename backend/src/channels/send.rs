//! Dựng nội dung tin và gửi: webhook (HTTP POST có chữ ký HMAC), email (SMTP, lettre) và MS Teams (Adaptive Card POST
//! tới URL của flow Workflows).
//! Lỗi được phân loại `Fatal` (cấu hình sai, dừng thử) / `Transient` (mạng, 5xx, 429: thử lại). Không log URL, secret,
//! mật khẩu SMTP.
use crate::channels::crypto;
use crate::channels::template::{JsonTemplate, Template, Vars};
use crate::config::{ChannelsConfig, SmtpConfig, SmtpTls};
use crate::messenger::render::escape;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::Tls;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use serde_json::{json, Value};
use sha2::Sha256;
use std::fmt;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug)]
pub enum SendError {
    /// Cấu hình sai (địa chỉ, URL, SMTP xác thực lỗi, HTTP 4xx): không thử lại, chờ Admin sửa kênh.
    Fatal(String),
    /// Lỗi tạm: mạng, timeout, 5xx, 408/425/429: thử lại với backoff.
    Transient(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Fatal(m) | SendError::Transient(m) => write!(f, "{m}"),
        }
    }
}

/// Thông tin nhóm đưa vào tin (đọc lúc gửi, nên luôn là trạng thái hiện tại).
#[derive(sqlx::FromRow)]
pub struct GroupInfo {
    pub id: Uuid,
    pub number: i64,
    pub title: String,
    pub status: String,
    pub severity: String,
    pub firing_count: i32,
    pub route: Option<String>,
    pub owner: Option<String>,
}

pub struct Message {
    pub subject: String,
    pub text: String,
    pub html: String,
    pub json: Value,
    /// Tin MS Teams: Adaptive Card bọc theo định dạng flow Workflows nhận.
    pub teams: Value,
}

fn event_label(event: &str) -> &'static str {
    match event {
        "opened" => "mở",
        "severity_raised" => "tăng mức",
        "resolved" => "đã resolve",
        _ => "tin thử",
    }
}

pub fn group_url(group: &GroupInfo, public_url: Option<&str>) -> Option<String> {
    public_url.map(|base| format!("{base}/dashboard/alerts/{}", group.id))
}

/// Mẫu riêng của Destination, `None` = tin mặc định. Chỉ Email và Webhook có mẫu.
pub fn custom_template<'a>(kind: &str, config: &'a Value) -> Option<&'a Value> {
    matches!(kind, "email" | "webhook")
        .then(|| config.get("template"))
        .flatten()
        .filter(|t| !t.is_null())
}

/// Thay nội dung mặc định bằng mẫu riêng. Mẫu hỏng thì `message` giữ nguyên.
pub fn apply_template(message: &mut Message, kind: &str, raw: &Value, vars: &Vars) -> Result<(), String> {
    if kind == "webhook" {
        message.json = JsonTemplate::from_value(raw)?.render(vars)?;
    } else {
        (message.subject, message.text, message.html) = Template::from_value(raw)?.render(vars)?;
    }
    Ok(())
}

/// Dựng tin gửi cho một sự kiện. `event` là `opened` | `severity_raised` | `resolved` | `test`.
pub fn build(group: &GroupInfo, event: &str, public_url: Option<&str>, at: DateTime<Utc>) -> Message {
    let label = event_label(event);
    let url = group_url(group, public_url);
    let severity = group.severity.to_uppercase();
    let subject = format!("[{severity}] #{} {} — {label}", group.number, group.title);
    let owner = group.owner.as_deref().unwrap_or("chưa ai nhận");
    let route = group.route.as_deref().unwrap_or("—");
    let link = url.as_deref().unwrap_or("(chưa cấu hình PublicUrl)");
    let text = format!(
        "Nhóm cảnh báo #{number}: {title}\n\
         Sự kiện: {label}\n\
         Mức: {severity}\n\
         Trạng thái: {status}\n\
         Route: {route}\n\
         Người nhận xử lý: {owner}\n\
         Alert đang firing: {firing}\n\
         Xem: {link}\n",
        number = group.number,
        title = group.title,
        status = group.status,
        firing = group.firing_count,
    );
    let html = format!(
        "<p><strong>Nhóm cảnh báo #{number}: {title}</strong></p>\
         <ul><li>Sự kiện: {label}</li><li>Mức: {severity}</li><li>Trạng thái: {status}</li>\
         <li>Route: {route}</li><li>Người nhận xử lý: {owner}</li><li>Alert đang firing: {firing}</li></ul>\
         <p><a href=\"{href}\">Xem trên Alert Aggregation</a></p>",
        number = group.number,
        title = escape(&group.title),
        status = escape(&group.status),
        route = escape(route),
        owner = escape(owner),
        firing = group.firing_count,
        href = escape(url.as_deref().unwrap_or("#")),
    );
    let json = json!({
        "version": 1,
        "event": event,
        "occurredAt": at.to_rfc3339(),
        "group": {
            "number": group.number,
            "title": group.title,
            "status": group.status,
            "severity": group.severity,
            "route": group.route,
            "owner": group.owner,
            "firingCount": group.firing_count,
            "url": url,
        },
    });
    let teams = teams_card(
        &subject,
        &[
            ("Sự kiện", label.to_owned()),
            ("Mức", severity.clone()),
            ("Trạng thái", group.status.clone()),
            ("Route", route.to_owned()),
            ("Người nhận xử lý", owner.to_owned()),
            ("Alert đang firing", group.firing_count.to_string()),
        ],
        card_color(event, &group.severity),
        url.as_deref(),
    );
    Message {
        subject,
        text,
        html,
        json,
        teams,
    }
}

/// Màu tiêu đề card: resolve = xanh, critical = đỏ, warning = vàng.
fn card_color(event: &str, severity: &str) -> &'static str {
    match (event, severity) {
        ("resolved", _) => "Good",
        (_, "critical") => "Attention",
        (_, "warning") => "Warning",
        _ => "Default",
    }
}

/// Adaptive Card 1.4 bọc trong `{ type: message, attachments: [...] }` (định dạng mẫu "Post to a channel when a webhook
/// request is received" của Workflows). Có `url` thì thêm nút mở nhóm trên web; không có nút gọi ngược.
fn teams_card(title: &str, facts: &[(&str, String)], color: &str, url: Option<&str>) -> Value {
    let facts: Vec<Value> = facts.iter().map(|(k, v)| json!({ "title": k, "value": v })).collect();
    let actions: Vec<Value> = url
        .map(|u| vec![json!({ "type": "Action.OpenUrl", "title": "Xem trên Alert Aggregation", "url": u })])
        .unwrap_or_default();
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [
                    { "type": "TextBlock", "text": title, "weight": "Bolder", "size": "Medium", "wrap": true, "color": color },
                    { "type": "FactSet", "facts": facts },
                ],
                "actions": actions,
            },
        }],
    })
}

/// HMAC-SHA256 dạng hex. Dùng chung cho chữ ký webhook và test.
fn hmac_hex(key: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC nhận khoá mọi độ dài");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Giải mã `secret_enc` bằng `Channels:Secret`.
fn open_secret(settings: &ChannelsConfig, blob: &[u8]) -> Result<Vec<u8>, SendError> {
    let master = settings
        .secret
        .as_deref()
        .ok_or_else(|| SendError::Fatal("chưa cấu hình Channels:Secret nên không giải mã được secret".to_owned()))?;
    crypto::decrypt(&crypto::key_from(master), blob).map_err(|e| SendError::Fatal(e.to_string()))
}

/// Gửi tin tới một Destination theo loại của nó. `secret_blob`: `secret_enc` đã mã hoá (HMAC của webhook, URL của
/// MS Teams). Dùng chung cho worker và gửi thử.
pub async fn to_channel(
    settings: &ChannelsConfig,
    http: &reqwest::Client,
    kind: &str,
    config: &Value,
    secret_blob: Option<&[u8]>,
    message: &Message,
) -> Result<(), SendError> {
    match kind {
        "email" => {
            let smtp = settings
                .smtp
                .as_ref()
                .ok_or_else(|| SendError::Fatal("chưa cấu hình SMTP (Smtp:Host)".to_owned()))?;
            let to: Vec<String> = config
                .get("to")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            send_email(smtp, &to, message).await
        }
        "webhook" => {
            let url = config
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| SendError::Fatal("kênh thiếu URL".to_owned()))?;
            let key = secret_blob.map(|blob| open_secret(settings, blob)).transpose()?;
            send_webhook(http, url, key.as_deref(), &message.json).await
        }
        "msteams" => {
            let blob = secret_blob.ok_or_else(|| SendError::Fatal("Destination thiếu URL flow Teams".to_owned()))?;
            let url = String::from_utf8(open_secret(settings, blob)?)
                .map_err(|_| SendError::Fatal("URL flow Teams hỏng".to_owned()))?;
            send_webhook(http, &url, None, &message.teams).await
        }
        other => Err(SendError::Fatal(format!("loại kênh không hỗ trợ: {other}"))),
    }
}

pub fn http_client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?)
}

/// POST JSON tới `url`. Có `secret` thì ký: `X-AA-Signature: sha256=HMAC(secret, timestamp + "." + body)`.
pub async fn send_webhook(
    http: &reqwest::Client,
    url: &str,
    secret: Option<&[u8]>,
    body: &Value,
) -> Result<(), SendError> {
    let bytes = serde_json::to_vec(body).map_err(|e| SendError::Fatal(format!("không dựng được JSON: {e}")))?;
    let timestamp = Utc::now().timestamp().to_string();
    let mut request = http
        .post(url)
        .header("content-type", "application/json")
        .header("user-agent", "alert-aggregation")
        .header("x-aa-timestamp", &timestamp);
    if let Some(key) = secret {
        let signature = hmac_hex(key, &[timestamp.as_bytes(), b".", &bytes]);
        request = request.header("x-aa-signature", format!("sha256={signature}"));
    }
    let response = request
        .body(bytes)
        .send()
        .await
        .map_err(|e| SendError::Transient(format!("không gọi được webhook: {}", e.without_url())))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let code = status.as_u16();
    if matches!(code, 408 | 425 | 429) || status.is_server_error() {
        Err(SendError::Transient(format!("webhook trả HTTP {code}")))
    } else {
        Err(SendError::Fatal(format!("webhook trả HTTP {code}")))
    }
}

/// Gửi một thư tới mọi địa chỉ của kênh (plain + HTML).
pub async fn send_email(smtp: &SmtpConfig, to: &[String], message: &Message) -> Result<(), SendError> {
    let from: Mailbox = smtp
        .from
        .parse()
        .map_err(|e| SendError::Fatal(format!("Smtp:From không hợp lệ: {e}")))?;
    let mut builder = lettre::Message::builder().from(from).subject(&message.subject);
    for address in to {
        let mailbox: Mailbox = address
            .parse()
            .map_err(|_| SendError::Fatal("địa chỉ người nhận không hợp lệ".to_owned()))?;
        builder = builder.to(mailbox);
    }
    let email = builder
        .multipart(MultiPart::alternative_plain_html(
            message.text.clone(),
            message.html.clone(),
        ))
        .map_err(|e| SendError::Fatal(format!("không dựng được thư: {e}")))?;

    let mut transport = match smtp.tls {
        SmtpTls::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&smtp.host)
            .map_err(|e| SendError::Fatal(format!("SMTP: {e}")))?,
        SmtpTls::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp.host)
            .map_err(|e| SendError::Fatal(format!("SMTP: {e}")))?,
        SmtpTls::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&smtp.host).tls(Tls::None),
    }
    .port(smtp.port)
    .timeout(Some(Duration::from_secs(15)));
    if let (Some(user), Some(password)) = (&smtp.username, &smtp.password) {
        transport = transport.credentials(Credentials::new(user.clone(), password.clone()));
    }
    transport.build().send(email).await.map_err(|e| {
        // Lỗi 5xx của SMTP (vd. xác thực sai, hộp thư không tồn tại) không tự hết; 4xx và lỗi mạng thì thử lại.
        if e.is_permanent() {
            SendError::Fatal(format!("SMTP: {e}"))
        } else {
            SendError::Transient(format!("SMTP: {e}"))
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_style_vector() {
        // Vector công khai của HMAC-SHA256 (khoá "key", thông điệp câu cáo nâu).
        assert_eq!(
            hmac_hex(b"key", &[b"The quick brown fox jumps over the lazy dog"]),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        // Ghép thành phần cho chữ ký webhook giống ghép một chuỗi.
        assert_eq!(
            hmac_hex(b"key", &[b"1700000000", b".", b"{}"]),
            hmac_hex(b"key", &[b"1700000000.{}"])
        );
    }

    fn group() -> GroupInfo {
        GroupInfo {
            id: Uuid::from_u128(7),
            number: 42,
            title: "Disk <full>".to_owned(),
            status: "firing".to_owned(),
            severity: "critical".to_owned(),
            firing_count: 3,
            route: Some("ops".to_owned()),
            owner: None,
        }
    }

    #[test]
    fn message_has_link_and_escapes_html() {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let msg = build(&group(), "opened", Some("https://aa.example"), at);
        assert_eq!(msg.subject, "[CRITICAL] #42 Disk <full> — mở");
        assert!(msg
            .text
            .contains("https://aa.example/dashboard/alerts/00000000-0000-0000-0000-000000000007"));
        assert!(msg.text.contains("Người nhận xử lý: chưa ai nhận"));
        assert!(msg.html.contains("Disk &lt;full&gt;"));
        assert_eq!(msg.json["event"], "opened");
        assert_eq!(msg.json["group"]["firingCount"], 3);
    }

    #[test]
    fn message_without_public_url_drops_link() {
        let at = DateTime::<Utc>::from_timestamp(0, 0).unwrap();
        let msg = build(&group(), "resolved", None, at);
        assert!(msg.text.contains("(chưa cấu hình PublicUrl)"));
        assert!(msg.json["group"]["url"].is_null());
        assert_eq!(msg.json["event"], "resolved");
        // Teams: không có PublicUrl thì không có nút, resolve thì màu xanh.
        let card = &msg.teams["attachments"][0]["content"];
        assert_eq!(card["actions"].as_array().map(Vec::len), Some(0));
        assert_eq!(card["body"][0]["color"], "Good");
    }

    #[test]
    fn teams_card_has_facts_and_open_button() {
        let at = DateTime::<Utc>::from_timestamp(0, 0).unwrap();
        let msg = build(&group(), "opened", Some("https://aa.example"), at);
        assert_eq!(msg.teams["type"], "message");
        let attachment = &msg.teams["attachments"][0];
        assert_eq!(attachment["contentType"], "application/vnd.microsoft.card.adaptive");
        let card = &attachment["content"];
        assert_eq!(card["type"], "AdaptiveCard");
        assert_eq!(card["body"][0]["text"], "[CRITICAL] #42 Disk <full> — mở");
        assert_eq!(card["body"][0]["color"], "Attention");
        assert_eq!(card["body"][1]["facts"][5]["value"], "3");
        assert_eq!(card["actions"][0]["type"], "Action.OpenUrl");
        assert_eq!(
            card["actions"][0]["url"],
            "https://aa.example/dashboard/alerts/00000000-0000-0000-0000-000000000007"
        );
    }
}
