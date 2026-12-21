-- L2 giai đoạn 1: Lịch trực. Xem design/plans/l2-oncall-schedule.md.
-- Chỉ thêm bảng mới và một cột NULL cho routes; không đổi dữ liệu cũ.
CREATE TABLE oncall_schedules (
    id              UUID PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    -- Độ dài một ca, tính theo ngày.
    shift_days      INT  NOT NULL CHECK (shift_days BETWEEN 1 AND 28),
    -- Giờ bàn giao và ngày bắt đầu vòng xoay, theo giờ Việt Nam (UTC+7).
    handoff_time    TIME NOT NULL,
    start_date      DATE NOT NULL,
    -- Cache người đang trực, do sweep / thao tác sửa lịch cập nhật (dưới groups::lock). NULL = chưa ai trực.
    current_user_id UUID REFERENCES users (id),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE oncall_schedule_members (
    schedule_id UUID NOT NULL REFERENCES oncall_schedules (id) ON DELETE CASCADE,
    position    INT  NOT NULL,
    user_id     UUID NOT NULL REFERENCES users (id),
    PRIMARY KEY (schedule_id, position),
    UNIQUE (schedule_id, user_id)
);

CREATE TABLE oncall_overrides (
    id          UUID PRIMARY KEY,
    schedule_id UUID NOT NULL REFERENCES oncall_schedules (id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users (id),
    starts_at   TIMESTAMPTZ NOT NULL,
    ends_at     TIMESTAMPTZ NOT NULL,
    created_by  UUID NOT NULL REFERENCES users (id),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (ends_at > starts_at)
);

CREATE INDEX ix_oncall_overrides_schedule ON oncall_overrides (schedule_id, ends_at);

ALTER TABLE routes ADD COLUMN oncall_schedule_id UUID REFERENCES oncall_schedules (id) ON DELETE RESTRICT;
