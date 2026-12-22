-- L3 giai đoạn 1: Incident cơ bản. Xem design/L3.md, design/plans/l3-incident.md.
-- Chỉ thêm bảng mới và cột NULL cho alert_groups; không đổi dữ liệu cũ.

CREATE TABLE incidents (
    id             UUID PRIMARY KEY,
    -- Hiển thị INC-N; cấp bằng MAX(number) + 1 dưới groups::lock.
    number         BIGINT NOT NULL UNIQUE,
    title          TEXT NOT NULL,
    severity       TEXT NOT NULL CHECK (severity IN ('sev1', 'sev2', 'sev3', 'sev4')),
    status         TEXT NOT NULL CHECK (status IN ('investigating', 'identified', 'monitoring', 'resolved')),
    -- Ảnh hưởng / tóm tắt, người viết.
    summary        TEXT NOT NULL DEFAULT '',
    commander_id   UUID REFERENCES users (id) ON DELETE SET NULL,
    -- Nơi gửi tin Telegram của Incident; NULL = không gửi.
    destination_id UUID REFERENCES destinations (id) ON DELETE SET NULL,
    declared_by    UUID REFERENCES users (id) ON DELETE SET NULL,
    declared_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at    TIMESTAMPTZ,
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ix_incidents_declared ON incidents (declared_at DESC);

-- Timeline của Incident. loud = gửi reply Telegram.
CREATE TABLE incident_events (
    id          BIGSERIAL PRIMARY KEY,
    incident_id UUID NOT NULL REFERENCES incidents (id) ON DELETE CASCADE,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    kind        TEXT NOT NULL,
    loud        BOOLEAN NOT NULL DEFAULT FALSE,
    actor_id    UUID REFERENCES users (id) ON DELETE SET NULL,
    detail      JSONB NOT NULL DEFAULT '{}'
);

CREATE INDEX ix_incident_events_incident ON incident_events (incident_id, id);

-- Tin gốc của Incident trên một Destination (cột gửi tin như group_messages).
CREATE TABLE incident_messages (
    id                 BIGSERIAL PRIMARY KEY,
    incident_id        UUID NOT NULL REFERENCES incidents (id) ON DELETE CASCADE,
    destination_id     UUID REFERENCES destinations (id) ON DELETE SET NULL,
    chat_id            BIGINT NOT NULL,
    message_thread_id  BIGINT,
    message_id         BIGINT,
    rendered_hash      TEXT,
    dirty              BOOLEAN NOT NULL DEFAULT TRUE,
    version            BIGINT NOT NULL DEFAULT 1,
    claimed_until      TIMESTAMPTZ,
    last_event_id_sent BIGINT NOT NULL DEFAULT 0,
    attempts           INT NOT NULL DEFAULT 0,
    next_attempt_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    blocked            BOOLEAN NOT NULL DEFAULT FALSE,
    last_error         TEXT,
    sent_at            TIMESTAMPTZ,
    updated_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (incident_id, destination_id)
);

CREATE INDEX ix_incident_messages_due ON incident_messages (next_attempt_at) WHERE dirty AND NOT blocked;

-- Một Alert Group thuộc tối đa một Incident.
ALTER TABLE alert_groups ADD COLUMN incident_id UUID REFERENCES incidents (id) ON DELETE SET NULL;
CREATE INDEX ix_alert_groups_incident ON alert_groups (incident_id) WHERE incident_id IS NOT NULL;
