-- Personal Access Token (design/plans/personal-access-token.md). Chỉ thêm bảng mới, không đụng bảng cũ.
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
