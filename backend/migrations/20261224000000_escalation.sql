-- L2 giai đoạn 2: Escalation. Xem design/plans/l2-escalation.md.
-- Chỉ thêm bảng mới và cột NULL; không đổi dữ liệu cũ.
CREATE TABLE escalation_policies (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE,
    -- Số lượt lặp thêm sau khi chạy hết các bước.
    repeat_count INT NOT NULL CHECK (repeat_count BETWEEN 0 AND 5),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE escalation_steps (
    policy_id    UUID NOT NULL REFERENCES escalation_policies (id) ON DELETE CASCADE,
    position     INT  NOT NULL,
    -- Đích: người đang trực của một lịch, hoặc một người cụ thể (đúng một trong hai).
    schedule_id  UUID REFERENCES oncall_schedules (id) ON DELETE RESTRICT,
    user_id      UUID REFERENCES users (id),
    -- Chờ bao lâu sau bước này thì sang bước kế.
    wait_minutes INT  NOT NULL CHECK (wait_minutes BETWEEN 1 AND 1440),
    PRIMARY KEY (policy_id, position),
    CHECK ((schedule_id IS NULL) <> (user_id IS NULL))
);

CREATE INDEX ix_escalation_steps_schedule ON escalation_steps (schedule_id) WHERE schedule_id IS NOT NULL;

ALTER TABLE routes ADD COLUMN escalation_policy_id UUID REFERENCES escalation_policies (id) ON DELETE RESTRICT;

-- Tiến độ escalation của nhóm (do sweep ghi, dưới groups::lock):
--   escalation_step NULL                          = chưa chạy;
--   escalation_step, next_escalation_at có giá trị = chạy bước `escalation_step` (đếm từ 0) lúc `next_escalation_at`;
--   escalation_step có giá trị, next_escalation_at NULL = đã báo hết các bước, dừng.
ALTER TABLE alert_groups ADD COLUMN escalation_step INT;
ALTER TABLE alert_groups ADD COLUMN escalation_round INT;
ALTER TABLE alert_groups ADD COLUMN next_escalation_at TIMESTAMPTZ;

CREATE INDEX ix_alert_groups_escalation_due ON alert_groups (next_escalation_at) WHERE next_escalation_at IS NOT NULL;

-- Hàng đợi tin riêng từ bot tới người cần báo.
CREATE TABLE direct_messages (
    id                BIGSERIAL PRIMARY KEY,
    alert_group_id    UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    user_id           UUID NOT NULL REFERENCES users (id),
    telegram_user_id  BIGINT NOT NULL,
    timeline_entry_id BIGINT,
    -- pending | sent | skipped (nhóm đã rời Firing lúc gửi) | failed
    status            TEXT NOT NULL DEFAULT 'pending',
    attempts          INT  NOT NULL DEFAULT 0,
    next_attempt_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    claimed_until     TIMESTAMPTZ,
    last_error        TEXT,
    sent_at           TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ix_direct_messages_due ON direct_messages (next_attempt_at) WHERE status = 'pending';
CREATE INDEX ix_direct_messages_group ON direct_messages (alert_group_id);
