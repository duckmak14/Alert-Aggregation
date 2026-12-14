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

pub struct Config {
    pub address: String,
    pub database_url: String,
    pub run_migrations: bool,
    pub jwt: JwtConfig,
    /// Tạo tài khoản Admin đầu tiên khi bảng users còn trống.
    pub admin_email: Option<String>,
    pub admin_password: Option<String>,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self> {
        let s = Settings::load(root)?;

        let secret = s.get("Jwt:Secret").context("thiếu Jwt:Secret")?;
        if secret.len() < 32 || secret.starts_with("SET-ME") {
            bail!("Jwt:Secret phải dài tối thiểu 32 ký tự (đặt qua biến môi trường Jwt__Secret)");
        }

        Ok(Self {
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
        })
    }
}
