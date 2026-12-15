# Plan — Quản lý người dùng trên web

Nhánh code dự kiến `feat/user-management` (cắt từ `main` khi duyệt). Mức **Lớn**: chạm đăng nhập, JWT và quyền Admin, có
migration. **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Hiện chỉ có tài khoản Admin đầu tiên, tạo lúc khởi động (`Admin__Email` / `Admin__Password`). Thêm người phải sửa DB tay.
Nút Ack / Snooze / Resolve trong Telegram lại cần mỗi người trực có tài khoản riêng để liên kết. Vì vậy cả đội chưa dùng được
giai đoạn Act.

Trong phạm vi:
- Admin quản lý tài khoản trên web: xem danh sách, tạo, sửa tên và quyền, khoá / mở khoá, đặt lại mật khẩu.
- Người dùng tự đổi mật khẩu.
- Khoá tài khoản hay đổi quyền **có hiệu lực ngay**, không chờ JWT hết hạn (mục 3).

Ngoài phạm vi: OIDC / SSO, TOTP, PAT, Audit log riêng (giai đoạn 4), quên mật khẩu qua email (chưa có mail), giới hạn số lần
đăng nhập sai (Q8), xoá hẳn tài khoản (Q1).

## 2. Quyền

Giữ hai quyền đang có: `Admin` và `User`.
- **User:** xem mọi màn hình; thao tác trên Alert Group (ack, snooze, resolve, ghi chú); liên kết Telegram của chính mình.
- **Admin:** thêm sửa Integration, Route, Destination, replay Snapshot, và quản lý người dùng (mới).

Ràng buộc (Q5):
- Không khoá, không hạ quyền **Admin cuối cùng** đang hoạt động.
- Admin không tự khoá chính mình, không tự bỏ quyền Admin của mình.

## 3. Hiệu lực ngay: kiểm DB mỗi request (Q2)

Hiện `CurrentUser` chỉ đọc JWT. Quyền nằm trong token và token sống 24 giờ, nên khoá ai đó thì người đó vẫn dùng được tới
khi token hết hạn.

Đổi: `CurrentUser` đọc thêm một dòng `users` theo khoá chính mỗi request (`roles`, `disabled_at`, `tokens_valid_after`):
- Tài khoản bị khoá → 401 "Tài khoản đã bị khoá.".
- Token cấp (`iat`) trước `tokens_valid_after` → 401 "Phiên đăng nhập đã hết hiệu lực, hãy đăng nhập lại.".
  `tokens_valid_after` đặt bằng `now()` khi Admin đặt lại mật khẩu, khi khoá tài khoản, và khi người dùng tự đổi mật khẩu
  (các phiên khác bị đăng xuất; phiên hiện tại nhận token mới trong response).
- **Quyền lấy từ DB**, không lấy từ token: đổi quyền có hiệu lực ở request kế tiếp.

Giá: một truy vấn khoá chính mỗi request, không đáng kể với lượng người dùng của hệ thống.

Telegram: khi nhận callback, poller tra người dùng theo `telegram_user_id`. Người bị khoá bị từ chối ("Tài khoản đã bị khoá"),
liên kết vẫn giữ để mở khoá là dùng lại được (Q6). Nhóm người đó đang giữ (Owner) giữ nguyên (Q7).

## 4. Mật khẩu (Q3, Q4)

- Tạo tài khoản và đặt lại mật khẩu: hệ thống sinh **mật khẩu tạm** ngẫu nhiên 16 ký tự, trả về **đúng một lần** trong
  response để Admin gửi cho người dùng. DB chỉ lưu bcrypt như hiện nay. Không log mật khẩu.
- Mật khẩu tạm đặt `must_change_password = true`. Đăng nhập xong, web chuyển thẳng tới màn đổi mật khẩu; chưa đổi thì
  mọi API khác trả 403 "Cần đổi mật khẩu trước khi tiếp tục.", trừ `/api/auth/me` và `/api/me/password`.
- Đổi mật khẩu của chính mình: nhập mật khẩu hiện tại và mật khẩu mới. Mật khẩu mới tối thiểu **10 ký tự**, khác mật khẩu
  hiện tại, không bắt buộc ký tự đặc biệt.
- Admin đầu tiên tạo từ `Admin__Password` giữ nguyên cách cũ, không bị bắt đổi.

## 5. Dữ liệu — một migration mới, chỉ thêm

`YYYYMMDDHHMMSS_user_management.sql`, thêm vào bảng `users`:
- `disabled_at TIMESTAMPTZ` (NULL = đang hoạt động);
- `must_change_password BOOLEAN NOT NULL DEFAULT false`;
- `tokens_valid_after TIMESTAMPTZ` (NULL = không giới hạn);
- `updated_at TIMESTAMPTZ NOT NULL DEFAULT now()`.

Chỉ thêm cột, có mặc định hoặc cho phép NULL. Không xoá, không đổi kiểu, không đổi dữ liệu cũ: các tài khoản hiện có vẫn
hoạt động, không bị bắt đổi mật khẩu.

