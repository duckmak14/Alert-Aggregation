# Plan — Xác thực 2 lớp bằng TOTP

Nhánh code `feat/totp` (đã cắt từ `main`). Mức **Lớn**: có migration, chạm đăng nhập và quyền Admin, thêm dependency.
**Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Hiện đăng nhập web chỉ cần email + mật khẩu. Ai lộ mật khẩu là vào được, kể cả tài khoản Admin (sửa Route, đổi token
Integration, tạo Token API). TOTP thêm lớp thứ hai: mã 6 số đổi mỗi 30 giây trên app điện thoại (Google Authenticator,
Microsoft Authenticator, 2FAS…), chạy offline, không cần hệ thống ngoài.

Trong phạm vi:
- Mỗi người tự bật / tắt TOTP cho tài khoản của mình trên web (quét QR).
- Đăng nhập khi đã bật: email + mật khẩu, rồi nhập mã 6 số (hoặc một mã khôi phục).
- 10 **mã khôi phục** dùng một lần, khi mất điện thoại.
- Admin gỡ TOTP cho người khác (người đó mất cả điện thoại lẫn mã khôi phục).

Ngoài phạm vi: OIDC (plan riêng); WebAuthn / passkey; gửi mã qua SMS / email / Telegram; giới hạn tần suất chung cho mọi API.

## 2. Bật / tắt TOTP

1. Menu tài khoản → **Xác thực 2 lớp** → **Bật**: server sinh secret 160 bit, lưu tạm (`totp_pending_secret`, hết hạn sau
   10 phút), trả QR (SVG) + secret dạng base32 để nhập tay.
2. Người dùng quét QR, nhập mã đầu tiên. Đúng thì secret chuyển thành chính thức, server trả **10 mã khôi phục** (hiện một lần,
   có nút chép / tải về `.txt`).
3. **Tắt**: nhập mật khẩu + một mã (TOTP hoặc mã khôi phục).
4. **Tạo lại mã khôi phục**: nhập một mã TOTP; mã cũ hết hiệu lực.

Bật / tắt / tạo lại mã không đăng xuất các phiên khác (Q5).

## 3. Đăng nhập

Vẫn một endpoint `POST /api/auth/login`, thêm hai trường tuỳ chọn `totpCode`, `recoveryCode` (Q2):
- Mật khẩu đúng, tài khoản đã bật TOTP, không gửi mã → **401** kèm `code: "totp_required"`. Web hiện ô "Mã xác thực" và gửi
  lại email + mật khẩu + mã. Không có token trung gian nào.
- Mã sai → 401 "Mã xác thực không đúng.", ghi `auth.login_failed` lý do `wrong_totp`.
- Thứ tự kiểm giữ như hiện nay: sai mật khẩu báo chung "Email hoặc mật khẩu không đúng", chỉ khi mật khẩu đúng mới nói tới TOTP.

Chống dò mã:
- Chấp nhận lệch ±1 bước (±30 giây). Mỗi mã chỉ dùng được một lần: lưu bước đã dùng cuối (`totp_last_step`), mã cùng bước
  hoặc bước cũ hơn bị từ chối.
