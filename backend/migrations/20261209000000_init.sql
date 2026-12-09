-- Khởi tạo: người dùng, nguồn Alertmanager, cảnh báo và lịch sử nhận.

CREATE TABLE users (
    id            UUID PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    display_name  TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    roles         TEXT[] NOT NULL DEFAULT '{User}',
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Mỗi Alertmanager (cluster OpenShift, cụm VM...) là một nguồn, gửi webhook bằng token riêng (lưu dạng SHA-256).
CREATE TABLE sources (
    id               UUID PRIMARY KEY,
    name             TEXT NOT NULL UNIQUE,
    kind             TEXT NOT NULL DEFAULT 'other' CHECK (kind IN ('openshift', 'vm', 'other')),
    cluster          TEXT,
    environment      TEXT,
    description      TEXT,
    token_hash       TEXT NOT NULL UNIQUE,
    enabled          BOOLEAN NOT NULL DEFAULT TRUE,
    last_received_at TIMESTAMPTZ,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Một dòng = một lần firing của một alert (fingerprint + startsAt). Alertmanager gửi lại theo repeat_interval → upsert.
-- Trường chưa chốt nằm nguyên trong labels / annotations (JSONB); vài label hay lọc được tách thành cột.
CREATE TABLE alerts (
    id               UUID PRIMARY KEY,
    source_id        UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    fingerprint      TEXT NOT NULL,
    alertname        TEXT NOT NULL,
    severity         TEXT,
    namespace        TEXT,
    instance         TEXT,
    status           TEXT NOT NULL CHECK (status IN ('firing', 'resolved')),
    labels           JSONB NOT NULL DEFAULT '{}',
    annotations      JSONB NOT NULL DEFAULT '{}',
    generator_url    TEXT,
    starts_at        TIMESTAMPTZ NOT NULL,
    ends_at          TIMESTAMPTZ,
    last_received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (source_id, fingerprint, starts_at)
);

CREATE INDEX ix_alerts_status_received ON alerts (status, last_received_at DESC);
CREATE INDEX ix_alerts_severity ON alerts (severity);
CREATE INDEX ix_alerts_alertname ON alerts (alertname);
CREATE INDEX ix_alerts_namespace ON alerts (namespace);
CREATE INDEX ix_alerts_labels ON alerts USING GIN (labels);

-- Mỗi lần webhook chạm vào một alert: dựng dòng thời gian firing → resolved.
CREATE TABLE alert_events (
    id          BIGSERIAL PRIMARY KEY,
    alert_id    UUID NOT NULL REFERENCES alerts (id) ON DELETE CASCADE,
    status      TEXT NOT NULL,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ix_alert_events_alert ON alert_events (alert_id, received_at DESC);
