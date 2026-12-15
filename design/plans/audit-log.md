# Plan — Audit log

Nhánh code dự kiến `feat/audit-log` (cắt từ `main` khi duyệt). Mức **Lớn**: có migration, chạm đăng nhập và các thao tác
Admin. **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Giờ đã có nhiều tài khoản. Nhưng ai sửa Route, đổi token Integration, khoá tài khoản... hiện **không để lại dấu vết lâu dài**:
- Chỉ 3 thao tác trên người dùng có ghi `tracing::info`.
- Log đó nằm trong pod, mất khi pod khởi động lại.
- Các thao tác khác không ghi gì cả.

Khi định tuyến sai, hay một Destination bị tắt, không ai trả lời được "ai đổi, lúc nào, đổi gì".

Trong phạm vi:
- Ghi mọi thay đổi cấu hình và tài khoản vào bảng `audit_log` trong DB, **cùng transaction** với thay đổi.
- Màn **Nhật ký** trên web, chỉ Admin xem: lọc theo người làm, loại đối tượng, đối tượng, khoảng thời gian.

Ngoài phạm vi:
- Thao tác trên Alert Group (Q7). Ack, Snooze, Resolve, ghi chú đã nằm trong `timeline_entries` kèm người làm và nguồn
  (web / Telegram).
- Xuất ra SIEM / syslog.
- Chống sửa ở mức DB (Q9).
- Nút "Lịch sử" trong từng hộp sửa. API lọc theo đối tượng đã hỗ trợ việc này, giao diện làm sau.

## 2. Ghi những gì (Q1, Q2)

| Đối tượng | Hành động (`action`) |
|---|---|
| Integration | `integration.create`, `integration.update` (tên, static label, bật / tắt), `integration.rotate_token`, `integration.delete` |
| Route | `route.create`, `route.update` (gồm đổi thứ tự, matcher, group by, Destination, ack timeout, Reminder), `route.delete` |
| Destination | `destination.create`, `destination.update`, `destination.delete`, `destination.test` (gửi tin thử) |
| Snapshot | `snapshot.replay` |
| Người dùng (Admin làm) | `user.create`, `user.update` (tên, quyền, khoá / mở khoá), `user.reset_password` |
| Tài khoản của chính mình | `auth.login`, `auth.login_failed`, `auth.change_password`, `telegram.link`, `telegram.unlink` |

- Chỉ ghi thao tác **thành công**. Thao tác bị từ chối (400 / 403 / 409) không ghi, trừ `auth.login_failed`.
- `auth.login_failed` ghi email đã nhập (đã chuẩn hoá) và lý do: sai mật khẩu, không có tài khoản, hoặc tài khoản bị khoá.
  **Không bao giờ ghi mật khẩu.**
- `telegram.link` qua `/link` trong bot: người làm là chủ tài khoản, nguồn `telegram`.
- Các việc hệ thống tự làm (sweep, HeartbeatLost, retention) không ghi: chúng đã có trong timeline hoặc log.

## 3. Nội dung một dòng (Q3)

| Cột | Ý nghĩa |
|---|---|
| `id BIGSERIAL`, `at TIMESTAMPTZ` | |
| `actor_id UUID` → `users` | NULL khi đăng nhập sai với email không tồn tại |
| `actor_label TEXT` | Email người làm, chép lúc ghi: đổi tên sau này không làm sai lịch sử |
| `source TEXT` | `web` (API) hoặc `telegram` |
| `action TEXT` | Như bảng mục 2 |
| `target_type TEXT`, `target_id TEXT`, `target_label TEXT` | Đối tượng bị tác động; tên chép lúc ghi (đối tượng có thể đã bị xoá) |
| `changes JSONB` | Trường nào đổi: `{ "<trường>": { "from": …, "to": … } }`. Tạo: chỉ `to`. Xoá: chỉ `from` |

- **Không bao giờ ghi bí mật:** token Integration (bản rõ hay SHA-256), hash mật khẩu, mật khẩu tạm, mã liên kết Telegram.
  `integration.rotate_token` và `user.reset_password` chỉ ghi là đã làm, không ghi giá trị.
- Tên trường trong `changes` theo JSON của API (camelCase). Màn Nhật ký hiện đúng như nhập trên web.
- `changes` tính bằng một hàm thuần so sánh bản trước và bản sau. Có unit test, gồm test bảo đảm không lọt trường bí mật.

## 4. Cách ghi (Q4)

- Hàm `audit::record(&mut tx, Entry)`: INSERT trong **cùng transaction** với thay đổi. Thay đổi rollback thì dòng nhật ký cũng
  rollback, và ngược lại: không có thay đổi nào mà không có nhật ký.
- Handler nào đang ghi thẳng bằng `pool` thì chuyển sang transaction. Đọc bản trước bằng `SELECT … FOR UPDATE` trong cùng
  transaction, để `changes` đúng khi hai Admin sửa cùng lúc.
