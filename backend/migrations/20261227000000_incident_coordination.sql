-- L3 giai đoạn 2 "Phối hợp" (design/plans/l3-coordination.md).
-- Chỉ thêm bảng / cột và nới ràng buộc NOT NULL của direct_messages.alert_group_id; không xoá, không đổi kiểu dữ liệu.

-- Người hỗ trợ của Incident.
CREATE TABLE incident_responders (
    incident_id    UUID NOT NULL REFERENCES incidents (id) ON DELETE CASCADE,
    user_id        UUID NOT NULL REFERENCES users (id),
    added_by       UUID REFERENCES users (id),
    -- user (thêm theo người) | schedule (người đang trực của lịch lúc thêm) | self (tự tham gia)
    via            TEXT NOT NULL DEFAULT 'user',
    schedule_id    UUID REFERENCES oncall_schedules (id) ON DELETE SET NULL,
    schedule_name  TEXT,
    added_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    joined_at      TIMESTAMPTZ,
    PRIMARY KEY (incident_id, user_id)
);

-- Tin riêng: thêm loại "báo người hỗ trợ Incident" bên cạnh tin escalation của Alert Group.
ALTER TABLE direct_messages ALTER COLUMN alert_group_id DROP NOT NULL;
ALTER TABLE direct_messages ADD COLUMN incident_id UUID REFERENCES incidents (id) ON DELETE CASCADE;
-- message_id của tin đã gửi: nút "Tham gia" phải nằm đúng trên tin này.
ALTER TABLE direct_messages ADD COLUMN message_id BIGINT;
ALTER TABLE direct_messages ADD CONSTRAINT ck_direct_messages_target
    CHECK ((alert_group_id IS NULL) <> (incident_id IS NULL));
CREATE INDEX ix_direct_messages_incident ON direct_messages (incident_id) WHERE incident_id IS NOT NULL;
