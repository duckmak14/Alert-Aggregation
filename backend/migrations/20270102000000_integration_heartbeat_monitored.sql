-- Tuỳ chọn "Theo dõi heartbeat" cho từng Integration (design/plans/heartbeat-monitor-option.md).
-- Chỉ thêm cột: Integration đang có vẫn được theo dõi như cũ.
ALTER TABLE integrations
    ADD COLUMN heartbeat_monitored BOOLEAN NOT NULL DEFAULT TRUE;
