# Plan — L2 giai đoạn 1: Lịch trực

Thiết kế: [`../L2.md`](../L2.md). Người dùng duyệt "code theo mặc định" ngày 21/12/2026 (Q1–Q8 trong `L2.md`).

## Phạm vi

Làm: Lịch trực xoay vòng + ca thay tạm, màn Lịch trực, Route gắn lịch, hiện người đang trực ở tin gốc Telegram và chi
tiết nhóm, Audit log. Không làm: escalation, mention, tin riêng, silence (giai đoạn 2, 3).

## Dữ liệu (migration `20261223000000_oncall_schedules.sql`, chỉ thêm bảng / cột)

| Bảng / cột | Nội dung |
|---|---|
| `oncall_schedules` | `id`, `name` (duy nhất, 1–100 ký tự), `shift_days` (1–28), `handoff_time` (TIME, giờ VN), `start_date` (DATE), `current_user_id` (cache người đang trực), `created_at`, `updated_at` |
| `oncall_schedule_members` | `schedule_id`, `position`, `user_id`; mỗi người tối đa một lần trong một lịch; 1–50 người |
| `oncall_overrides` | `id`, `schedule_id`, `user_id`, `starts_at`, `ends_at`, `created_by`, `created_at` |
| `routes.oncall_schedule_id` | FK tới `oncall_schedules`, `ON DELETE RESTRICT`, NULL = không gắn lịch |

Xoá lịch xoá luôn thành viên và ca thay tạm (CASCADE). Tài khoản không xoá được nên FK tới `users` không cần CASCADE.

## API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| GET | `/api/oncall/schedules` | đăng nhập | Kèm thành viên, người đang trực (`current`), người trực ca kế (`next`), Route dùng |
| POST | `/api/oncall/schedules` | Admin | `name`, `memberIds`, `shiftDays`, `handoffTime` "HH:MM", `startDate` "YYYY-MM-DD" |
| PATCH | `/api/oncall/schedules/{id}` | Admin | Như POST, trường nào không gửi thì giữ |
| DELETE | `/api/oncall/schedules/{id}` | Admin | 409 nếu còn Route dùng |
| GET | `/api/oncall/schedules/{id}/shifts?days=14` | đăng nhập | Các ca từ hiện tại tới `days` ngày sau (1–60), đã tính ca thay tạm; kèm danh sách ca thay tạm chưa kết thúc |
| POST | `/api/oncall/schedules/{id}/overrides` | đăng nhập | `userId`, `startsAt`, `endsAt`; người dùng thường chỉ được `userId` = chính mình; tối đa 31 ngày, `endsAt` phải sau hiện tại |
| DELETE | `/api/oncall/overrides/{id}` | Admin, người tạo, hoặc người trực thay | |
| PATCH `/api/routes/{id}`, POST `/api/routes` | | Admin | thêm `oncallScheduleId` |
| GET `/api/alert-groups/{id}` | | | thêm `oncall` `{ scheduleName, userName, telegramLinked }` khi nhóm đang mở và Route có lịch |

Token API (PAT) dùng được như các API khác (token Chỉ đọc chỉ GET).

## Quy tắc

- Thành viên phải là tài khoản đang hoạt động khi thêm vào lịch. Người bị khoá sau đó vẫn nằm trong vòng xoay; màn Lịch
  trực đánh dấu "đã khoá" để Admin sửa.
- Mọi đường đổi người đang trực (sửa lịch, ca thay tạm, `sweep` khi tới giờ bàn giao, gắn / bỏ lịch ở Route) chạy dưới
  `groups::lock` và gọi `mark_dirty` cho nhóm đang mở của các Route dùng lịch.
- Audit log: `oncall_schedule.create|update|delete`, `oncall_override.create|delete`, `route.update` ghi thêm
  `oncallScheduleId`.

## Web

- Menu nhóm Cảnh báo thêm "Lịch trực" (`/dashboard/oncall`), mọi người thấy.
- Mỗi lịch một thẻ: đang trực (đến khi nào, nhãn "trực thay"), ca kế, thành viên (cảnh báo chưa liên kết Telegram /
  đã khoá), Route dùng, nút Trực thay; Admin có Sửa / Xoá. Mở rộng thẻ xem các ca 14 ngày tới và ca thay tạm (xoá được).
- Form lịch: Tên, Thành viên (theo thứ tự chọn), Độ dài ca (ngày), Giờ bàn giao, Ngày bắt đầu (giờ Việt Nam).
- Form Route thêm "Lịch trực"; bảng Routes thêm cột "Lịch trực". Chi tiết nhóm hiện "Đang trực".

## Kiểm

- `cargo test`: hàm tính ca (biên giờ bàn giao, trước ngày bắt đầu, ca thay tạm chồng nhau, cắt ca theo ca thay tạm).
- Postgres thật: tạo lịch, gắn Route, gửi webhook, kiểm tin gốc có "Trực:", tạo ca thay tạm → `current_user_id` đổi và
  nhóm bị đánh dấu sửa tin; xoá lịch đang dùng → 409.
- Frontend: `tsc`, `lint`, `vitest`, mở màn ở 1280 / 375 px.
