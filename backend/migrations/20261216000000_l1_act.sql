-- L1 giai đoạn 3 "Act": nút thao tác trong Telegram, liên kết tài khoản, ack timeout, Reminder.
-- Chỉ thêm cột / bảng; không xoá, không đổi kiểu cột cũ. Cột mới đều cho phép NULL hoặc có mặc định.

-- Tài khoản Telegram (from.id) đã liên kết; một Telegram user chỉ gắn với một tài khoản.
ALTER TABLE users ADD COLUMN telegram_user_id BIGINT UNIQUE;

-- Mã liên kết một lần (nhắn `/link <mã>` cho bot). Chỉ lưu SHA-256 của mã.
CREATE TABLE telegram_link_codes (
    code_hash  TEXT PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX ix_telegram_link_codes_user ON telegram_link_codes (user_id);

-- Offset của getUpdates (một dòng duy nhất), để đổi replica poll không xử lý lại update cũ.
CREATE TABLE telegram_poll_state (
    id            BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (id),
    update_offset BIGINT NOT NULL DEFAULT 0
);
INSERT INTO telegram_poll_state (id) VALUES (TRUE);

-- NULL = tắt (mặc định, giữ hành vi cũ).
ALTER TABLE routes
    ADD COLUMN ack_timeout_minutes INT CHECK (ack_timeout_minutes BETWEEN 1 AND 10080),
    ADD COLUMN reminder_minutes    INT CHECK (reminder_minutes BETWEEN 1 AND 10080);

ALTER TABLE alert_groups
    ADD COLUMN acked_at         TIMESTAMPTZ,
    ADD COLUMN reminders_sent   INT NOT NULL DEFAULT 0,
    ADD COLUMN next_reminder_at TIMESTAMPTZ;
