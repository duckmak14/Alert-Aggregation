-- Xác thực 2 lớp bằng TOTP (design/plans/totp.md). Chỉ thêm cột / bảng, không xoá hay đổi kiểu cột nào.
-- `totp_secret` phải đọc lại được để tính mã nên lưu bản rõ (base32); không bao giờ trả qua API sau bước bật, không log.
ALTER TABLE users
    ADD COLUMN totp_secret             TEXT,
    ADD COLUMN totp_enabled_at         TIMESTAMPTZ,
    ADD COLUMN totp_last_step          BIGINT,
    ADD COLUMN totp_pending_secret     TEXT,
    ADD COLUMN totp_pending_expires_at TIMESTAMPTZ;

-- Mã khôi phục dùng một lần: chỉ lưu SHA-256 của mã đã chuẩn hoá.
CREATE TABLE totp_recovery_codes (
    id         BIGSERIAL   PRIMARY KEY,
    user_id    UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    code_hash  TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    used_at    TIMESTAMPTZ
);

CREATE INDEX ix_totp_recovery_codes_user ON totp_recovery_codes (user_id) WHERE used_at IS NULL;
