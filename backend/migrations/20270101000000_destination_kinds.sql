-- Destination nhiều loại: telegram | email | webhook | msteams. Xem design/plans/destination-kinds.md.
-- Chỉ THÊM cột và CHÉP dữ liệu: notification_channels, route_channels, channel_deliveries.channel_id vẫn giữ để image cũ
-- còn chạy (rollback được). Xoá chúng ở một migration sau.

ALTER TABLE destinations
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'telegram' CHECK (kind IN ('telegram', 'email', 'webhook', 'msteams')),
    -- email: { "to": [...] } ; webhook: { "url": "https://..." } ; telegram / msteams: {}
    ADD COLUMN config JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- webhook: secret HMAC; msteams: URL của flow Workflows. Mã hoá AES-GCM bằng Channels:Secret, không trả ra API.
    ADD COLUMN secret_enc BYTEA,
    ALTER COLUMN chat_id DROP NOT NULL;

-- Chỉ Telegram có chat / topic, và Telegram luôn có chat.
ALTER TABLE destinations ADD CONSTRAINT destinations_kind_target CHECK (
    (kind = 'telegram') = (chat_id IS NOT NULL) AND (kind = 'telegram' OR message_thread_id IS NULL));

-- Kênh cũ thành Destination cùng id. Trùng tên với Destination có sẵn thì thêm hậu tố.
INSERT INTO destinations (id, name, kind, config, secret_enc, min_severity, enabled, created_at, updated_at)
SELECT c.id,
       CASE WHEN EXISTS (SELECT 1 FROM destinations d WHERE d.name = c.name)
            THEN c.name || ' (' || c.kind || ' ' || left(c.id::text, 8) || ')'
            ELSE c.name END,
       c.kind, c.config, c.secret_enc, c.min_severity, c.enabled, c.created_at, c.updated_at
FROM notification_channels c;

-- Route dùng kênh → Route dùng Destination đó, xếp sau các Destination đã có.
INSERT INTO route_destinations (route_id, destination_id, position)
SELECT rc.route_id, rc.channel_id,
       COALESCE((SELECT MAX(rd.position) FROM route_destinations rd WHERE rd.route_id = rc.route_id), -1)
         + ROW_NUMBER() OVER (PARTITION BY rc.route_id ORDER BY rc.channel_id)
FROM route_channels rc
ON CONFLICT DO NOTHING;

-- Hàng đợi gửi theo sự kiện gắn với Destination.
ALTER TABLE channel_deliveries
    ADD COLUMN destination_id UUID REFERENCES destinations (id) ON DELETE CASCADE,
    ALTER COLUMN channel_id DROP NOT NULL;
UPDATE channel_deliveries SET destination_id = channel_id;
CREATE INDEX channel_deliveries_destination ON channel_deliveries (destination_id, status);
