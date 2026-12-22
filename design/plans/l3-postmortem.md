# Plan — L3 giai đoạn 3: Sau sự cố

Thiết kế: [`../L3.md`](../L3.md). Trạng thái: **đã duyệt "dùng mặc định" 22/12/2026**. Mức **Lớn**: có migration (bảng mới + một cột NULL cho
`incidents`). Không đổi quy tắc snapshot, định tuyến, gom nhóm hay vòng đời Alert Group.
Xây trên giai đoạn 1 ([`l3-incident.md`](l3-incident.md), PR #34) và 2 ([`l3-coordination.md`](l3-coordination.md), PR #35).

## Phạm vi

Làm:
1. **Postmortem** cho mỗi Incident: tóm tắt, ảnh hưởng, nguyên nhân, điều làm tốt / chưa tốt, ở dạng nháp → **đã công bố**.
2. **Việc cần làm** (action item) của postmortem: nội dung, người phụ trách, hạn, đã xong. Xem được việc của mình và việc
   quá hạn trên web.
3. **Thống kê** theo tháng: số Incident theo SEV, MTTA, MTTR (trung bình + trung vị), số postmortem còn thiếu.
4. **Xuất Markdown** postmortem (tải file `.md`).

Không làm (để sau): nhắc việc quá hạn qua Telegram, đồng bộ Jira / ticket, mẫu postmortem tuỳ chỉnh, AI viết nháp
postmortem (L4), thống kê MTTA / MTTR của Alert Group, xuất PDF, sửa postmortem nhiều người cùng lúc (khoá theo phiên bản).

## Mô hình

- **Postmortem**: tối đa một cho mỗi Incident. Các ô văn bản (Markdown thuần, không render HTML lạ):
  `summary` (tóm tắt), `impact` (ảnh hưởng), `root_cause` (nguyên nhân), `what_went_well`, `what_went_wrong`.
  Trạng thái `draft` → `published` (công bố), công bố rồi vẫn sửa được (ghi timeline "sửa postmortem"), quay lại nháp được.
- Tạo postmortem được khi Incident đang mở hoặc đã Resolved; **công bố** chỉ khi Incident đã Resolved.
- **Thời điểm bắt đầu sự cố** `incidents.started_at`: lúc khai báo = `created_at` sớm nhất của các nhóm gắn, không có
  nhóm thì = `declared_at`; gắn thêm nhóm sớm hơn thì lùi về `created_at` của nhóm đó. Sửa tay được trong postmortem
  (không được sau `declared_at`).
- **MTTA** của một Incident = `declared_at − started_at` (bao lâu mới nhận ra là sự cố). **MTTR** = `resolved_at −
  started_at` (Incident mở lại thì lấy lần Resolved cuối). Incident đang mở không tính MTTR.
- **Việc cần làm**: `title`, `owner_id` (NULL được), `due_date` (NULL được), `done_at`. Quá hạn = chưa xong và
  `due_date` < hôm nay. Xoá được khi chưa xong.
- **Thiếu postmortem** = Incident `SEV1` / `SEV2` đã Resolved mà chưa có postmortem công bố.

## Dữ liệu (migration `20261228000000_postmortems.sql`)

- Bảng `postmortems` (`incident_id` PK + FK cascade, các ô văn bản `TEXT NOT NULL DEFAULT ''`, `status`
  `draft|published`, `created_by`, `created_at`, `updated_by`, `updated_at`, `published_at` NULL).
- Bảng `postmortem_actions` (`id` UUID, `incident_id` FK cascade, `title`, `owner_id` FK users SET NULL, `due_date`
  DATE NULL, `done_at` NULL, `created_by`, `created_at`); index `(owner_id) WHERE done_at IS NULL`.
- `incidents` thêm `started_at TIMESTAMPTZ NULL`; migration điền cho Incident cũ =
  `least(declared_at, min(created_at của nhóm đang gắn))`.
- Chỉ thêm bảng / cột, không xoá dữ liệu.

## Xử lý (backend)

- Mọi lệnh ghi dùng `lock_incident` như các lệnh Incident khác (đã gọi `groups::lock`), ghi timeline Incident và Audit log.
- Timeline Incident thêm sự kiện **quiet**: `postmortem_created`, `postmortem_updated` (gộp: không ghi lại nếu cùng người
  sửa trong 10 phút), `postmortem_unpublished`, `action_added`, `action_done`, `action_removed`, `started_at_changed`.
  Sự kiện **loud** `postmortem_published` → reply trong Telegram: "📝 Đã công bố postmortem INC-N" + link web.
- Khai báo / gắn nhóm (giai đoạn 1) cập nhật `started_at` theo quy tắc trên.
- Thống kê tính khi đọc bằng SQL, không bảng tổng hợp. Chia tháng theo múi giờ `Asia/Ho_Chi_Minh` (theo `declared_at`);
  tối đa 24 tháng.
- Xuất Markdown: hàm thuần `render_postmortem_md` (có unit test), gồm tiêu đề, SEV, Chỉ huy, các mốc thời gian (bắt đầu,
  khai báo, Resolved, MTTA, MTTR), nhóm gắn, các ô văn bản, bảng việc cần làm, và các **cập nhật** (status update) của
  Incident làm dòng thời gian. Không đưa ghi chú nội bộ / tên người dùng chưa cần.
- Audit log: `postmortem.create`, `postmortem.update`, `postmortem.publish`, `postmortem.unpublish`,
  `postmortem.action_add` / `_update` / `_remove`.
- Metrics: `alert_api_postmortem_actions_open{overdue="true|false"}`.

## API (thêm)

| Method | Đường dẫn | Ghi chú |
|---|---|---|
| GET | `/api/incidents/{id}/postmortem` | `{ ... } \| 404` kèm `actions` |
| PUT | `/api/incidents/{id}/postmortem` | tạo / sửa `{ summary, impact, rootCause, whatWentWell, whatWentWrong, startedAt? }` |
| POST | `/api/incidents/{id}/postmortem/publish` · `/unpublish` | công bố cần Incident đã Resolved (409 nếu chưa) |
| GET | `/api/incidents/{id}/postmortem.md` | `text/markdown`, tải file `INC-N-postmortem.md` |
| POST | `/api/incidents/{id}/postmortem/actions` | `{ title, ownerId?, dueDate? }` (cần đã có postmortem) |
| PATCH / DELETE | `/api/postmortem-actions/{id}` | `{ title?, ownerId?, dueDate?, done? }`; xoá chỉ khi chưa xong |
| GET | `/api/postmortem-actions?owner=me&status=open\|overdue\|done` | danh sách việc, kèm `incident { id, number, title }` |
| GET | `/api/incidents/stats?months=6` | theo tháng: `count` theo SEV, `mttaSeconds` / `mttrSeconds` (`avg`, `p50`), `missingPostmortems` |
| GET | `/api/incidents`, `/api/incidents/{id}` | thêm `startedAt`, `postmortemStatus` (`none\|draft\|published`) |

Mọi người đăng nhập dùng được (như các lệnh Incident khác).

## Web

- Chi tiết Incident: thẻ **Postmortem** (chưa có → nút "Viết postmortem"; có → trạng thái + mở). Incident `SEV1`/`SEV2`
  đã Resolved mà chưa công bố → nhãn "Thiếu postmortem".
- Trang **Postmortem** của Incident (`/dashboard/incidents/{id}/postmortem`): các ô văn bản (textarea), mốc thời gian
  (sửa `startedAt`), MTTA / MTTR tính sẵn, bảng việc cần làm (thêm, sửa người / hạn, đánh dấu xong, xoá), nút Lưu,
  Công bố / Về nháp, **Tải Markdown**. Xem trước Markdown để sau.
- Màn Incidents: cột "Postmortem", lọc "Thiếu postmortem".
- Mục mới **Thống kê Incident** (`/dashboard/incidents/stats`): chọn 3 / 6 / 12 tháng; bảng theo tháng (SEV1–4, tổng,
  MTTA, MTTR, thiếu postmortem); cột tổng có thanh ngang tô theo SEV bằng MUI. Frontend chưa có thư viện biểu đồ,
  không thêm dependency.
- **Việc của tôi**: tab trong màn Incidents liệt kê việc cần làm của người đang đăng nhập (đang mở / quá hạn).
- Nhãn Audit log và timeline cho các sự kiện mới.

## Kiểm

- `cargo test`: `render_postmortem_md` (đủ ô, ô rỗng, ký tự Markdown đặc biệt trong tiêu đề), tính MTTA / MTTR, chia
  tháng theo múi giờ (Incident lúc 23:30 UTC ngày cuối tháng).
- Postgres thật + Telegram giả: tạo / sửa / công bố (409 khi chưa Resolved), reply Telegram khi công bố, về nháp, việc
  cần làm (thêm, xong, quá hạn, xoá việc đã xong → 409), `started_at` khi khai báo / gắn nhóm sớm hơn / sửa tay sau
  `declared_at` → 400, thống kê với Incident mở lại, xuất `.md`, xoá Incident thì postmortem + việc bị xoá theo; migration
  trên DB đã có Incident (điền `started_at`).
- Frontend: `tsc`, `lint`, `vitest`, `next build`, mở màn 1280 / 390 px.
- Cập nhật `design/L1.md` (bảng lưu trữ, API), `design/L3.md`, `backend/README.md`, bộ kiểu / endpoint / hook frontend.

## Câu hỏi (có mặc định)

1. Một Incident có **tối đa một** postmortem, ô văn bản cố định (tóm tắt, ảnh hưởng, nguyên nhân, làm tốt, chưa tốt)?
   **Mặc định: có.** Mẫu tuỳ chỉnh để sau.
2. Chỉ **công bố** được khi Incident đã Resolved; viết nháp lúc nào cũng được? **Mặc định: có.**
3. Mọi người đăng nhập được viết / sửa / công bố postmortem và việc cần làm (không giới hạn Chỉ huy)? **Mặc định: có.**
4. MTTA = khai báo − bắt đầu sự cố, MTTR = Resolved − bắt đầu sự cố; bắt đầu = nhóm gắn sớm nhất, sửa tay được?
   **Mặc định: có.**
5. Thống kê chia tháng theo `Asia/Ho_Chi_Minh`, theo ngày **khai báo**, hiện trung bình + trung vị? **Mặc định: có.**
6. "Thiếu postmortem" chỉ tính `SEV1` / `SEV2` đã Resolved? **Mặc định: có**; SEV3 / SEV4 không bắt buộc.
7. Công bố postmortem gửi **một reply** vào luồng Telegram của Incident (có link web); các sửa khác chỉ ghi timeline
   quiet? **Mặc định: có.**
8. Việc cần làm chỉ theo dõi trên web (tab "Việc của tôi", nhãn quá hạn), **không** nhắc qua Telegram ở giai đoạn này?
   **Mặc định: có**; nhắc qua tin riêng để sau.
9. Xuất chỉ **Markdown**, gồm các cập nhật của Incident nhưng **không** gồm ghi chú nội bộ? **Mặc định: có.**

## Ghi chú khi code (22/12/2026)

- Backend không có cấu hình địa chỉ web công khai, nên reply Telegram khi công bố **không có link**: "📝 Đã công bố
  postmortem" + tóm tắt (tối đa như một cập nhật) + "Xem đầy đủ trên web, mục Postmortem của Incident".
- Thêm sự kiện quiet `action_reopened` (bỏ đánh dấu xong) ngoài các sự kiện trong plan.
- `postmortem_updated` không ghi khi sự kiện gần nhất của Incident là `postmortem_created` / `_updated` của cùng người
  trong 10 phút; Audit log vẫn ghi mọi lần sửa có thay đổi.
- Việc cần làm sửa được người phụ trách / hạn khi chưa xong; Audit log `postmortem.action_update` ghi các trường đổi.
- Chia tháng theo múi giờ kiểm bằng e2e (Incident lúc 16:30 / 17:30 UTC ngày 30/11) thay cho `cargo test`, vì phép chia
  nằm trong SQL; `cargo test` kiểm giờ Việt Nam trong bản Markdown.
- Nút "Công bố" trên web tắt khi còn sửa chưa lưu hoặc Incident chưa Resolved.
