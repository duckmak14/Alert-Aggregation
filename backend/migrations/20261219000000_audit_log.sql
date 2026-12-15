-- Audit log: thay đổi cấu hình và tài khoản, ghi cùng transaction với thay đổi. Xem design/plans/audit-log.md.
-- Chỉ thêm bảng mới; không đụng bảng cũ.
CREATE TABLE audit_log (
    id           BIGSERIAL PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- NULL khi đăng nhập sai với email không tồn tại. Tài khoản không xoá được, SET NULL chỉ để an toàn.
    actor_id     UUID REFERENCES users (id) ON DELETE SET NULL,
    -- Email người làm, chép lúc ghi.
    actor_label  TEXT NOT NULL,
    source       TEXT NOT NULL CHECK (source IN ('web', 'telegram')),
    action       TEXT NOT NULL,
    target_type  TEXT NOT NULL,
    target_id    TEXT,
    -- Tên đối tượng, chép lúc ghi (đối tượng có thể đã bị xoá).
    target_label TEXT,
    -- { "<trường>": { "from": ..., "to": ... } }; không bao giờ chứa bí mật.
    changes      JSONB NOT NULL DEFAULT '{}'
);

CREATE INDEX ix_audit_log_at ON audit_log (at DESC);
CREATE INDEX ix_audit_log_target ON audit_log (target_type, target_id, at DESC);
CREATE INDEX ix_audit_log_actor ON audit_log (actor_id, at DESC);
