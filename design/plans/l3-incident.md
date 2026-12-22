# Plan — L3 giai đoạn 1: Incident cơ bản

Thiết kế: [`../L3.md`](../L3.md). Trạng thái: **đã duyệt "dùng mặc định" 22/12/2026**. Mức **Lớn**: có migration, thêm đường ghi vào
Alert Group (gắn nhóm, dừng Escalation / Reminder), thêm loại tin Telegram.

## Phạm vi

Làm: khai báo Incident từ web (trang Incidents hoặc nút trên chi tiết Alert Group), gắn / gỡ Alert Group, đổi SEV /
trạng thái / Chỉ huy, viết cập nhật và ghi chú, timeline Incident; tin Telegram của Incident (tin gốc luôn sửa theo hiện
trạng + reply mỗi cập nhật); dừng Escalation / Reminder của nhóm đã gắn; Audit log, metrics.

Không làm (giai đoạn 2, 3): responder và báo người, nút / lệnh trong Telegram, gợi ý gắn nhóm, postmortem, thống kê.

## Mô hình

- **Incident**: `number` (`INC-N`), `title` (1–200), `severity` (`sev1`..`sev4`), `status` (`investigating` /
  `identified` / `monitoring` / `resolved`), `commander_id` (người dùng, có thể trống), `summary` (ảnh hưởng, ≤ 2000),
  `destination_id` (nơi gửi tin Telegram, có thể trống = không gửi), `declared_by`, `declared_at`, `resolved_at`.
- **Khai báo từ một Alert Group**: điền sẵn tiêu đề = tiêu đề nhóm, SEV theo mức nhóm (`critical` → SEV2, còn lại → SEV3),
  Destination = Destination của Route nhóm, Chỉ huy = người khai báo; nhóm được gắn ngay.
- **Gắn nhóm** (`alert_groups.incident_id`): một nhóm thuộc tối đa một Incident; gắn vào Incident khác = chuyển (ghi cả hai
  timeline). Gắn được nhóm ở mọi trạng thái, kể cả Resolved (để ghi lại phạm vi sự cố).
- Nhóm đang gắn với Incident chưa Resolved: **không chạy Escalation, Reminder** (xoá tiến độ escalation lúc gắn); Ack
  timeout giữ nguyên. Incident chuyển Resolved hoặc nhóm bị gỡ mà nhóm còn Firing → Escalation chạy lại từ bước 1.
- **Đóng Incident** không đổi nhóm. Còn nhóm gắn đang mở thì web hỏi xác nhận ("còn 2 nhóm firing").
- **Mở lại** Incident Resolved → về `investigating`, xoá `resolved_at`.

## Dữ liệu (migration `20261226000000_incidents.sql`, chỉ thêm bảng / cột)

| Bảng / cột | Nội dung |
|---|---|
| `incidents` | các trường ở trên + `created_at`, `updated_at`; `number` UNIQUE, cấp bằng `MAX(number) + 1` dưới `groups::lock` (như số `#N` của Alert Group) |
| `incident_events` | timeline Incident: `incident_id` (CASCADE), `kind` (`declared`, `status_changed`, `severity_changed`, `commander_changed`, `update`, `note`, `group_attached`, `group_detached`, `title_changed`), `actor_id`, `detail` JSONB, `loud`, `created_at` |
| `incident_messages` | tin gốc của Incident trên Destination: cột gửi tin như `storms` (`message_id`, hash, dirty / version, lease, con trỏ reply, lỗi, `blocked`) |
| `alert_groups.incident_id` | FK `ON DELETE SET NULL`, index; NULL = không thuộc Incident |

Không đổi bảng `timeline_entries` ngoài việc thêm hai giá trị `kind` mới (`incident_attached`, `incident_detached`) —
cột `kind` là TEXT không CHECK, không cần migration.

## Xử lý (backend)

- Mọi lệnh Incident (khai báo, gắn / gỡ, đổi trạng thái, cập nhật…) chạy trong transaction có `groups::lock` (bất biến
  2): lệnh có thể ghi vào `alert_groups`, và một writer duy nhất giữ đơn giản. Lượng thao tác Incident nhỏ, không ảnh
  hưởng worker.
- `groups::escalations` và `reminders` bỏ qua nhóm có `incident_id` trỏ tới Incident chưa Resolved.
- Gắn / gỡ nhóm ghi timeline nhóm (`incident_attached` / `incident_detached`, quiet) và đánh dấu tin gốc nhóm dirty: tin
  gốc nhóm thêm dòng "· Thuộc INC-12".
- Tin Telegram của Incident (dispatcher thêm vòng `incident_messages`, giống `storms`):
  - Tin gốc: `🚨 INC-12 · SEV2 · Đang điều tra` / tiêu đề / `Chỉ huy: An` / `Nhóm: #31, #33 (2 firing)` / ảnh hưởng /
    `Mở 14:05, 40 phút`. Resolved: `✅ INC-12 · Đã xử lý sau 1 giờ 20 phút`.
  - Reply cho sự kiện loud: khai báo, đổi trạng thái, đổi SEV, đổi Chỉ huy (có mention nếu đã liên kết Telegram), mỗi
    **cập nhật** (nội dung người viết), gắn nhóm. Ghi chú là quiet (chỉ trên web).
  - Không tham gia bão (storm): Incident ít, luôn có tin riêng.
  - Destination trống → không gửi; đổi Destination → tin cũ giữ nguyên, gửi tin gốc mới ở Destination mới.

