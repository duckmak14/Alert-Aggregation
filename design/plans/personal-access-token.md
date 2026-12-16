# Plan — Personal Access Token (PAT)

Nhánh code `feat/personal-access-token` (đã cắt từ `main`). Mức **Lớn**: có migration và chạm xác thực.
**Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Hiện chỉ gọi được API bằng JWT, mà JWT lấy từ đăng nhập email + mật khẩu và hết hạn sau ít giờ. Script hay công cụ muốn
đọc Alert Group, ack hàng loạt, hay khai báo Route tự động phải nhúng mật khẩu người dùng vào script. PAT thay cho việc đó:
một token dài hạn, có tên, có hạn, thu hồi được, gắn với một tài khoản.

Trong phạm vi:
- Mỗi người tự tạo / xem / thu hồi PAT của mình trên web.
- Gọi API bằng `Authorization: Bearer pat_…`, cùng header với JWT.
- Hai mức quyền của token: **Chỉ đọc** và **Đọc và ghi**.

Ngoài phạm vi: OIDC, TOTP (plan riêng); Admin xem / thu hồi token của người khác (Q6); giới hạn tần suất gọi.

## 2. Token

- Dạng `pat_` + 64 ký tự hex (hai UUID v4, giống token Integration nhưng khác tiền tố).
- DB chỉ lưu **SHA-256** và 12 ký tự đầu (`pat_ab12cd34`) để người dùng nhận ra token trong danh sách.
- Bản rõ trả **đúng một lần** lúc tạo. Không log, không ghi Audit log, không trả lại.
- Hạn dùng bắt buộc: 30, 90 (mặc định) hoặc 365 ngày (Q2).
- Mỗi người tối đa **10** token còn hiệu lực.

## 3. Xác thực và quyền

Extractor `SessionUser` hiện có nhận thêm nhánh PAT: Bearer bắt đầu bằng `pat_` thì tra theo hash, ngược lại xử lý JWT như cũ.
Token bị từ chối (401) khi: không có, đã thu hồi, đã hết hạn, tài khoản bị khoá hoặc còn phải đổi mật khẩu tạm.

- **Quyền của token = quyền hiện tại của chủ token**, đọc lại từ DB mỗi request như JWT. Admin tạo token thì token làm được
  việc của Admin; bị bỏ quyền Admin thì token mất quyền đó ngay.
- **Chỉ đọc**: chỉ cho `GET`. Method khác trả 403 "Token chỉ có quyền đọc."
- **Không dùng được PAT** (403), vì là việc của chính tài khoản, phải đăng nhập thật (Q3):
  - đổi mật khẩu, liên kết / gỡ liên kết Telegram (`/api/me/*`);
  - quản lý PAT (`/api/me/tokens*`): token không tự đẻ token;
  - quản lý người dùng (`/api/users*`).
  `GET /api/auth/me` vẫn dùng được, để script kiểm tra đang chạy dưới tài khoản nào.
- `last_used_at` cập nhật tối đa mỗi phút một lần, ngoài transaction của request; ghi lỗi chỉ `warn`.

Thu hồi theo sự kiện tài khoản (Q4):
- Khoá tài khoản: token ngừng hoạt động (kiểm `disabled` mỗi request); mở khoá thì dùng lại được.
- Admin đặt lại mật khẩu: **thu hồi mọi token** của người đó (coi như tài khoản có thể đã lộ).
- Tự đổi mật khẩu: giữ token, để không làm gãy script đang chạy.

Không chạm `groups::lock`, xử lý snapshot, định tuyến hay vòng đời. Lệnh ack / resolve gọi bằng PAT đi qua đúng đường lệnh
web hiện có; timeline vẫn ghi tên chủ token như thao tác trên web.

## 4. Audit log

- Hành động mới: `pat.create` (tên, quyền, hạn), `pat.revoke`. `user.reset_password` ghi thêm số token đã thu hồi.
- Thao tác cấu hình làm bằng PAT ghi `source = api` thay cho `web`, `changes` thêm `tokenId`. Làm bằng cách thay
  `Entry::web(current.id, …)` bằng một hàm dựng từ `CurrentUser` (biết request đến từ JWT hay PAT) ở các handler đang ghi.
- Không bao giờ ghi bản rõ hay hash của token.

## 5. Dữ liệu — một migration mới, chỉ thêm

`YYYYMMDDHHMMSS_personal_access_tokens.sql`, bảng `personal_access_tokens`:

| Cột | Ghi chú |
|---|---|
| `id UUID` PK | |
| `user_id UUID` → `users` ON DELETE CASCADE | |
| `name TEXT` | 1–100 ký tự, không trùng trong các token còn hiệu lực của cùng người |
| `token_hash TEXT UNIQUE`, `token_prefix TEXT` | |
| `scope TEXT` CHECK `read` / `write` | |
| `created_at`, `expires_at NOT NULL`, `last_used_at`, `revoked_at` | |

