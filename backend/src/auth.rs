//! JWT (HS256) cho người dùng giao diện, token webhook cho nguồn Alertmanager.
use crate::config::JwtConfig;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub email: String,
    pub name: String,
    pub roles: Vec<String>,
    pub iss: String,
    pub iat: i64,
    pub exp: i64,
}

pub struct Jwt {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
    issuer: String,
    expiration_minutes: i64,
}

impl Jwt {
    pub fn new(config: &JwtConfig) -> Self {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&[config.issuer.as_str()]);
        validation.validate_aud = false;
        Self {
            encoding: EncodingKey::from_secret(config.secret.as_bytes()),
            decoding: DecodingKey::from_secret(config.secret.as_bytes()),
            validation,
            issuer: config.issuer.clone(),
            expiration_minutes: config.expiration_minutes,
        }
    }

    pub fn issue(&self, id: Uuid, email: &str, name: &str, roles: &[String]) -> AppResult<String> {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: id,
            email: email.to_owned(),
            name: name.to_owned(),
            roles: roles.to_vec(),
            iss: self.issuer.clone(),
            iat: now,
            exp: now + self.expiration_minutes * 60,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .map_err(|e| AppError::Internal(e.into()))
    }

    pub fn decode(&self, token: &str) -> AppResult<Claims> {
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &self.validation)
            .map(|data| data.claims)
            .map_err(|_| AppError::Unauthorized("Phiên đăng nhập không hợp lệ hoặc đã hết hạn.".to_owned()))
    }
}

/// `Authorization: Bearer <token>`.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Token webhook lưu dạng SHA-256 (hex): lộ DB không lộ token.
pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Token webhook mới: "am_" + 64 ký tự hex (hai UUID v4 ~ 244 bit ngẫu nhiên).
pub fn generate_token() -> String {
    format!("am_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

// ----------------------------------------------------------------------

/// Người dùng đang đăng nhập (đọc từ JWT). Thêm vào tham số handler để bắt buộc đăng nhập.
pub struct CurrentUser {
    pub id: Uuid,
    pub roles: Vec<String>,
}

impl CurrentUser {
    pub fn require_admin(&self) -> AppResult<()> {
        if self.roles.iter().any(|r| r == "Admin") {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = bearer(&parts.headers)
            .ok_or_else(|| AppError::Unauthorized("Chưa đăng nhập.".to_owned()))?;
        let claims = state.jwt.decode(token)?;
        Ok(Self {
            id: claims.sub,
            roles: claims.roles,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA256_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const SHA256_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    // Vector chuẩn của OpenBSD bcrypt: mật khẩu "U*U".
    const BCRYPT_2A: &str = "$2a$05$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW";
    // Mật khẩu dev mặc định "admin123", hash do bcrypt 0.17 (bản trước nâng cấp) sinh ra.
    const BCRYPT_2B_OLD: &str = "$2b$12$ST6G/QKxXcahvLblsBlZFuCLNHUzBzueRVXRfQgmF7PdXEn02PNai";

    // Token Integration cũ trong DB lưu SHA-256 hex: đổi phiên bản sha2 không được làm đổi kết quả.
    #[test]
    fn hash_token_matches_known_sha256_vectors() {
        assert_eq!(hash_token(""), SHA256_EMPTY);
        assert_eq!(hash_token("abc"), SHA256_ABC);
    }

    // Hash bcrypt có sẵn trong DB phải verify được sau khi nâng bcrypt.
    #[test]
    fn bcrypt_verifies_existing_hashes() {
        assert!(bcrypt::verify("U*U", BCRYPT_2A).unwrap());
        assert!(!bcrypt::verify("U*V", BCRYPT_2A).unwrap());
        assert!(bcrypt::verify("admin123", BCRYPT_2B_OLD).unwrap());
    }
}
