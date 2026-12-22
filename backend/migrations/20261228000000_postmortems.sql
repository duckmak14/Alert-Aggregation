-- L3 giai đoạn 3: Sau sự cố — postmortem, việc cần làm, thời điểm bắt đầu sự cố.
-- Xem design/L3.md, design/plans/l3-postmortem.md. Chỉ thêm bảng mới và một cột NULL cho incidents; không đổi dữ liệu cũ.

-- Thời điểm sự cố bắt đầu (tính MTTA / MTTR). Khai báo: nhóm gắn sớm nhất, không có nhóm thì declared_at.
ALTER TABLE incidents ADD COLUMN started_at TIMESTAMPTZ;

UPDATE incidents i
SET started_at = LEAST(i.declared_at,
                       COALESCE((SELECT MIN(g.created_at) FROM alert_groups g WHERE g.incident_id = i.id), i.declared_at));

-- Tối đa một postmortem cho mỗi Incident.
CREATE TABLE postmortems (
    incident_id     UUID PRIMARY KEY REFERENCES incidents (id) ON DELETE CASCADE,
    summary         TEXT NOT NULL DEFAULT '',
    impact          TEXT NOT NULL DEFAULT '',
    root_cause      TEXT NOT NULL DEFAULT '',
    what_went_well  TEXT NOT NULL DEFAULT '',
    what_went_wrong TEXT NOT NULL DEFAULT '',
    status          TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'published')),
    created_by      UUID REFERENCES users (id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_by      UUID REFERENCES users (id) ON DELETE SET NULL,
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at    TIMESTAMPTZ
);

-- Việc cần làm sau sự cố.
CREATE TABLE postmortem_actions (
    id          UUID PRIMARY KEY,
    incident_id UUID NOT NULL REFERENCES postmortems (incident_id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    owner_id    UUID REFERENCES users (id) ON DELETE SET NULL,
    due_date    DATE,
    done_at     TIMESTAMPTZ,
    created_by  UUID REFERENCES users (id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ix_postmortem_actions_incident ON postmortem_actions (incident_id, created_at);
CREATE INDEX ix_postmortem_actions_owner ON postmortem_actions (owner_id) WHERE done_at IS NULL;
