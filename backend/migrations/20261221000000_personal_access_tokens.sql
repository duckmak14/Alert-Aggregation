-- Personal Access Token (design/plans/personal-access-token.md). Thêm bảng mới; bảng cũ chỉ nới CHECK của
-- `audit_log.source` để nhận thêm `api` (thao tác làm bằng PAT). Không xoá / đổi kiểu cột nào.
-- Bản rõ của token không bao giờ được lưu: chỉ SHA-256 (hex) và 12 ký tự đầu để người dùng nhận ra.
CREATE TABLE personal_access_tokens (
    id           UUID        PRIMARY KEY,
    user_id      UUID        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name         TEXT        NOT NULL,
    token_hash   TEXT        NOT NULL UNIQUE,
    token_prefix TEXT        NOT NULL,
    scope        TEXT        NOT NULL CHECK (scope IN ('read', 'write')),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    last_used_at TIMESTAMPTZ,
    revoked_at   TIMESTAMPTZ
);

CREATE INDEX ix_personal_access_tokens_user ON personal_access_tokens (user_id) WHERE revoked_at IS NULL;

ALTER TABLE audit_log DROP CONSTRAINT audit_log_source_check;
ALTER TABLE audit_log ADD CONSTRAINT audit_log_source_check CHECK (source IN ('web', 'telegram', 'api'));