Index `(user_id) WHERE revoked_at IS NULL`. Bảng cũ chỉ nới CHECK `audit_log.source` thêm `api`. Token đã thu hồi /
hết hạn giữ lại, không xoá (Q5).

## 6. API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/me/tokens` | đăng nhập (không PAT) | Token còn hiệu lực và token hết hạn trong 30 ngày qua: `id, name, prefix, scope, createdAt, expiresAt, lastUsedAt` |
| POST | `/api/me/tokens` | đăng nhập (không PAT) | `{ name, scope, expiresInDays }` → như trên + `token` (bản rõ, một lần) |
| DELETE | `/api/me/tokens/{id}` | đăng nhập (không PAT) | Thu hồi, 204 |

Sửa đủ bộ theo CLAUDE.md mục 4: route → `types/alerting.ts` → `endpoints` → hook → bảng API trong `design/L1.md`,
`backend/README.md` (kèm ví dụ `curl` dùng PAT).

## 7. Giao diện

- Menu tài khoản (góc phải, cạnh "Liên kết Telegram") thêm mục **Token API**, mở hộp thoại:
  - danh sách token: tên, `pat_ab12cd34…`, quyền, hạn, lần dùng cuối, nút **Thu hồi** (hỏi xác nhận);
  - form tạo: tên, quyền (Chỉ đọc / Đọc và ghi), hạn (30 / 90 / 365 ngày);
  - sau khi tạo: hiện token một lần, nút sao chép, cảnh báo "đóng hộp thoại là không xem lại được".
- Không thêm màn mới, không đổi menu trái.

## 8. Kiểm

- Unit test: nhận dạng token `pat_` / JWT, luật Chỉ đọc theo method, kiểm tên / hạn đầu vào.
- E2E trên Postgres test (DB tạm, như `storm.mjs`):
  - tạo token, `GET /api/alert-groups` bằng PAT đạt; bản rõ không có trong DB, log, Audit log;
  - token Chỉ đọc: `POST …/ack` 403; token Đọc và ghi: ack đạt, timeline ghi đúng người;
  - PAT gọi `/api/users`, `/api/me/password`, `/api/me/tokens` → 403;
  - thu hồi → 401; hết hạn (sửa `expires_at` trong DB) → 401; khoá tài khoản → 401, mở khoá → dùng lại được;
  - Admin đặt lại mật khẩu → mọi token của người đó 401; tự đổi mật khẩu → token vẫn dùng được;
  - người thường dùng PAT gọi API Admin → 403; token thứ 11 → 400;
  - Audit log có `pat.create`, `pat.revoke`; sửa Route bằng PAT ghi `source = api`.
- Migration trên DB trống và trên bản sao DB test có dữ liệu.
- `cargo fmt --check`, `clippy -D warnings`, `cargo test`; frontend `tsc`, `eslint`, `vitest`; giao diện 1280 và 390 px.
- Docs: `design/L1.md` (giai đoạn 4, Thuật ngữ, bảng lưu trữ, API), `backend/README.md`.

## 9. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy mọi mặc định)

1. **Q1 — Mức quyền token:** hai mức Chỉ đọc / Đọc và ghi; quyền Admin theo chủ token. *Mặc định: đồng ý.* Lựa chọn khác:
   chỉ một mức (toàn quyền như chủ token) cho gọn.
2. **Q2 — Hạn dùng:** bắt buộc, chọn 30 / 90 / 365 ngày, mặc định 90. *Mặc định: đồng ý.* Lựa chọn khác: cho phép không hạn.
3. **Q3 — Việc PAT không làm được:** đổi mật khẩu, liên kết Telegram, quản lý PAT, quản lý người dùng. *Mặc định: đồng ý.*
4. **Q4 — Thu hồi theo tài khoản:** khoá thì ngừng (mở khoá dùng lại); Admin đặt lại mật khẩu thì thu hồi hết; tự đổi mật
   khẩu thì giữ. *Mặc định: đồng ý.*
5. **Q5 — Dọn token cũ:** giữ dòng token đã thu hồi / hết hạn (rất nhỏ), danh sách chỉ hiện token hết hạn trong 30 ngày.
   *Mặc định: giữ.*
6. **Q6 — Admin quản token của người khác:** chưa làm; Admin dùng khoá tài khoản hoặc đặt lại mật khẩu để chặn token lộ.
   *Mặc định: chưa làm.* Lựa chọn khác: thêm cột "Token API" và nút thu hồi trên màn Người dùng.
