//! Xác thực 2 lớp của chính mình: POST /api/me/totp/{setup,enable,disable,recovery-codes}.
//! Xem design/plans/totp.md. Mọi thao tác cần phiên đăng nhập thật (không PAT). Secret chỉ trả ở bước setup;
//! mã khôi phục chỉ trả lúc tạo (DB giữ SHA-256).
use crate::audit::{self, Entry};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::totp;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

/// Secret chờ xác nhận hết hạn sau chừng này phút.
const PENDING_MINUTES: i32 = 10;

fn wrong_code() -> AppError {
    AppError::BadRequest("Mã xác thực không đúng.".to_owned())
}

// ----------------------------------------------------------------------
// Dùng chung với đăng nhập.

#[derive(Debug, PartialEq, Eq)]
pub enum SecondFactor {
    Totp,
    Recovery,
}

/// Kiểm và **tiêu** lớp thứ hai trong transaction `tx` (khoá dòng người dùng): mã TOTP (ghi bước đã dùng, không dùng lại
/// được) hoặc mã khôi phục (đánh dấu đã dùng). `None` khi sai hoặc tài khoản chưa bật TOTP.
pub async fn consume(
    tx: &mut PgConnection,
    user_id: Uuid,
    totp_code: Option<&str>,
    recovery_code: Option<&str>,
) -> AppResult<Option<SecondFactor>> {
    let row: Option<(Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT totp_secret, totp_last_step FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((Some(secret), last_step)) = row else {
        return Ok(None);
    };
    if let Some(code) = totp_code {
        let Some(step) = totp::verify(&secret, code, Utc::now().timestamp(), last_step) else {
            return Ok(None);
        };
        sqlx::query("UPDATE users SET totp_last_step = $2 WHERE id = $1")
            .bind(user_id)
            .bind(step)
            .execute(&mut *tx)
            .await?;
        return Ok(Some(SecondFactor::Totp));
    }
    if let Some(code) = recovery_code {
        let used = sqlx::query(
            "UPDATE totp_recovery_codes SET used_at = now() \
             WHERE id = (SELECT id FROM totp_recovery_codes WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL LIMIT 1)",
        )
        .bind(user_id)
        .bind(totp::hash_recovery_code(code))
        .execute(&mut *tx)
        .await?;
        if used.rows_affected() == 1 {
            return Ok(Some(SecondFactor::Recovery));
        }
    }
    Ok(None)
}

/// Xoá mã khôi phục cũ, tạo bộ mới; trả bản rõ (một lần).
async fn replace_recovery_codes(tx: &mut PgConnection, user_id: Uuid) -> AppResult<Vec<String>> {
    sqlx::query("DELETE FROM totp_recovery_codes WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    let codes = totp::generate_recovery_codes();
    let hashes: Vec<String> = codes.iter().map(|c| totp::hash_recovery_code(c)).collect();
    sqlx::query("INSERT INTO totp_recovery_codes (user_id, code_hash) SELECT $1, unnest($2::text[])")
        .bind(user_id)
        .bind(&hashes)
        .execute(&mut *tx)
        .await?;
    Ok(codes)
}

/// Tắt TOTP của `user_id`: xoá secret, bước đã dùng, secret chờ và mọi mã khôi phục. Trả false nếu chưa bật.
pub async fn clear(tx: &mut PgConnection, user_id: Uuid) -> AppResult<bool> {
    let cleared = sqlx::query(
        "UPDATE users SET totp_secret = NULL, totp_enabled_at = NULL, totp_last_step = NULL, \
           totp_pending_secret = NULL, totp_pending_expires_at = NULL, updated_at = now() \
         WHERE id = $1 AND totp_secret IS NOT NULL",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM totp_recovery_codes WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    Ok(cleared.rows_affected() == 1)
}

// ----------------------------------------------------------------------
// Handler.

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    secret: String,
    otpauth_uri: String,
    qr_svg: String,
    expires_at: DateTime<Utc>,
}

/// Bước 1: sinh secret chờ xác nhận (thay secret chờ cũ nếu có).
pub async fn setup(current: CurrentUser, State(state): State<AppState>) -> AppResult<Json<Setup>> {
    current.require_interactive()?;
    let secret = totp::generate_secret();
    let row: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "UPDATE users SET totp_pending_secret = $2, totp_pending_expires_at = now() + make_interval(mins => $3) \
         WHERE id = $1 AND totp_secret IS NULL RETURNING email, totp_pending_expires_at",
    )
    .bind(current.id)
    .bind(&secret)
    .bind(PENDING_MINUTES)
    .fetch_optional(&state.pool)
    .await?;
    let Some((email, expires_at)) = row else {
        return Err(AppError::Conflict("Tài khoản đã bật xác thực 2 lớp.".to_owned()));
    };
    let otpauth_uri = totp::otpauth_uri(&secret, &email);
    let qr_svg = totp::qr_svg(&otpauth_uri)?;
    Ok(Json(Setup {
        secret,
        otpauth_uri,
        qr_svg,
        expires_at,
    }))
}

#[derive(Deserialize)]
pub struct CodeBody {
    code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryCodes {
    recovery_codes: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct PendingRow {
    email: String,
    enabled: bool,
    pending_secret: Option<String>,
    pending_valid: bool,
}

/// Bước 2: nhập mã đầu tiên từ app → bật, trả 10 mã khôi phục.
pub async fn enable(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CodeBody>,
) -> AppResult<Json<RecoveryCodes>> {
    current.require_interactive()?;
    let mut tx = state.pool.begin().await?;
    let row: PendingRow = sqlx::query_as(
        "SELECT email, totp_secret IS NOT NULL AS enabled, totp_pending_secret AS pending_secret, \
           COALESCE(totp_pending_expires_at > now(), false) AS pending_valid \
         FROM users WHERE id = $1 FOR UPDATE",
    )
    .bind(current.id)
    .fetch_one(&mut *tx)
    .await?;
    if row.enabled {
        return Err(AppError::Conflict("Tài khoản đã bật xác thực 2 lớp.".to_owned()));
    }
    let Some(secret) = row.pending_secret.filter(|_| row.pending_valid) else {
        return Err(AppError::BadRequest(
            "Phiên thiết lập đã hết hạn, hãy bắt đầu lại.".to_owned(),
        ));
    };
    let step = totp::verify(&secret, &body.code, Utc::now().timestamp(), None).ok_or_else(wrong_code)?;
    sqlx::query(
        "UPDATE users SET totp_secret = totp_pending_secret, totp_enabled_at = now(), totp_last_step = $2, \
           totp_pending_secret = NULL, totp_pending_expires_at = NULL, updated_at = now() WHERE id = $1",
    )
    .bind(current.id)
    .bind(step)
    .execute(&mut *tx)
    .await?;
    let recovery_codes = replace_recovery_codes(&mut tx, current.id).await?;
    let entry = Entry::user(&current, "totp.enable", "user", current.id, &row.email);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(user = %current.id, "bật xác thực 2 lớp");
    Ok(Json(RecoveryCodes { recovery_codes }))
}

#[derive(Deserialize)]
pub struct DisableBody {
    password: String,
    code: String,
}

/// Mã 6 số (bỏ khoảng trắng) là TOTP, còn lại coi là mã khôi phục.
fn split_code(code: &str) -> (Option<&str>, Option<&str>) {
    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_digit()) {
        (Some(code), None)
    } else {
        (None, Some(code))
    }
}

/// Tắt: cần mật khẩu + một mã (TOTP hoặc mã khôi phục).
pub async fn disable(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<DisableBody>,
) -> AppResult<StatusCode> {
    current.require_interactive()?;
    let (email, hash): (String, String) = sqlx::query_as("SELECT email, password_hash FROM users WHERE id = $1")
        .bind(current.id)
        .fetch_one(&state.pool)
        .await?;
    let password = body.password.clone();
    let ok = tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !ok {
        return Err(AppError::BadRequest("Mật khẩu hiện tại không đúng.".to_owned()));
    }
    let mut tx = state.pool.begin().await?;
    let (totp_code, recovery_code) = split_code(&body.code);
    if consume(&mut tx, current.id, totp_code, recovery_code).await?.is_none() {
        return Err(wrong_code());
    }
    clear(&mut tx, current.id).await?;
    let entry = Entry::user(&current, "totp.disable", "user", current.id, email);
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    tracing::info!(user = %current.id, "tắt xác thực 2 lớp");
    Ok(StatusCode::NO_CONTENT)
}

/// Tạo lại mã khôi phục (cần một mã TOTP); mã cũ hết hiệu lực.
pub async fn regenerate_recovery_codes(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<CodeBody>,
) -> AppResult<Json<RecoveryCodes>> {
    current.require_interactive()?;
    let mut tx = state.pool.begin().await?;
    if consume(&mut tx, current.id, Some(&body.code), None).await? != Some(SecondFactor::Totp) {
        return Err(wrong_code());
    }
    let recovery_codes = replace_recovery_codes(&mut tx, current.id).await?;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(current.id)
        .fetch_one(&mut *tx)
        .await?;
    let entry = Entry::user(&current, "totp.recovery_regenerate", "user", current.id, email)
        .changes(json!({ "count": { "to": recovery_codes.len() } }));
    audit::record(&mut tx, &entry).await?;
    tx.commit().await?;
    Ok(Json(RecoveryCodes { recovery_codes }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_code_by_shape() {
        assert_eq!(split_code("123456"), (Some("123456"), None));
        assert_eq!(split_code("123 456"), (Some("123 456"), None));
        assert_eq!(split_code("abcde-fghjk"), (None, Some("abcde-fghjk")));
        assert_eq!(split_code("12345"), (None, Some("12345")));
    }
}
