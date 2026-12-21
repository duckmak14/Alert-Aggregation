-- L2 giai đoạn 3: Silence sync. Xem design/plans/l2-silence-sync.md.
-- Chỉ thêm bảng mới và cột NULL / có mặc định cho integrations; không đổi dữ liệu cũ.

-- Cách backend gọi API Alertmanager của Integration. URL NULL = Integration không có Silence.
-- Token bearer KHÔNG lưu ở đây: đọc từ biến môi trường Alertmanager__Tokens__<alertmanager_token_key>.
ALTER TABLE integrations ADD COLUMN alertmanager_url TEXT;
ALTER TABLE integrations ADD COLUMN alertmanager_auth TEXT NOT NULL DEFAULT 'none'
    CHECK (alertmanager_auth IN ('none', 'bearer'));
ALTER TABLE integrations ADD COLUMN alertmanager_token_key TEXT;
ALTER TABLE integrations ADD COLUMN silence_sync_at TIMESTAMPTZ;
ALTER TABLE integrations ADD COLUMN silence_sync_error TEXT;

-- Silence trên Alertmanager: do app tạo (alert_group_id có giá trị) hoặc đọc về khi đồng bộ (tạo ngoài app).
CREATE TABLE am_silences (
    integration_id     UUID NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    silence_id         TEXT NOT NULL,
    -- [{ name, value, isRegex, isEqual }] như API v2 của Alertmanager.
    matchers           JSONB NOT NULL,
    starts_at          TIMESTAMPTZ NOT NULL,
    ends_at            TIMESTAMPTZ NOT NULL,
    -- active | pending | expired (theo Alertmanager).
    state              TEXT NOT NULL,
    created_by         TEXT NOT NULL DEFAULT '',
    comment            TEXT NOT NULL DEFAULT '',
    alert_group_id     UUID REFERENCES alert_groups (id) ON DELETE SET NULL,
    created_by_user_id UUID REFERENCES users (id),
    synced_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (integration_id, silence_id)
);

CREATE INDEX ix_am_silences_group ON am_silences (alert_group_id) WHERE alert_group_id IS NOT NULL;
CREATE INDEX ix_am_silences_active ON am_silences (integration_id) WHERE state = 'active';
