//! Lỗi API → JSON `{ status, message }` (frontend đọc `message`).
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug)]
pub enum AppError {
    BadRequest(String),
    Unauthorized(String),
    Forbidden,
    /// 403 với thông báo riêng (ví dụ token chỉ đọc).
    Denied(String),
    NotFound(String),
    Conflict(String),
    /// Còn mật khẩu tạm: mọi API trừ `/auth/me`, `/me/password` trả 403 với `code` để frontend chuyển màn đổi mật khẩu.
    MustChangePassword,
    /// Mật khẩu đúng nhưng tài khoản đã bật TOTP và chưa gửi mã: 401 với `code` để web hiện ô nhập mã.
    TotpRequired,
    /// 502: hệ thống bên ngoài (Alertmanager) lỗi; thông báo đã bỏ thông tin nhạy cảm.
    Upstream(String),
    Internal(anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            AppError::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "Bạn không có quyền thực hiện thao tác này.".to_owned(),
            ),
            AppError::Denied(m) => (StatusCode::FORBIDDEN, m),
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, m),
            AppError::Conflict(m) => (StatusCode::CONFLICT, m),
            AppError::Upstream(m) => (StatusCode::BAD_GATEWAY, m),
            AppError::MustChangePassword => {
                let message = "Cần đổi mật khẩu trước khi tiếp tục.";
                let body = json!({ "status": 403, "message": message, "code": "must_change_password" });
                return (StatusCode::FORBIDDEN, Json(body)).into_response();
            }
            AppError::TotpRequired => {
                let message = "Nhập mã xác thực 2 lớp.";
                let body = json!({ "status": 401, "message": message, "code": "totp_required" });
                return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
            }
            AppError::Internal(error) => {
                tracing::error!(error = ?error, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "Lỗi hệ thống.".to_owned())
            }
        };
        (status, Json(json!({ "status": status.as_u16(), "message": message }))).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        if matches!(error, sqlx::Error::RowNotFound) {
            return AppError::NotFound("Không tìm thấy.".to_owned());
        }
        if let sqlx::Error::Database(db) = &error
            && db.is_unique_violation()
        {
            return AppError::Conflict("Dữ liệu đã tồn tại.".to_owned());
        }
        AppError::Internal(error.into())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(error: anyhow::Error) -> Self {
        AppError::Internal(error)
    }
}
