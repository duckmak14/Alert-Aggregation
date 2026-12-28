-- Gửi cảnh báo qua Email và Webhook. Xem design/plans/outgoing-email-webhook.md.
-- Chỉ THÊM bảng: không xoá / đổi cột cũ, nên image cũ bỏ qua các bảng này.

CREATE TABLE notification_channels (
    id            UUID PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    kind          TEXT NOT NULL CHECK (kind IN ('email', 'webhook')),
    -- email: { "to": ["a@x", ...] } ; webhook: { "url": "https://..." }
    config        JSONB NOT NULL,
    -- Bí mật (HMAC của webhook), mã hoá AES-GCM bằng Channels:Secret. Không bao giờ trả ra API.
    secret_enc    BYTEA,
    min_severity  TEXT NOT NULL DEFAULT 'info' CHECK (min_severity IN ('info', 'warning', 'critical')),
    enabled       BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Route còn dùng kênh thì không xoá được kênh (giống Destination).
CREATE TABLE route_channels (
    route_id   UUID NOT NULL REFERENCES routes (id) ON DELETE CASCADE,
    channel_id UUID NOT NULL REFERENCES notification_channels (id) ON DELETE RESTRICT,
    PRIMARY KEY (route_id, channel_id)
);
CREATE INDEX route_channels_channel ON route_channels (channel_id);

-- Hàng đợi gửi: ghi trong cùng transaction với sự kiện timeline (groups writer), gửi bởi worker channels::dispatch.
CREATE TABLE channel_deliveries (
    id               BIGSERIAL PRIMARY KEY,
    alert_group_id   UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    channel_id       UUID NOT NULL REFERENCES notification_channels (id) ON DELETE CASCADE,
    event            TEXT NOT NULL CHECK (event IN ('opened', 'severity_raised', 'resolved')),
    -- skipped: kênh đã tắt lúc gửi.
    status           TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed', 'skipped')),
    attempts         INT NOT NULL DEFAULT 0,
    last_error       TEXT,
    next_attempt_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    claimed_until    TIMESTAMPTZ,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at          TIMESTAMPTZ
);
CREATE INDEX channel_deliveries_due ON channel_deliveries (next_attempt_at) WHERE status = 'pending';
CREATE INDEX channel_deliveries_group ON channel_deliveries (alert_group_id);
CREATE INDEX channel_deliveries_channel ON channel_deliveries (channel_id, status);
