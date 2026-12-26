//! Cấu hình kiểu appsettings của logistics-be: `appsettings.json` (+ `appsettings.{APP_ENVIRONMENT}.json`),
//! biến môi trường ghi đè theo khoá với `__` thay `:` (vd `Jwt__Secret`, `ConnectionStrings__Postgres`).
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::Path;

struct Settings {
    raw: Value,
}

impl Settings {
    fn load(root: &Path) -> Result<Self> {
        let mut raw = read(&root.join("appsettings.json"))?.unwrap_or_else(|| Value::Object(Default::default()));
        if let Ok(env) = std::env::var("APP_ENVIRONMENT")
            && let Some(over) = read(&root.join(format!("appsettings.{env}.json")))?
        {
            merge(&mut raw, over);
        }
        Ok(Self { raw })
    }

    fn get(&self, key: &str) -> Option<String> {
        if let Ok(value) = std::env::var(key.replace(':', "__")) {
            return Some(value);
        }
        let mut current = &self.raw;
        for part in key.split(':') {
            current = current.get(part)?;
        }
        match current {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        }
    }
}

fn read(path: &Path) -> Result<Option<Value>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let value = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(Some(value))
}

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) => {
            for (key, value) in over {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (base, over) => *base = over,
    }
}

// ----------------------------------------------------------------------

pub struct JwtConfig {
    pub secret: String,
    pub issuer: String,
    pub expiration_minutes: i64,
}

/// Gửi Alert Group sang Telegram (L1 giai đoạn 2). Bot token chỉ đọc từ cấu hình, không log, không trả qua API.
pub struct TelegramConfig {
    pub enabled: bool,
    pub bot_token: Option<String>,
    pub api_base: String,
    /// Nút thao tác dưới tin gốc + poller `getUpdates` (giai đoạn 3). Cần token.
    pub actions: bool,
}

/// Email (SMTP) của kênh loại `email`. Mật khẩu chỉ đọc từ cấu hình, không log, không trả qua API.
#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: String,
    pub tls: SmtpTls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtpTls {
    None,
    StartTls,
    Tls,
}

/// Kênh gửi ra ngoài (email, webhook) — xem `channels`.
#[derive(Clone)]
pub struct ChannelsConfig {
    /// Khoá mã hoá secret của kênh (Channels:Secret, tối thiểu 32 ký tự). Thiếu thì không lưu được secret webhook.
    pub secret: Option<String>,
    /// Không có = kênh email báo "chưa cấu hình SMTP".
    pub smtp: Option<SmtpConfig>,
    /// Gốc công khai của web (PublicUrl), để dựng link trong thư / webhook. Thiếu thì bỏ link.
    pub public_url: Option<String>,
    /// Số lần gửi tối đa mỗi kênh trong một phút (Channels:RatePerMinute, mặc định 30).
    pub rate_per_minute: u32,
    /// Cho phép webhook `http://` (mặc định tắt: chỉ `https://`).
    pub allow_http: bool,
}

pub struct Config {
    pub address: String,
    pub database_url: String,
    pub run_migrations: bool,
    pub jwt: JwtConfig,
    /// Tạo tài khoản Admin đầu tiên khi bảng users còn trống.
    pub admin_email: Option<String>,
    pub admin_password: Option<String>,
    pub telegram: TelegramConfig,
    pub channels: ChannelsConfig,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self> {
        let s = Settings::load(root)?;

        let secret = s.get("Jwt:Secret").context("thiếu Jwt:Secret")?;
        if secret.len() < 32 || secret.starts_with("SET-ME") {
            bail!("Jwt:Secret phải dài tối thiểu 32 ký tự (đặt qua biến môi trường Jwt__Secret)");
        }

        let telegram = TelegramConfig {
            enabled: s.get("Telegram:Enabled").is_some_and(|v| v == "true"),
            bot_token: s.get("Telegram:BotToken").filter(|v| !v.is_empty()),
            api_base: s
                .get("Telegram:ApiBase")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "https://api.telegram.org".to_owned())
                .trim_end_matches('/')
                .to_owned(),
            actions: s.get("Telegram:Actions").is_some_and(|v| v == "true"),
        };
        if (telegram.enabled || telegram.actions) && telegram.bot_token.is_none() {
            bail!("Telegram:Enabled / Telegram:Actions bật nhưng thiếu Telegram:BotToken (đặt qua biến môi trường Telegram__BotToken)");
        }

        let channel_secret = s.get("Channels:Secret").filter(|v| !v.is_empty());
        if channel_secret.as_ref().is_some_and(|v| v.len() < 32) {
            bail!("Channels:Secret phải dài tối thiểu 32 ký tự (đặt qua biến môi trường Channels__Secret)");
        }
        let smtp = match s.get("Smtp:Host").filter(|v| !v.is_empty()) {
            None => None,
            Some(host) => {
                let tls = match s.get("Smtp:Tls").unwrap_or_else(|| "starttls".to_owned()).as_str() {
                    "none" => SmtpTls::None,
                    "starttls" => SmtpTls::StartTls,
                    "tls" => SmtpTls::Tls,
                    other => bail!("Smtp:Tls phải là none, starttls hoặc tls (đang là `{other}`)"),
                };
                let from = s
                    .get("Smtp:From")
                    .filter(|v| !v.is_empty())
                    .context("Smtp:Host đã đặt nhưng thiếu Smtp:From")?;
                Some(SmtpConfig {
                    host,
                    port: s.get("Smtp:Port").and_then(|v| v.parse().ok()).unwrap_or(587),
                    username: s.get("Smtp:Username").filter(|v| !v.is_empty()),
                    password: s.get("Smtp:Password").filter(|v| !v.is_empty()),
                    from,
                    tls,
                })
            }
        };
        let channels = ChannelsConfig {
            secret: channel_secret,
            smtp,
            public_url: s
                .get("PublicUrl")
                .filter(|v| !v.is_empty())
                .map(|v| v.trim_end_matches('/').to_owned()),
            rate_per_minute: s
                .get("Channels:RatePerMinute")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(30)
                .max(1),
            allow_http: s.get("Channels:AllowHttp").is_some_and(|v| v == "true"),
        };

        Ok(Self {
            channels,
            address: s.get("Server:Address").unwrap_or_else(|| "0.0.0.0:5000".to_owned()),
            database_url: s
                .get("ConnectionStrings:Postgres")
                .context("thiếu ConnectionStrings:Postgres")?,
            run_migrations: s.get("Database:RunMigrations").map(|v| v != "false").unwrap_or(true),
            jwt: JwtConfig {
                secret,
                issuer: s.get("Jwt:Issuer").unwrap_or_else(|| "alert-aggregation".to_owned()),
                expiration_minutes: s
                    .get("Jwt:ExpirationMinutes")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1440),
            },
            admin_email: s.get("Admin:Email").filter(|v| !v.is_empty()),
            admin_password: s.get("Admin:Password").filter(|v| !v.is_empty()),
            telegram,
        })
    }
}