## API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/incidents?status=open\|resolved\|all&severity=` | đăng nhập | Danh sách, kèm số nhóm / số nhóm firing |
| POST | `/api/incidents` | đăng nhập | `{ title, severity, summary?, commanderId?, destinationId?, alertGroupIds? }` |
| GET | `/api/incidents/{id}` | đăng nhập | Kèm nhóm đã gắn, timeline, trạng thái tin Telegram |
| PATCH | `/api/incidents/{id}` | đăng nhập | `title`, `severity`, `summary`, `commanderId`, `destinationId`, `status` |
| POST | `/api/incidents/{id}/updates` | đăng nhập | `{ text, status? }` — cập nhật (loud) |
| POST | `/api/incidents/{id}/notes` | đăng nhập | `{ text }` — ghi chú (quiet) |
| POST, DELETE | `/api/incidents/{id}/groups`, `/api/incidents/{id}/groups/{groupId}` | đăng nhập | gắn (`{ alertGroupIds }`), gỡ |
| DELETE | `/api/incidents/{id}` | Admin | khai báo nhầm; gỡ nhóm trước, Audit log |
| GET `/api/alert-groups/{id}` | | | thêm `incident` `{ id, number, title, status, severity } \| null` |

Audit log: `incident.create|update|delete`, `incident.attach|detach`. Metrics: `alert_api_incidents_open{severity}`.

## Web

- Menu mới **Incidents** (`/dashboard/incidents`, nhóm Cảnh báo, sau Alert Group): tab Đang mở / Đã xử lý / Tất cả, lọc
  SEV; cột INC-N, tiêu đề, SEV, trạng thái, Chỉ huy, số nhóm (firing), thời gian mở. Nút **Khai báo Incident**.
- Chi tiết Incident (`/dashboard/incidents/[id]`): đầu trang SEV / trạng thái / Chỉ huy / thời gian; nút đổi trạng thái,
  **Viết cập nhật** (ô chữ + chọn trạng thái mới), Sửa, Gắn nhóm (tìm theo `#N` / tiêu đề), Gỡ nhóm; danh sách nhóm đã
  gắn (trạng thái, firing); timeline Incident; khung Telegram.
- Chi tiết Alert Group: nút **Khai báo Incident** (khi chưa thuộc Incident) hoặc **Gắn vào Incident…**; khi đã thuộc thì
  hiện "Thuộc INC-12 · SEV2 · Đang điều tra" kèm link. Danh sách Alert Group thêm cột / nhãn INC.
- Tổng quan: thẻ "Incident đang mở" (số theo SEV).

## Kiểm

- `cargo test`: chuyển trạng thái hợp lệ, gợi ý SEV từ mức nhóm, render tin gốc / reply Incident.
- Postgres thật: khai báo từ nhóm đang chạy Escalation → escalation dừng, timeline nhóm có `incident_attached`; gửi
  webhook mới vào nhóm đã gắn → không Reminder; gỡ nhóm còn Firing → escalation chạy lại bước 1; đóng Incident còn nhóm
  firing → escalation các nhóm chạy lại; chuyển nhóm sang Incident khác; xoá Incident (Admin) → nhóm về NULL.
- Bot thật (chat ID đã có): tin gốc Incident được sửa theo trạng thái, reply cho cập nhật, tin gốc nhóm có "Thuộc INC-N".
- Frontend: `tsc`, `lint`, `vitest`, mở màn ở 1280 / 390 px.
- Cập nhật `design/L1.md` (bảng lưu trữ, API, vòng đời: Reminder / Escalation không chạy khi thuộc Incident),
  `design/L3.md`, `backend/README.md`, bộ kiểu / endpoint / hook frontend (CLAUDE.md mục 4).

## Câu hỏi (có mặc định)

1. Mọi lệnh Incident chạy dưới `groups::lock` (một writer, đơn giản) thay vì khoá riêng? **Mặc định: dưới
   `groups::lock`.**
2. Tin Telegram của Incident gửi tới **một** Destination chọn lúc khai báo (mặc định = Destination của Route nhóm đầu
   tiên), không bắt buộc? **Mặc định: có.** Chưa có "kênh Incident" cấu hình chung.
3. Một nhóm thuộc tối đa một Incident; gắn sang Incident khác = chuyển? **Mặc định: có.**
4. Gắn được cả nhóm đã Resolved (để ghi phạm vi sự cố)? **Mặc định: có.**
5. Phân biệt **cập nhật** (loud, gửi Telegram) và **ghi chú** (quiet, chỉ web)? **Mặc định: có.**
6. Tin gốc nhóm thêm dòng "· Thuộc INC-N" khi nhóm đã gắn? **Mặc định: có.**
7. Incident không tham gia bão cảnh báo (luôn có tin gốc riêng)? **Mặc định: có.**
8. Xoá Incident chỉ Admin, và chỉ để sửa khai báo nhầm (không xoá được nếu đã có cập nhật)? **Mặc định: Admin xoá được
   mọi lúc, ghi Audit log** — đơn giản hơn; cần chặt hơn thì đổi.

## Ghi chú khi code (22/12/2026)

- Tin gốc Incident ghi "🕒 Khai báo 22/12 14:05" thay cho "Mở 14:05, 40 phút": thời lượng tính tới hiện tại làm nội dung đổi
  liên tục; chỉ khi Resolved mới ghi "Đã xử lý sau …" (cố định).
- Thêm hai loại sự kiện quiet trên timeline Incident: `summary_changed`, `destination_changed`.
- Chọn Chỉ huy bất kỳ chỉ Admin làm được trên web (danh sách người dùng chỉ Admin xem); người khác có nút "Nhận chỉ huy".
  API vẫn cho mọi người đăng nhập đặt `commanderId`.
- Số `INC-N` cấp bằng `MAX(number) + 1`: xoá Incident số lớn nhất thì số đó được dùng lại (như số nhóm).
