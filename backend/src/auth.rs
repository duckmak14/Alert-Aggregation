//! JWT (HS256) cho người dùng giao diện, Personal Access Token cho script, token webhook cho nguồn Alertmanager.
use crate::config::JwtConfig;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method};
use chrono::{DateTime, Utc};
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

/// Personal Access Token: "pat_" + 64 ký tự hex. Xem design/plans/personal-access-token.md.
pub const PAT_PREFIX: &str = "pat_";
/// Số ký tự đầu của PAT lưu lại để người dùng nhận ra token trong danh sách.
pub const PAT_DISPLAY_LEN: usize = 12;

pub fn generate_pat() -> String {
    format!("{PAT_PREFIX}{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Token `read` chỉ được đọc (GET / HEAD); `write` được mọi method.
pub fn scope_allows(scope: &str, method: &Method) -> bool {
    scope == "write" || method == Method::GET || method == Method::HEAD
}

fn interactive_only() -> AppError {
    AppError::Denied("Thao tác này cần đăng nhập bằng mật khẩu, không dùng được Token API.".to_owned())
}

/// Người dùng đang đăng nhập và đã đổi mật khẩu tạm (nếu có). Thêm vào tham số handler để bắt buộc đăng nhập.
pub struct CurrentUser {
    pub id: Uuid,
    pub roles: Vec<String>,
    /// `Some`: request dùng Personal Access Token này thay cho JWT.
    pub token_id: Option<Uuid>,
}

impl CurrentUser {
    pub fn require_admin(&self) -> AppResult<()> {
        if self.roles.iter().any(|r| r == "Admin") {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// Việc của chính tài khoản (mật khẩu, Telegram, PAT, người dùng): chỉ phiên đăng nhập thật, không PAT.
    pub fn require_interactive(&self) -> AppResult<()> {
        match self.token_id {
            None => Ok(()),
            Some(_) => Err(interactive_only()),
        }
    }
}

/// Người dùng đang đăng nhập, kể cả khi còn phải đổi mật khẩu tạm. Chỉ dùng cho `/auth/me` và `/me/password`.
pub struct SessionUser {
    pub id: Uuid,
    pub roles: Vec<String>,
    pub must_change_password: bool,
    pub token_id: Option<Uuid>,
}

impl SessionUser {
    pub fn require_interactive(&self) -> AppResult<()> {
        match self.token_id {
            None => Ok(()),
            Some(_) => Err(interactive_only()),
        }
    }
}

#[derive(sqlx::FromRow)]
struct PatRow {
    id: Uuid,
    user_id: Uuid,
    scope: String,
    usable: bool,
    touch: bool,
    roles: Vec<String>,
    disabled: bool,
    must_change_password: bool,
}

/// PAT: tra theo SHA-256. Quyền lấy từ chủ token trong DB, như JWT.
async fn pat_session(token: &str, method: &Method, state: &AppState) -> AppResult<SessionUser> {
    let invalid = || AppError::Unauthorized("Token API không hợp lệ, đã hết hạn hoặc đã bị thu hồi.".to_owned());
    let row: PatRow = sqlx::query_as(
        "SELECT t.id, t.user_id, t.scope, t.revoked_at IS NULL AND t.expires_at > now() AS usable, \
           t.last_used_at IS NULL OR t.last_used_at < now() - interval '1 minute' AS touch, \
           u.roles, u.disabled_at IS NOT NULL AS disabled, u.must_change_password \
         FROM personal_access_tokens t JOIN users u ON u.id = t.user_id WHERE t.token_hash = $1",
    )
    .bind(hash_token(token))
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(invalid)?;
    if !row.usable {
        return Err(invalid());
    }
    if row.disabled {
        return Err(AppError::Unauthorized("Tài khoản đã bị khoá.".to_owned()));
    }
    // Chỉ xảy ra khi Admin đặt lại mật khẩu, mà việc đó đã thu hồi mọi token: chặn thêm cho chắc.
    if row.must_change_password {
        return Err(invalid());
    }
    if !scope_allows(&row.scope, method) {
        return Err(AppError::Denied("Token chỉ có quyền đọc.".to_owned()));
    }
    if row.touch {
        let result = sqlx::query("UPDATE personal_access_tokens SET last_used_at = now() WHERE id = $1")
            .bind(row.id)
            .execute(&state.pool)
            .await;
        if let Err(error) = result {
            tracing::warn!(error = %error, token = %row.id, "không cập nhật được lần dùng cuối của Token API");
        }
    }
    Ok(SessionUser {
        id: row.user_id,
        roles: row.roles,
        must_change_password: false,
        token_id: Some(row.id),
    })
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    roles: Vec<String>,
    disabled: bool,
    must_change_password: bool,
    tokens_valid_after: Option<DateTime<Utc>>,
}

/// Token hợp lệ chưa đủ: mỗi request đọc lại tài khoản, để khoá / đổi quyền / đặt lại mật khẩu có hiệu lực ngay
/// (không chờ token hết hạn). Quyền lấy từ DB, không lấy từ token.
impl FromRequestParts<AppState> for SessionUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = bearer(&parts.headers).ok_or_else(|| AppError::Unauthorized("Chưa đăng nhập.".to_owned()))?;
        if token.starts_with(PAT_PREFIX) {
            return pat_session(token, &parts.method, state).await;
        }
        let claims = state.jwt.decode(token)?;
        let row: SessionRow = sqlx::query_as(
            "SELECT roles, disabled_at IS NOT NULL AS disabled, must_change_password, tokens_valid_after \
             FROM users WHERE id = $1",
        )
        .bind(claims.sub)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Tài khoản không còn tồn tại.".to_owned()))?;
        if row.disabled {
            return Err(AppError::Unauthorized("Tài khoản đã bị khoá.".to_owned()));
        }
        if session_revoked(claims.iat, row.tokens_valid_after) {
            return Err(AppError::Unauthorized(
                "Phiên đăng nhập đã hết hiệu lực, hãy đăng nhập lại.".to_owned(),
            ));
        }
        Ok(Self {
            id: claims.sub,
            roles: row.roles,
            must_change_password: row.must_change_password,
            token_id: None,
        })
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let session = SessionUser::from_request_parts(parts, state).await?;
        if session.must_change_password {
            return Err(AppError::MustChangePassword);
        }
        Ok(Self {
            id: session.id,
            roles: session.roles,
            token_id: session.token_id,
        })
    }
}

/// Token cấp (`iat`, giây) trước `tokens_valid_after` thì hết hiệu lực. `iat` chỉ có giây nên so theo giây (làm tròn
/// xuống): người dùng tự đổi mật khẩu đặt `now()` để token mới cấp cùng giây vẫn dùng được; Admin khoá / đặt lại mật
/// khẩu đặt đầu giây kế tiếp để thu hồi cả token cấp trong giây hiện tại.
pub fn session_revoked(iat: i64, tokens_valid_after: Option<DateTime<Utc>>) -> bool {
    tokens_valid_after.is_some_and(|t| iat < t.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_revoked_by_tokens_valid_after() {
        let t: DateTime<Utc> = "2026-12-15T03:00:00.750Z".parse().unwrap();
        let s = t.timestamp();
        assert!(!session_revoked(s - 100, None));
        assert!(session_revoked(s - 1, Some(t)));
        // Token cấp ngay sau khi đổi mật khẩu, cùng giây: vẫn dùng được.
        assert!(!session_revoked(s, Some(t)));
        assert!(!session_revoked(s + 1, Some(t)));
        // Admin khoá / đặt lại mật khẩu: đầu giây kế tiếp → token cùng giây cũng bị thu hồi.
        let next: DateTime<Utc> = "2026-12-15T03:00:01Z".parse().unwrap();
        assert!(session_revoked(s, Some(next)));
        assert!(!session_revoked(s + 1, Some(next)));
    }

    #[test]
    fn pat_shape_and_scope() {
        let a = generate_pat();
        assert!(a.starts_with(PAT_PREFIX));
        assert_eq!(a.len(), PAT_PREFIX.len() + 64);
        assert!(a[PAT_PREFIX.len()..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, generate_pat());
        // Không trùng tiền tố với token Integration: extractor phân biệt PAT / JWT theo tiền tố.
        assert!(!generate_token().starts_with(PAT_PREFIX));

        assert!(scope_allows("read", &Method::GET));
        assert!(scope_allows("read", &Method::HEAD));
        for m in [Method::POST, Method::PATCH, Method::PUT, Method::DELETE] {
            assert!(!scope_allows("read", &m), "{m}");
            assert!(scope_allows("write", &m), "{m}");
        }
    }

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