- **Khoá tạm:** 5 lần sai mã TOTP / mã khôi phục trong 15 phút → từ chối đăng nhập tài khoản đó 15 phút (401 "Nhập sai mã quá
  nhiều lần, thử lại sau 15 phút.", lý do `totp_locked`). Đếm bằng các dòng `auth.login_failed` sẵn có trong `audit_log`,
  không thêm bảng (Q4).
- Mã khôi phục: so SHA-256, dùng xong đánh dấu `used_at`. Đăng nhập bằng mã khôi phục ghi `auth.login` kèm
  `recoveryCode: true`, và web nhắc "còn N mã".

Không đổi: JWT, `tokens_valid_after`, mật khẩu tạm (vẫn phải đổi mật khẩu trước), Token API (chỉ tạo được sau khi đã đăng
nhập đủ hai lớp; gọi API bằng PAT không hỏi TOTP), liên kết Telegram.

## 4. Admin

- Màn **Người dùng**: cột "2FA" (đã bật / —), menu dòng thêm **Gỡ 2FA** (hỏi xác nhận). Gỡ xong người đó đăng nhập chỉ bằng
  mật khẩu và tự bật lại. Admin không tự gỡ cho chính mình bằng đường này (dùng menu tài khoản). Cần phiên đăng nhập thật, không
  dùng PAT (như các API `/api/users*` khác).
- Chưa bắt buộc TOTP cho ai (Q3).

## 5. Lưu trữ — một migration mới, chỉ thêm

`YYYYMMDDHHMMSS_totp.sql`:
- `users` thêm cột: `totp_secret TEXT`, `totp_enabled_at TIMESTAMPTZ`, `totp_last_step BIGINT`, `totp_pending_secret TEXT`,
  `totp_pending_expires_at TIMESTAMPTZ`.
- Bảng `totp_recovery_codes (id, user_id → users ON DELETE CASCADE, code_hash TEXT, created_at, used_at)`.
- Không xoá / đổi kiểu cột nào.

Secret TOTP phải đọc lại được để tính mã, nên **không hash được**. Mặc định lưu bản rõ trong DB (Q1): không bao giờ trả lại qua
API sau bước bật, không log, không ghi Audit log. Lộ DB thì lộ lớp thứ hai, nhưng mật khẩu vẫn là bcrypt.

## 6. Mã nguồn và dependency (Q6)

- Backend thêm `hmac` + `sha1` (RustCrypto, cùng họ với `sha2` đang dùng) để tự viết TOTP theo RFC 6238 (~40 dòng, test bằng
  vector chuẩn của RFC), và `qrcode` (tắt default features, chỉ xuất SVG) để vẽ QR. Base32 tự viết vài dòng.
- Frontend không thêm dependency: QR nhận từ API dạng SVG.
- `audit::SECRET_KEYS` thêm `secret`, `totpCode`, `recoveryCode`, `recoveryCodes`.

## 7. API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| POST | `/api/auth/login` | — | Thêm `totpCode?`, `recoveryCode?`; 401 `code: totp_required` khi cần mã |
| POST | `/api/me/totp/setup` | đăng nhập, không PAT | → `{ secret, otpauthUri, qrSvg, expiresAt }` |
| POST | `/api/me/totp/enable` | đăng nhập, không PAT | `{ code }` → `{ recoveryCodes }` |
| POST | `/api/me/totp/disable` | đăng nhập, không PAT | `{ password, code }` (TOTP hoặc mã khôi phục) → 204 |
| POST | `/api/me/totp/recovery-codes` | đăng nhập, không PAT | `{ code }` → `{ recoveryCodes }` (mã cũ hết hiệu lực) |
| POST | `/api/users/{id}/reset-totp` | Admin, không PAT | → `UserAdminDto` |

`/api/auth/me` thêm `totpEnabled`, `recoveryCodesLeft`; `/api/users` thêm `totpEnabled`. Sửa đủ bộ theo CLAUDE.md mục 4.

Audit log: `totp.enable`, `totp.disable`, `totp.recovery_regenerate`, `user.reset_totp`; lý do đăng nhập sai mới `wrong_totp`,
`totp_locked`.

## 8. Giao diện

- **Đăng nhập:** sau khi server báo `totp_required`, form hiện ô "Mã xác thực (6 số)", tự focus, và liên kết "Dùng mã khôi
  phục" (đổi sang ô mã khôi phục). Email / mật khẩu giữ nguyên trong form.
- **Menu tài khoản → Xác thực 2 lớp:** hộp thoại với trạng thái, các bước bật (QR, secret, ô mã), màn mã khôi phục một lần,
  nút tắt / tạo lại mã.
- **Người dùng:** cột "2FA", menu "Gỡ 2FA".
- Chữ hiển thị tiếng Việt như các màn hiện có.

## 9. Kiểm

- Unit test: TOTP theo vector RFC 6238 (SHA-1), base32, cửa sổ ±1 bước, chống dùng lại cùng bước, sinh / so mã khôi phục,
  `SECRET_KEYS` không lọt secret.
- E2E trên Postgres test (DB tạm, tính mã bằng cùng thuật toán trong script):
  - bật: setup → mã sai 400 → mã đúng → 10 mã khôi phục; setup quá 10 phút thì enable báo hết hạn;
  - đăng nhập: không mã → 401 `totp_required`; mã sai → 401; mã đúng → token; dùng lại cùng mã → 401; mã khôi phục dùng được
    một lần; sai mật khẩu vẫn báo chung, không lộ việc đã bật TOTP;
  - 5 lần sai → khoá 15 phút, kể cả mã đúng; tài khoản khác không bị ảnh hưởng;
  - tắt cần mật khẩu + mã; tạo lại mã khôi phục làm mã cũ hết hiệu lực;
  - Admin gỡ 2FA → đăng nhập chỉ bằng mật khẩu; người thường / PAT gọi reset-totp → 403;
  - Audit log đủ hành động; DB / log / Audit log không có mã khôi phục bản rõ; log không có secret.
- Migration trên DB trống và trên bản sao DB test có dữ liệu.
- `cargo fmt --check`, `clippy -D warnings`, `cargo test`; frontend `tsc`, `eslint`, `vitest`; giao diện 1280 và 390 px.
- Docs: `design/L1.md` (giai đoạn 4, Thuật ngữ, bảng lưu trữ, API), `backend/README.md`.

## 10. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy mọi mặc định)

1. **Q1 — Lưu secret:** bản rõ trong DB, không trả lại, không log. *Mặc định: đồng ý.* Lựa chọn khác: mã hoá AES-GCM bằng khoá
   riêng `Totp__EncryptionKey` (thêm dependency `aes-gcm`, thêm một Secret phải giữ trên cụm; mất khoá là mọi người mất 2FA).
2. **Q2 — Luồng đăng nhập:** một endpoint, gửi lại email + mật khẩu + mã khi server báo `totp_required`. *Mặc định: đồng ý.*
   Lựa chọn khác: bước 1 trả token trung gian 5 phút, bước 2 chỉ gửi mã (thêm một loại token).
3. **Q3 — Bắt buộc:** chưa bắt buộc ai, mỗi người tự bật. *Mặc định: tự nguyện.* Lựa chọn khác: bắt buộc mọi Admin bật TOTP
   (Admin chưa bật bị chuyển thẳng màn bật sau khi đăng nhập, giống mật khẩu tạm).
4. **Q4 — Khoá tạm:** 5 lần sai trong 15 phút → khoá 15 phút, đếm từ `audit_log`. *Mặc định: đồng ý.*
5. **Q5 — Đăng xuất phiên khác khi bật / tắt TOTP:** không. *Mặc định: không.*
6. **Q6 — Dependency:** thêm `hmac`, `sha1`, `qrcode` cho backend; frontend không thêm. *Mặc định: đồng ý.*
