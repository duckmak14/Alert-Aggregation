-- Storm summary (design/plans/storm-summary.md). Chỉ thêm cột / bảng, không xoá hay đổi kiểu cột nào.

-- Ngưỡng bão theo Destination: >= storm_threshold nhóm mới trong storm_window_minutes phút → nhóm mới tiếp theo vào bão.
-- 0 = tắt. Destination đang có nhận mặc định 10 / 5.
ALTER TABLE destinations
    ADD COLUMN storm_threshold      INT NOT NULL DEFAULT 10 CHECK (storm_threshold BETWEEN 0 AND 1000),
    ADD COLUMN storm_window_minutes INT NOT NULL DEFAULT 5  CHECK (storm_window_minutes BETWEEN 1 AND 60);

-- Một cơn bão của một Destination và tin tóm tắt của nó. Cột gửi tin giống group_messages.
CREATE TABLE storms (
    id                BIGSERIAL PRIMARY KEY,
    destination_id    UUID NOT NULL REFERENCES destinations (id) ON DELETE CASCADE,
    chat_id           BIGINT NOT NULL,
    message_thread_id BIGINT,
    started_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Lần cuối có nhóm mới vào bão; yên quá 10 phút thì hết bão (sweep).
    last_joined_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at          TIMESTAMPTZ,
    -- Đã hết bão, mọi nhóm đã resolve và tin tóm tắt đã sửa lần cuối: không gửi gì nữa.
    finished          BOOLEAN NOT NULL DEFAULT FALSE,
    message_id        BIGINT,
    rendered_hash     TEXT,
    dirty             BOOLEAN NOT NULL DEFAULT TRUE,
    version           BIGINT NOT NULL DEFAULT 1,
    claimed_until     TIMESTAMPTZ,
    next_attempt_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_edit_at      TIMESTAMPTZ,
    attempts          INT NOT NULL DEFAULT 0,
    last_error        TEXT,
    blocked           BOOLEAN NOT NULL DEFAULT FALSE,
    sent_at           TIMESTAMPTZ
);
-- Mỗi Destination có tối đa một cơn bão đang diễn ra.
CREATE UNIQUE INDEX ux_storms_active ON storms (destination_id) WHERE ended_at IS NULL;
CREATE INDEX ix_storms_due ON storms (next_attempt_at) WHERE dirty AND NOT blocked;

-- Nhóm nằm trong bão: không có tin gốc riêng, thể hiện trong tin tóm tắt. created_at để đếm nhóm mới theo Destination
-- (dòng cũ nhận giờ migrate: lần đếm đầu sau deploy chỉ tính nhóm cũng mới tạo trong cửa sổ, nên không bị đếm thừa).
ALTER TABLE group_messages
    ADD COLUMN storm_id   BIGINT REFERENCES storms (id) ON DELETE SET NULL,
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();
CREATE INDEX ix_group_messages_dest_created ON group_messages (destination_id, created_at);
CREATE INDEX ix_group_messages_storm ON group_messages (storm_id) WHERE storm_id IS NOT NULL;
