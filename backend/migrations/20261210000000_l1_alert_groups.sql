-- L1 giai đoạn 1 (Observe): Integration, Snapshot, Route, Alert Group, Timeline. Xem design/L1.md.
-- Bảng alerts / alert_events cũ (mỗi dòng một lần firing) được thay bằng mô hình mới: dữ liệu cũ bị bỏ.

DROP TABLE alert_events;
DROP TABLE alerts;

ALTER TABLE sources RENAME TO integrations;
ALTER TABLE integrations RENAME CONSTRAINT sources_pkey TO integrations_pkey;
ALTER TABLE integrations
    ADD COLUMN static_labels     JSONB NOT NULL DEFAULT '{}',
    ADD COLUMN last_heartbeat_at TIMESTAMPTZ;

-- Body webhook lưu nguyên văn trước khi xử lý (store-then-process); phát lại được.
CREATE TABLE snapshots (
    id             BIGSERIAL PRIMARY KEY,
    integration_id UUID NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    received_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    body           TEXT NOT NULL,
    group_key      TEXT,
    alert_count    INT,
    status         TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'processed', 'failed')),
    error          TEXT,
    processed_at   TIMESTAMPTZ
);

CREATE INDEX ix_snapshots_pending ON snapshots (id) WHERE status = 'pending';
CREATE INDEX ix_snapshots_integration ON snapshots (integration_id, id DESC);

CREATE TABLE routes (
    id                    UUID PRIMARY KEY,
    name                  TEXT NOT NULL UNIQUE,
    position              INT NOT NULL DEFAULT 100,
    matchers              TEXT[] NOT NULL DEFAULT '{}',
    group_by              TEXT[] NOT NULL DEFAULT '{alertname}',
    reopen_window_minutes INT NOT NULL DEFAULT 60 CHECK (reopen_window_minutes >= 0),
    is_default            BOOLEAN NOT NULL DEFAULT FALSE,
    enabled               BOOLEAN NOT NULL DEFAULT TRUE,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX ux_routes_default ON routes (is_default) WHERE is_default;

INSERT INTO routes (id, name, position, group_by, is_default)
VALUES (gen_random_uuid(), 'Mặc định', 1000000, '{alertname}', TRUE);

CREATE TABLE alert_groups (
    id                    UUID PRIMARY KEY,
    number                BIGINT NOT NULL UNIQUE,
    route_id              UUID REFERENCES routes (id) ON DELETE SET NULL,
    group_key             JSONB NOT NULL DEFAULT '{}',
    group_key_hash        TEXT NOT NULL,
    title                 TEXT NOT NULL,
    status                TEXT NOT NULL CHECK (status IN ('firing', 'acknowledged', 'snoozed', 'resolved')),
    status_before_resolve TEXT,
    resolved_by           TEXT CHECK (resolved_by IN ('system', 'user')),
    severity              TEXT NOT NULL DEFAULT 'warning' CHECK (severity IN ('critical', 'warning', 'info')),
    owner_id              UUID REFERENCES users (id) ON DELETE SET NULL,
    snoozed_until         TIMESTAMPTZ,
    reopen_count          INT NOT NULL DEFAULT 0,
    firing_count          INT NOT NULL DEFAULT 0,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at           TIMESTAMPTZ,
    last_alert_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Mỗi Route + Group key chỉ có một nhóm đang mở.
CREATE UNIQUE INDEX ux_alert_groups_open ON alert_groups (route_id, group_key_hash) WHERE status <> 'resolved';
CREATE INDEX ix_alert_groups_key ON alert_groups (route_id, group_key_hash, resolved_at DESC);
CREATE INDEX ix_alert_groups_status ON alert_groups (status, updated_at DESC);

CREATE TABLE alerts (
    id              UUID PRIMARY KEY,
    integration_id  UUID NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    fingerprint     TEXT NOT NULL,
    am_group_key    TEXT,
    alertname       TEXT NOT NULL,
    severity        TEXT,
    namespace       TEXT,
    instance        TEXT,
    status          TEXT NOT NULL CHECK (status IN ('firing', 'resolved')),
    resolved_reason TEXT CHECK (resolved_reason IN ('alertmanager', 'all_resolved', 'gone')),
    labels          JSONB NOT NULL DEFAULT '{}',
    annotations     JSONB NOT NULL DEFAULT '{}',
    generator_url   TEXT,
    starts_at       TIMESTAMPTZ NOT NULL,
    ends_at         TIMESTAMPTZ,
    first_seen_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    missing_since   TIMESTAMPTZ,
    alert_group_id  UUID REFERENCES alert_groups (id) ON DELETE SET NULL,
    UNIQUE (integration_id, fingerprint)
);

CREATE INDEX ix_alerts_group ON alerts (alert_group_id, status);
CREATE INDEX ix_alerts_am_group ON alerts (integration_id, am_group_key) WHERE status = 'firing';
CREATE INDEX ix_alerts_labels ON alerts USING GIN (labels);

CREATE TABLE alert_group_alerts (
    alert_group_id UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    alert_id       UUID NOT NULL REFERENCES alerts (id) ON DELETE CASCADE,
    added_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (alert_group_id, alert_id)
);

CREATE TABLE timeline_entries (
    id             BIGSERIAL PRIMARY KEY,
    alert_group_id UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    kind           TEXT NOT NULL,
    loud           BOOLEAN NOT NULL DEFAULT FALSE,
    actor_id       UUID REFERENCES users (id) ON DELETE SET NULL,
    detail         JSONB NOT NULL DEFAULT '{}'
);

CREATE INDEX ix_timeline_group ON timeline_entries (alert_group_id, id);
