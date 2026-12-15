-- Quản lý người dùng trên web: khoá tài khoản, bắt đổi mật khẩu tạm, đăng xuất mọi phiên, lần đăng nhập cuối.
-- Chỉ thêm cột (cho phép NULL hoặc có mặc định); không xoá, không đổi kiểu, không đổi dữ liệu cũ:
-- tài khoản hiện có vẫn hoạt động và không bị bắt đổi mật khẩu.
ALTER TABLE users
    ADD COLUMN disabled_at          TIMESTAMPTZ,
    ADD COLUMN must_change_password BOOLEAN NOT NULL DEFAULT false,
    -- Token (JWT) cấp trước thời điểm này không còn hiệu lực: đặt lại mật khẩu, khoá, tự đổi mật khẩu.
    ADD COLUMN tokens_valid_after   TIMESTAMPTZ,
    ADD COLUMN last_login_at        TIMESTAMPTZ,
    ADD COLUMN updated_at           TIMESTAMPTZ NOT NULL DEFAULT now();
