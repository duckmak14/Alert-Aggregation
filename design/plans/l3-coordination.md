# Plan — L3 giai đoạn 2: Phối hợp

Thiết kế: [`../L3.md`](../L3.md). Trạng thái: **đã duyệt "dùng mặc định" 22/12/2026**. Mức **Lớn**: có migration, thêm đường nhận
lệnh từ Telegram (nút + lệnh trong group), tạo Incident và gắn nhóm từ Telegram (đường ghi mới vào Alert Group).
Xây trên giai đoạn 1 ([`l3-incident.md`](l3-incident.md), PR #34).

## Phạm vi

Làm:
1. **Responder**: thêm người hỗ trợ vào Incident (chọn người, hoặc "người đang trực" của một Lịch trực), báo họ bằng tin
   riêng từ bot + mention trong reply của Incident; người được báo bấm **Tham gia** (tin riêng hoặc web).
2. **Khai báo Incident từ Telegram**: nút `🚨 Incident` dưới tin gốc của nhóm, có bước xác nhận.
3. **Lệnh trong group Telegram**: `/update` (và đổi trạng thái) bằng cách reply vào tin gốc Incident.
4. **Gợi ý gắn nhóm**: nhóm mới đang mở có cùng `cluster` + `namespace` với nhóm của một Incident đang mở → hiện gợi ý
   trên web (chi tiết Incident, chi tiết nhóm). Không tự gắn.

Không làm (để sau / giai đoạn 3): tự escalation khi responder không tham gia, gọi điện / SMS, gợi ý qua Telegram,
`/note` / `/sev` / `/commander` trong Telegram, postmortem, thống kê.

## Mô hình

- **Responder** của Incident: một người dùng, kèm `added_by`, `added_at`, `via` (`user` | `schedule` + tên lịch),
  `joined_at` (bấm Tham gia). Chỉ huy không cần là responder. Gỡ responder được; thêm lại người đã có là lỗi 409.
- Thêm theo **Lịch trực** = lấy người đang trực lúc bấm (L2 `oncall::current_and_next`), ghi tên lịch. Lịch trống → 400.
- **Báo**: mỗi responder mới → 1 tin riêng (nếu đã liên kết Telegram) có nút **Tham gia** + link web; sự kiện loud
  `responder_added` trên timeline Incident → reply trong group có mention. Chưa liên kết Telegram → chỉ mention bằng tên,
  web hiện "chưa liên kết Telegram".
- **Tham gia**: sự kiện quiet `responder_joined` (tin gốc Incident hiện "👥 Hỗ trợ: A ✓, B" — ✓ = đã tham gia).

## Dữ liệu (migration `20261227000000_incident_coordination.sql`)

- Bảng `incident_responders` (`incident_id` FK cascade, `user_id`, `added_by`, `via`, `schedule_id` NULL,
  `added_at`, `joined_at` NULL), PK `(incident_id, user_id)`.
- `direct_messages`: thêm `incident_id UUID NULL` (FK cascade), `alert_group_id` bỏ `NOT NULL`, thêm CHECK đúng một trong
  hai cột có giá trị. Dispatcher tin riêng dùng chung (lease, retry, `classify`), render theo loại.
- Không đổi bảng khác. Chỉ thêm / nới ràng buộc, không xoá dữ liệu.

## Xử lý (backend)

**Responder**
- `POST /api/incidents/{id}/responders` `{ userId? | scheduleId? }` → thêm, event loud, xếp tin riêng. Mọi người đăng
  nhập (như các lệnh Incident khác). `DELETE /api/incidents/{id}/responders/{userId}` → event quiet `responder_removed`.
- `POST /api/incidents/{id}/join` → người gọi tự tham gia (nếu chưa là responder thì thêm luôn, `via = self`).
- Incident đã Resolved → thêm responder trả 409. Tin riêng xếp lúc Incident Resolved trước khi gửi → `skipped`.
- Mọi lệnh dưới `groups::lock` (như giai đoạn 1), ghi Audit log `incident.responder_add` / `_remove`.

**Telegram — nút trên tin gốc nhóm** (chỉ khi `Telegram__Actions=true`)
- Thêm nút `🚨 Incident` (hàng riêng) khi nhóm chưa thuộc Incident mở và chưa Resolved. Bấm → đổi bàn phím thành
  `Khai báo INC cho #N? [Xác nhận] [Huỷ]` (giống menu Snooze). Xác nhận → tạo Incident với mặc định của giai đoạn 1
  (tiêu đề nhóm, SEV gợi ý, Destination của Route, Chỉ huy = người bấm), dùng chung hàm với API `create`.
- `callback_data` mới: `v1:incm:<id>`, `v1:inc:<id>`, giữ kiểm `group_messages.id` khớp chat + message như cũ.
- Người chưa liên kết / bị khoá → báo như nút hiện có.

**Telegram — tin riêng responder**
- Nút `Tham gia` (`v1:join:<direct_messages.id>`): kiểm tin riêng đúng chat + message, đúng người nhận.

**Telegram — lệnh trong group**
- `allowed_updates` giữ nguyên; xử lý thêm `message` trong group/supergroup có text bắt đầu `/update` (hoặc `/update@bot`).
  Bot ở privacy mode vẫn nhận lệnh và reply vào tin của bot.
- Xác định Incident: tin được reply là tin gốc Incident (`incident_messages` khớp `chat_id` + `message_id`) hoặc một
  reply của bot trong luồng đó. Không reply → nếu chat chỉ có **một** Incident mở có tin gốc ở đó thì dùng nó, không thì
  bot trả lời hướng dẫn reply vào tin gốc.
- Cú pháp: `/update [investigating|identified|monitoring|resolved] <nội dung>` (từ đầu là trạng thái thì đổi trạng thái).
  Đi qua cùng hàm với API `post_update` → reply loud do dispatcher gửi như trên web. Lỗi (chưa liên kết, nội dung rỗng,
  chuyển trạng thái sai) → bot reply ngắn vào lệnh; thành công không reply thêm.
- Chỉ người đã liên kết Telegram và không bị khoá được dùng lệnh; Audit / timeline ghi nguồn `telegram`.

**Gợi ý gắn nhóm**
- Tính khi đọc, không lưu bảng. Nhãn của nhóm: `cluster`, `namespace` lấy từ `group_key`, thiếu thì từ alert đang firing
  của nhóm (giá trị chung). Gợi ý = nhóm đang mở, chưa thuộc Incident mở, có **cả hai** nhãn trùng với một nhóm của
  Incident; tối đa 10.
- `GET /api/incidents/{id}` thêm `suggestedGroups`; `GET /api/alert-groups/{id}` thêm `suggestedIncident`
  `{ id, number, title } | null`.

## API (thêm)

| Method | Đường dẫn | Ghi chú |
|---|---|---|
| POST | `/api/incidents/{id}/responders` | `{ userId }` hoặc `{ scheduleId }` |
| DELETE | `/api/incidents/{id}/responders/{userId}` | |
| POST | `/api/incidents/{id}/join` | người gọi tham gia |
| GET | `/api/incidents/{id}` | thêm `responders`, `suggestedGroups` |
| GET | `/api/alert-groups/{id}` | thêm `suggestedIncident` |
| GET | `/api/users/options` | danh sách `{ id, name }` người dùng đang hoạt động, mọi người đăng nhập (để chọn responder / Chỉ huy không cần quyền Admin) |

## Web

- Chi tiết Incident: thẻ **Người hỗ trợ** (tên, qua lịch nào, đã tham gia / chưa, chưa liên kết Telegram), nút Thêm
  (chọn người hoặc lịch trực), Gỡ, nút **Tham gia** cho người đang xem. Ô chọn Chỉ huy dùng `/api/users/options` → mọi
  người chọn được (bỏ giới hạn Admin của giai đoạn 1).
- Thẻ **Nhóm có thể liên quan** (từ `suggestedGroups`) với nút Gắn.
- Chi tiết nhóm: dòng "Có thể thuộc INC-N" + nút Gắn khi có `suggestedIncident`.
- Timeline Incident: mô tả `responder_added` / `_removed` / `_joined`.

## Kiểm

- `cargo test`: parse `callback_data` mới, parse lệnh `/update` (có / không trạng thái, `@bot`), render tin riêng
  responder, dòng "👥 Hỗ trợ".
- Postgres thật + Telegram giả: thêm responder (người / lịch) → tin riêng + reply mention; Tham gia (web, nút) → tin gốc
  có ✓; nút `🚨 Incident` → menu xác nhận → Incident tạo, nhóm gắn, escalation dừng; bấm trùng / nhóm đã thuộc Incident;
  `/update` reply tin gốc, không reply với một / nhiều Incident, đổi trạng thái sai, người chưa liên kết; gợi ý nhóm cùng
  `cluster` + `namespace`; migration trên DB đã có dữ liệu (tin riêng cũ vẫn gửi được).
- Bot thật (chat ID đã có): bấm nút, gõ `/update` trong group.
- Frontend: `tsc`, `lint`, `vitest`, `next build`, mở màn 1280 / 390 px.
- Cập nhật `design/L1.md` (bảng lưu trữ, API, nút Telegram), `design/L3.md`, `backend/README.md`, bộ kiểu / endpoint /
  hook frontend.

## Câu hỏi (có mặc định)

1. Báo responder bằng **một tin riêng + mention**, không tự nhắc lại / escalation khi họ không tham gia? **Mặc định: có**;
   nhắc lại để sau.
2. Thêm responder theo Lịch trực = chỉ người **đang trực lúc thêm** (không theo đổi ca sau đó)? **Mặc định: có.**
   Không dùng Escalation policy cho responder (policy vẫn chỉ cho Alert Group).
3. Mọi người đăng nhập được thêm / gỡ responder (như các lệnh Incident khác)? **Mặc định: có.**
4. Nút `🚨 Incident` dưới tin gốc nhóm có **bước xác nhận**, và chỉ hiện khi `Telegram__Actions=true`? **Mặc định: có.**
5. Khai báo từ Telegram dùng mặc định của giai đoạn 1 (Chỉ huy = người bấm, Destination của Route), sửa thêm trên web?
   **Mặc định: có.**
6. Chỉ thêm lệnh `/update` (kèm trạng thái tuỳ chọn) trong Telegram; SEV / Chỉ huy / ghi chú vẫn làm trên web?
   **Mặc định: có.**
7. `/update` thành công thì bot **không** trả lời thêm (reply cập nhật của Incident đã đủ); chỉ trả lời khi lỗi?
   **Mặc định: có.**
8. Gợi ý gắn nhóm theo **cả `cluster` và `namespace`**, chỉ trên web, không tự gắn, không gửi Telegram? **Mặc định: có.**
9. Thêm `GET /api/users/options` để người không phải Admin chọn được Chỉ huy / responder (chỉ trả `id`, `name`)?
   **Mặc định: có.**

## Ghi chú khi code (22/12/2026)

- `/update` reply vào một **reply** của bot (không phải tin gốc) không xác định được Incident (không lưu `message_id` của
  reply); khi đó dùng quy tắc "Incident đang mở duy nhất của chat", nhiều Incident thì bot hướng dẫn reply vào tin gốc.
- `incident_responders` có thêm `schedule_name` (giữ tên lịch lúc thêm, lịch bị xoá vẫn hiện được).
- Incident đổi giữa mở / Resolved thì tin gốc của các nhóm gắn được sửa, để nút `🚨 Incident` ẩn / hiện đúng.
- Bấm `✅ Khai báo Incident` kiểm lại dưới `groups::lock`: nhóm vừa được người khác gắn vào Incident mở → báo "Nhóm đã
  thuộc INC-N", không tạo Incident thứ hai.
- Tin riêng mời hỗ trợ bị bỏ (`skipped`) nếu lúc gửi Incident đã Resolved, người đó đã tham gia, hoặc đã bị gỡ.
- Ô chọn Chỉ huy trên web dùng `/api/users/options` cho mọi người (bỏ giới hạn Admin của giai đoạn 1).