## 6. API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/users` | Admin | Danh sách: email, tên, quyền, khoá chưa, đã liên kết Telegram chưa, lần đăng nhập cuối |
| POST | `/api/users` | Admin | `{ email, displayName, roles }` → user + `temporaryPassword` (một lần) |
| PATCH | `/api/users/{id}` | Admin | `{ displayName?, roles?, disabled? }`; áp ràng buộc mục 2 |
| POST | `/api/users/{id}/reset-password` | Admin | → `temporaryPassword` (một lần), đăng xuất mọi phiên của người đó |
| POST | `/api/me/password` | đăng nhập | `{ currentPassword, newPassword }` → token mới |

- `/api/auth/login` từ chối tài khoản bị khoá. `/api/auth/login` và `/api/auth/me` trả thêm `mustChangePassword`.
- Thêm cột `last_login_at` vào migration ở mục 5 để hiện "lần đăng nhập cuối" (cho phép NULL).
- Email chuẩn hoá chữ thường, trùng email trả 409 "Email đã tồn tại.".
- Mỗi thao tác của Admin ghi log `info` (ai, làm gì, với tài khoản nào), không ghi mật khẩu.

## 7. Frontend

- Menu **Người dùng** (`/dashboard/users`), chỉ Admin thấy. Bảng: email, tên, quyền, trạng thái (hoạt động / khoá),
  Telegram (đã / chưa liên kết), lần đăng nhập cuối, nút sửa / khoá / đặt lại mật khẩu.
- Dialog tạo / sửa. Sau khi tạo hoặc đặt lại mật khẩu: dialog hiện mật khẩu tạm một lần, có nút sao chép và cảnh báo
  "chỉ hiện một lần".
- Menu tài khoản (góc phải): thêm **Đổi mật khẩu**. Màn bắt đổi mật khẩu khi `mustChangePassword`.
- Đủ bộ theo `CLAUDE.md` mục 4: route backend → `types/alerting.ts` → `endpoints` → hook trong `api/alerting.ts` → bảng
  API trong `design/L1.md` và `backend/README.md`. Chữ hiển thị thêm vào `vi.json` và `en.json`.

## 8. Các bước

1. Migration (mục 5).
2. `CurrentUser` đọc DB (mục 3); `login` từ chối tài khoản bị khoá, ghi `last_login_at`, trả `mustChangePassword`;
   chặn API khi `must_change_password`.
3. `routes/users.rs`: bốn API Admin + `/api/me/password`, ràng buộc Admin cuối.
4. Poller Telegram từ chối người bị khoá.
5. Frontend: màn Người dùng, dialog, Đổi mật khẩu, màn bắt đổi mật khẩu.
6. Tài liệu: `design/L1.md` (bảng API), `backend/README.md`, `CLAUDE.md` gốc (bỏ ghi chú "thêm người phải sửa DB").

## 9. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`. Unit test: sinh mật khẩu tạm, kiểm độ dài mật khẩu,
  ràng buộc Admin cuối (hàm thuần).
- Frontend: `tsc --noEmit`, `eslint`, `vitest`; mở màn Người dùng ở khổ 1280 và 390 px, không lỗi console.
- E2E với Postgres thật:
  - Admin tạo User → đăng nhập bằng mật khẩu tạm → bị bắt đổi → đổi xong dùng bình thường.
  - User gọi API Admin → 403.
  - Khoá User đang đăng nhập → request kế tiếp 401; đăng nhập lại bị từ chối; mở khoá → đăng nhập được.
  - Đổi quyền User → Admin có hiệu lực ngay, không cần đăng nhập lại.
  - Đặt lại mật khẩu → token cũ 401.
  - Không khoá / hạ quyền được Admin cuối cùng; không tự khoá mình.
  - Người bị khoá bấm nút Telegram (Telegram giả) → bị từ chối.
  - Response và log không chứa mật khẩu.
- Migration trên DB trống và DB đã có dữ liệu.

## 10. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Q1 — Xoá tài khoản:** chỉ **khoá**, không xoá hẳn (mặc định). Giữ được lịch sử ai đã ack / resolve trong timeline.
   Hay cho xoá hẳn (timeline mất tên người làm)?
2. **Q2 — Hiệu lực khoá / đổi quyền:** kiểm DB mỗi request, có hiệu lực ngay (mặc định). Hay chấp nhận chờ token hết hạn
   (tối đa 24 giờ)?
3. **Q3 — Mật khẩu ban đầu:** hệ thống sinh mật khẩu tạm, hiện một lần, bắt đổi ở lần đăng nhập đầu (mặc định). Hay Admin tự
   nhập mật khẩu?
4. **Q4 — Độ dài mật khẩu:** tối thiểu 10 ký tự, không bắt ký tự đặc biệt (mặc định)?
5. **Q5 — Bảo vệ Admin:** không khoá / hạ quyền Admin cuối cùng, không tự khoá / tự hạ quyền mình (mặc định)?
6. **Q6 — Telegram khi bị khoá:** giữ liên kết nhưng bot từ chối thao tác (mặc định). Hay gỡ liên kết luôn?
7. **Q7 — Nhóm người bị khoá đang giữ:** giữ nguyên Owner (mặc định). Hay tự bỏ Owner, nhóm về Firing?
8. **Q8 — Chống dò mật khẩu:** để sau (mặc định). Hay làm luôn: khoá tạm 15 phút sau 5 lần sai?