- `auth.login` / `auth.login_failed` không có thay đổi nào khác, nên INSERT riêng. Ghi lỗi thì chỉ `warn` vào log, không làm
  hỏng đăng nhập.
- Không chạm `groups::lock` và đường xử lý snapshot (bất biến 1–3 giữ nguyên). `snapshot.replay` chỉ đặt snapshot về `pending`
  trong một transaction riêng, không lấy lock (worker xử lý sau, dưới lock): dòng nhật ký nằm trong transaction đó.

## 5. Dữ liệu — một migration mới, chỉ thêm

`YYYYMMDDHHMMSS_audit_log.sql`: tạo bảng `audit_log` như mục 3. Index:
- `(at DESC)`: màn Nhật ký mặc định mới nhất trước;
- `(target_type, target_id, at DESC)`: lọc theo đối tượng;
- `(actor_id, at DESC)`: lọc theo người.

Không đụng bảng cũ.

Retention (Q5): giữ **365 ngày**. Việc xoá thêm vào nhánh dọn snapshot cũ sẵn có trong `sweep`, mỗi lần xoá tối đa một lô để
không giữ lock lâu.

## 6. API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/audit-log` | Admin | Lọc: `actorId`, `targetType`, `targetId`, `action`, `from`, `to`; phân trang `page` / `pageSize` như `/api/snapshots`. Trả `Page<AuditEntry>` |

Không có API sửa hay xoá nhật ký.

## 7. Giao diện (Q6)

- Màn **Nhật ký** `/dashboard/audit`: menu chỉ hiện với Admin, đặt cạnh "Người dùng".
- Bảng gồm thời gian, người làm, nguồn, hành động (nhãn tiếng Việt, ví dụ "Sửa Route"), đối tượng, và tóm tắt thay đổi
  ("matchers: … → …"). Bấm vào dòng để xem đủ `changes`.
- Lọc: người làm, loại đối tượng, khoảng thời gian.
- Người không phải Admin mở thẳng URL thì thấy thông báo và không gọi API, như màn Người dùng.

## 8. Kiểm

- Unit test: hàm tính `changes` (trường không đổi không ghi; trường bí mật không bao giờ có), nhãn hành động.
- E2E trên Postgres test (giống `users.mjs`):
  - Mỗi hành động ở mục 2 sinh đúng một dòng, đúng người làm, đúng nguồn, `changes` đúng.
  - Thao tác lỗi (409 trùng tên, 400 sai matcher) không sinh dòng.
  - Đăng nhập sai sinh `auth.login_failed`; trong toàn bộ bảng và log không có mật khẩu hay token.
  - User gọi `/api/audit-log` bị 403.
  - `/link` qua Telegram giả sinh dòng `source = telegram`.
- Migration trên DB trống và trên bản sao DB test có dữ liệu.
- Giao diện ở khổ 1280 và 390 px.
- Docs: `design/L1.md` (bảng API, giai đoạn 4), `backend/README.md`.

## 9. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy mọi mặc định)

1. **Q1 — Phạm vi:** ghi đúng bảng ở mục 2. *Mặc định: đồng ý.*
2. **Q2 — Đăng nhập:** ghi cả đăng nhập thành công và thất bại. Đăng nhập thất bại ghi email đã nhập và lý do, không ghi mật
   khẩu. *Mặc định: đồng ý.* Lựa chọn khác là chỉ ghi đăng nhập thất bại, để bảng gọn hơn.
3. **Q3 — Nội dung:** ghi trước / sau của từng trường đổi; bí mật chỉ ghi là "đã đổi". *Mặc định: đồng ý.*
4. **Q4 — Cách ghi:** cùng transaction với thay đổi; chỉ ghi khi thành công (trừ đăng nhập sai). *Mặc định: đồng ý.*
5. **Q5 — Thời gian giữ:** 365 ngày. *Mặc định: 365.*
6. **Q6 — Ai xem:** chỉ Admin. *Mặc định: chỉ Admin.* Lựa chọn khác là mọi người xem, nhưng chỉ Admin xem được các dòng `auth.*`.
7. **Q7 — Thao tác trên Alert Group:** không ghi trùng vào `audit_log`, vì timeline đã có. *Mặc định: không ghi trùng.*
8. **Q8 — IP / trình duyệt:** chưa lưu. Request đi qua Next rewrites nên địa chỉ thấy được là của pod frontend; còn
   `X-Forwarded-For` thì người gọi thẳng NodePort 30500 tự đặt được, nên không tin được. *Mặc định: chưa lưu*, để sau khi có
   ingress tin cậy.
9. **Q9 — Chống sửa ở mức DB:** chưa làm. App không có đường sửa hay xoá, nhưng ai có quyền DB vẫn sửa được. Chống sửa thật
   cần user DB riêng cho app, chỉ được INSERT vào bảng này: việc đó đổi cách deploy, để plan riêng. *Mặc định: chưa làm.*
