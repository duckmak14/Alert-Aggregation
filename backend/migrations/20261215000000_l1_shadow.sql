-- L1 giai đoạn 2 (Shadow): gửi Alert Group sang Telegram. Xem design/L1.md, design/plans/l1-shadow.md.
-- Chỉ thêm bảng / cột nullable, không xoá hay đổi kiểu cột cũ.

-- Nơi nhận tin: một chat Telegram (có thể kèm topic của supergroup).
CREATE TABLE destinations (
    id                UUID PRIMARY KEY,
    name              TEXT NOT NULL UNIQUE,
    chat_id           BIGINT NOT NULL,
    message_thread_id BIGINT,
    enabled           BOOLEAN NOT NULL DEFAULT TRUE,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Route còn dùng Destination thì không xoá được Destination.
ALTER TABLE routes ADD COLUMN destination_id UUID REFERENCES destinations (id) ON DELETE RESTRICT;

-- Một tin gốc (root message) cho mỗi cặp Alert Group + Destination; dispatcher đối chiếu theo trạng thái mong muốn.
CREATE TABLE group_messages (
    id                    BIGSERIAL PRIMARY KEY,
    alert_group_id        UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    destination_id        UUID REFERENCES destinations (id) ON DELETE SET NULL,
    -- Chép lúc tạo: tin gắn cố định với nơi gửi, đổi Destination của Route không chuyển tin cũ.
    chat_id               BIGINT NOT NULL,
    message_thread_id     BIGINT,
    message_id            BIGINT,
    rendered_hash         TEXT,
    dirty                 BOOLEAN NOT NULL DEFAULT TRUE,
    version               BIGINT NOT NULL DEFAULT 1,
    claimed_until         TIMESTAMPTZ,
    last_timeline_id_sent BIGINT NOT NULL DEFAULT 0,
    attempts              INT NOT NULL DEFAULT 0,
    next_attempt_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    blocked               BOOLEAN NOT NULL DEFAULT FALSE,
    last_error            TEXT,
    sent_at               TIMESTAMPTZ,
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (alert_group_id, destination_id)
);

CREATE INDEX ix_group_messages_due ON group_messages (next_attempt_at) WHERE dirty AND NOT blocked;
CREATE INDEX ix_group_messages_destination ON group_messages (destination_id);
