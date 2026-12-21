# Plan — L2 giai đoạn 2: Escalation

Thiết kế: [`../L2.md`](../L2.md) (quyết định 2, 4, 5, 6 đã chốt 21/12/2026). Trạng thái: **đã duyệt "dùng mặc định" 21/12/2026**, code xong.

## Phạm vi

Làm: Escalation policy (các bước, chờ N phút, lặp K lần) gắn vào Route; khi tới bước thì mention người cần báo trong
group của Destination và nhắn riêng từ bot; dừng / chạy lại theo trạng thái nhóm; màn quản lý; Audit log.
Không làm: gọi điện / SMS, nút bấm trong tin riêng, silence (giai đoạn 3).

## Mô hình

- **Escalation policy**: tên (duy nhất), danh sách bước (1–10), số lần lặp thêm `repeat` (0–5).
- **Bước**: đích = một Lịch trực (báo người đang trực lúc tới bước) **hoặc** một người cụ thể; `wait_minutes` (1–1440) =
  chờ bao lâu sau bước này thì sang bước kế.
- Nhóm Firing thuộc Route có policy: bước 1 chạy ngay ở lần `sweep` đầu tiên (trễ ≤ 30 s); bước `i+1` chạy sau
  `wait_minutes` của bước `i`. Hết bước cuối: còn lượt lặp thì sau `wait_minutes` của bước cuối quay lại bước 1, hết
  lượt thì dừng và ghi `escalation_exhausted`.
- Nhóm rời Firing (Ack / Snooze / Resolve, kể cả từ Telegram) → xoá tiến độ. Quay lại Firing (bỏ ack, hết snooze, ack
  timeout, unresolve) → chạy lại từ bước 1, lượt 0.
- Route có policy: bỏ qua Reminder; Ack timeout giữ nguyên.
- Đổi policy / bỏ policy khỏi Route hoặc sửa các bước: nhóm đang chạy giữ vị trí bước theo số thứ tự; bước vượt quá
  số bước mới thì coi như hết bước.

## Dữ liệu (migration `20261224000000_escalation.sql`, chỉ thêm bảng / cột)

| Bảng / cột | Nội dung |
|---|---|
| `escalation_policies` | `id`, `name` (duy nhất, 1–100), `repeat_count` (0–5, API gọi là `repeat`), `created_at`, `updated_at` |
| `escalation_steps` | `policy_id` (CASCADE), `position`, `schedule_id` (RESTRICT) hoặc `user_id`, đúng một trong hai, `wait_minutes` |
| `routes.escalation_policy_id` | FK, `ON DELETE RESTRICT`, NULL = không escalation |
| `alert_groups.escalation_step`, `escalation_round`, `next_escalation_at` | tiến độ, NULL khi không chạy |
| `direct_messages` | hàng đợi tin riêng: `id`, `alert_group_id`, `user_id`, `telegram_user_id`, `timeline_entry_id`, `status` (`pending` / `sent` / `skipped` / `failed`), `attempts`, `next_attempt_at`, `claimed_until`, `last_error`, `sent_at`, `created_at` |

Xoá Lịch trực đang được bước nào dùng → 409 (như Route).

## Xử lý (backend)

- `groups::escalations` chạy trong `sweep`, dưới `groups::lock`, sau `ack_timeouts`, trước `reminders`. Mỗi bước tới
  hạn: tính người nhận (lịch → `current_user_id`), ghi timeline loud `escalation` với `detail`
  `{ step, round, policy, scheduleName?, userId?, userName?, telegramUserId? }`, và nếu người nhận đã liên kết Telegram
  thì thêm một dòng `direct_messages`.
- Lịch không có ai trực lúc tới bước: timeline `escalation` ghi "không ai trực", không nhắn riêng, vẫn sang bước kế.
- `reminders` bỏ qua Route có `escalation_policy_id`.
- Reply trong group (đường dispatcher sẵn có): "🔔 Báo <a href="tg://user?id=…">Tên</a> (bước 2/3, lịch Ops)". Chưa
  liên kết Telegram thì chỉ tên dạng chữ.
