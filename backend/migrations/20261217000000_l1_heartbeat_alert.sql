-- L1 giai đoạn 4: Internal alert khi mất Heartbeat.
-- Chỉ nới ràng buộc: thêm lý do resolve 'heartbeat' (alert nội bộ HeartbeatLost tự resolve khi Heartbeat quay lại).
-- Không thêm / xoá cột, không đổi dữ liệu.
ALTER TABLE alerts DROP CONSTRAINT alerts_resolved_reason_check;
ALTER TABLE alerts ADD CONSTRAINT alerts_resolved_reason_check
    CHECK (resolved_reason IN ('alertmanager', 'all_resolved', 'gone', 'heartbeat'));