- Dispatcher thêm vòng tin riêng: lấy `direct_messages` đến hạn (`FOR UPDATE SKIP LOCKED`, lease như `group_messages`).
  Lúc gửi mà nhóm đã rời Firing → `skipped`. Nội dung: số nhóm, tiêu đề, mức độ, Route, số alert đang firing, tên
  Destination để mở group. Lỗi 403 (người dùng chặn bot) → `failed`, không thử lại; lỗi khác → backoff như tin gốc,
  tối đa 5 lần.
- Nhóm đang trong bão (storm): tin tóm tắt thay cho reply trong group như hiện nay, nên mention trong group không gửi;
  tin riêng vẫn gửi.

## API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/escalation-policies` | đăng nhập | Kèm các bước (tên lịch / người), Route dùng |
| POST | `/api/escalation-policies` | Admin | `name`, `repeat`, `steps: [{ scheduleId? , userId?, waitMinutes }]` |
| PATCH | `/api/escalation-policies/{id}` | Admin | Trường nào không gửi thì giữ; `steps` gửi thì thay cả danh sách |
| DELETE | `/api/escalation-policies/{id}` | Admin | 409 nếu còn Route dùng |
| POST / PATCH `/api/routes` | | Admin | thêm `escalationPolicyId` |
| GET `/api/alert-groups/{id}` | | | thêm `escalation` `{ policyName, step, steps, round, repeat, nextAt }` khi đang chạy |

Audit log: `escalation_policy.create|update|delete`; `route.update` ghi thêm `escalationPolicyId`.
Metrics (gauge đọc DB): `alert_api_escalations_active`, `alert_api_direct_messages{status="pending"|"failed"}` (failed: 24 giờ qua).

## Web

- Màn Lịch trực (`/dashboard/oncall`) thêm tab "Escalation": mỗi policy một thẻ (các bước, số lần lặp, Route dùng);
  Admin có Thêm / Sửa / Xoá. Form: Tên, Lặp thêm, danh sách bước (chọn Lịch trực hoặc Người, Chờ N phút, thêm / xoá /
  đổi thứ tự).
- Form Route thêm "Escalation policy"; khi chọn thì ô Reminder bị khoá kèm ghi chú "Escalation thay cho Reminder".
  Bảng Routes thêm cột.
- Chi tiết nhóm: dòng "Escalation: bước 2/3, lượt 1/2, bước kế lúc …". Timeline hiện mục `escalation`.

## Kiểm

- `cargo test`: tính bước kế / lượt lặp / hết bước; render reply có mention và không mention; render tin riêng.
- Postgres thật: policy 2 bước (lịch → người, chờ 1 phút, lặp 1) gắn Route, gửi webhook, đợi qua các bước, kiểm
  timeline, `direct_messages`, reminder không chạy; Ack giữa chừng → dừng; bỏ ack → chạy lại bước 1; xoá policy đang
  dùng → 409; xoá lịch đang được bước dùng → 409.
- Bot thật (chat ID đã có): xem mention trong group và tin riêng tới tài khoản đã liên kết.
- Frontend: `tsc`, `lint`, `vitest`, mở màn ở 1280 / 375 px.

## Câu hỏi (có mặc định)

1. Mỗi bước có thời gian chờ riêng (`wait_minutes` trên từng bước)? **Mặc định: có.**
2. Lịch không ai trực lúc tới bước: ghi timeline "không ai trực" rồi sang bước kế theo thời gian chờ bình thường?
   **Mặc định: có.**
3. Đang bão: không mention trong group, tin riêng vẫn gửi? **Mặc định: có.**
4. Tin riêng không có nút Ack ở giai đoạn này (Ack trong group hoặc web)? **Mặc định: không có nút.**
5. Quản lý policy đặt thành tab trong màn Lịch trực thay vì menu riêng? **Mặc định: tab trong màn Lịch trực.**
6. Giới hạn: tối đa 10 bước, lặp thêm 0–5 lần, chờ 1–1440 phút? **Mặc định: như trên.**
