# Plan — L1 giai đoạn 3 "Act": thao tác Alert Group ngay trong Telegram

Nhánh code dự kiến `feat/l1-act` (cắt từ `main` khi duyệt). Mức **Lớn**: migration, chạm vòng đời (ack timeout, Reminder),
thêm đầu vào mới từ Telegram và ánh xạ người dùng Telegram sang tài khoản (quyền). **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Người trực xử lý cảnh báo ngay trên tin Telegram, không phải mở web:

- Nút **Ack / Unack / Snooze / Unsnooze / Resolve** dưới tin gốc, đổi theo trạng thái nhóm.
- **Ack timeout**: nhóm đã ack mà quá hạn chưa xong thì trở lại Firing và báo lại.
- **Reminder**: nhóm Firing chưa ai ack thì nhắc lại theo chu kỳ.

Điều kiện bắt đầu: Shadow đã chạy song song receiver cũ ít nhất 1 tuần và không lệch (xem mục 8).

Ngoài phạm vi: outgoing webhook (tách plan riêng, câu Q8), lệnh dạng chữ (`/ack 12`), nhiều bot, messenger khác Telegram,
escalation / lịch trực (L2).

## 2. Nhận thao tác từ Telegram

- Nút là `inline_keyboard` gắn vào tin gốc khi `sendMessage` / `editMessageText`. Bàn phím là một phần của nội dung đã render,
  nên vẫn đi qua cơ chế hash + desired state sẵn có: trạng thái đổi → tin gốc được sửa kèm bàn phím mới.
- `callback_data` (tối đa 64 byte): `v1:<action>:<group_message_id>[:<tham số>]`, ví dụ `v1:ack:123`, `v1:snz:123:60`.
  Không tin dữ liệu này: kiểm `group_messages.id` tồn tại **và** `chat_id`, `message_id` của callback khớp đúng tin đó.
- Cách nhận callback (Q1). Mặc định **long polling `getUpdates`**: chỉ cần gọi ra ngoài như hiện tại, không cần mở URL công
  khai cho Telegram gọi vào. Chỉ **một** replica poll: giữ advisory lock riêng (khác `groups::lock`), replica khác chờ thay thế.
  Offset lưu trong DB để đổi replica không xử lý lại.
- Xử lý một callback: tra người dùng (mục 3) → chạy đúng `groups::Command` như API web, trong transaction có `groups::lock`
  → `answerCallbackQuery` báo kết quả ("Đã ack #12", "Nhóm đã resolve", "Tài khoản chưa liên kết") → tin gốc được sửa qua
  dispatcher như mọi thay đổi khác. Bấm trùng / bấm nút cũ: lệnh không hợp lệ với trạng thái hiện tại thì chỉ báo lại, không lỗi.

## 3. Liên kết tài khoản Telegram (Q2, Q3)

- Mặc định: chỉ **người dùng đã liên kết** mới bấm được nút; mọi tài khoản đã đăng nhập đều có quyền như trên web.
- Liên kết: trên web (trang hồ sơ) bấm "Liên kết Telegram" → nhận mã một lần 8 ký tự, hết hạn 10 phút (DB chỉ lưu SHA-256)
  → nhắn riêng cho bot `/link <mã>` → bot trả lời "Đã liên kết với <email>". Gỡ liên kết trên web.
- Một Telegram user chỉ gắn với một tài khoản. Timeline ghi người thực hiện là tài khoản đó, kèm `via: telegram`.

## 4. Nút theo trạng thái (Q4)

| Trạng thái nhóm | Nút |
|---|---|
| Firing | `Ack` · `Snooze ▾` · `Resolve` |
| Acknowledged | `Unack` · `Snooze ▾` · `Resolve` |
| Snoozed | `Unsnooze` · `Resolve` |
| Resolved | không có nút |

`Snooze ▾` mở hàng thứ hai: `1 giờ` · `4 giờ` · `24 giờ` · `Huỷ`. Resolve bấm là làm luôn, không hỏi xác nhận
(grace period 10 phút đã có sẵn).

## 5. Ack timeout và Reminder (Q5, Q6)

Cấu hình **theo Route**, mặc định **tắt** (`NULL`) để không đổi hành vi hiện tại khi deploy:

- `routes.ack_timeout_minutes`: nhóm Acknowledged quá hạn kể từ lúc ack → về Firing, bỏ Owner, sự kiện loud `ack_timeout`.
- `routes.reminder_minutes`: nhóm Firing chưa ack → sự kiện loud `reminder` sau mỗi N phút, tối đa 3 lần cho mỗi lần Firing.
  Ack, snooze hay resolve thì dừng nhắc.
- Cả hai chạy trong `sweep` hiện có, dưới `groups::lock`. Sự kiện loud nên đi qua reply như các sự kiện khác, không cần đường gửi mới.

## 6. Dữ liệu — một migration mới, chỉ thêm

```sql
ALTER TABLE users ADD COLUMN telegram_user_id BIGINT UNIQUE;
CREATE TABLE telegram_link_codes (
    code_hash  TEXT PRIMARY KEY,                 -- SHA-256, không lưu mã rõ
    user_id    UUID NOT NULL REFERENCES users ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE TABLE telegram_poll_state (id BOOLEAN PRIMARY KEY DEFAULT TRUE, update_offset BIGINT NOT NULL DEFAULT 0);
ALTER TABLE routes ADD COLUMN ack_timeout_minutes INT, ADD COLUMN reminder_minutes INT;
ALTER TABLE alert_groups ADD COLUMN acked_at TIMESTAMPTZ, ADD COLUMN reminders_sent INT NOT NULL DEFAULT 0,
                         ADD COLUMN next_reminder_at TIMESTAMPTZ;
```

## 7. API, cấu hình, frontend

- API: `POST /api/me/telegram-link` (tạo mã), `DELETE /api/me/telegram-link`; `GET /api/auth/me` thêm `telegramLinked`;
  `RouteDto` / `RouteInput` thêm `ackTimeoutMinutes`, `reminderMinutes`. Sửa đủ bộ theo mục 4 của `CLAUDE.md`.
- Cấu hình: `Telegram:Actions` (mặc định `false`), là công tắc riêng cho nút và poller, độc lập với `Telegram:Enabled`.
- Frontend: nút liên kết Telegram ở trang hồ sơ / menu tài khoản; 2 ô số trong form Route; timeline hiện "qua Telegram".

## 8. Chạy song song và bật dần

1. Deploy với `Telegram__Actions=false`: chỉ thêm cột và màn hình, hành vi gửi tin như Shadow.
2. Liên kết tài khoản cho nhóm trực, bật `Actions` trên một Destination thử, rồi mới bật cho chat chính.
3. Rút lui: `Telegram__Actions=false` → bỏ nút ở lần sửa tin kế tiếp, không cần deploy lại.

## 9. Các bước

1. Migration + cấu hình + kiểu dữ liệu.
2. Render bàn phím trong `render.rs` (hàm thuần, có test), đưa vào hash.
3. Poller `getUpdates` + xử lý callback + `/link`, kèm test cho phần parse `callback_data`.
4. API liên kết + frontend hồ sơ.
5. Ack timeout + Reminder trong `sweep`; cấu hình Route (BE + FE).
6. Cập nhật `design/L1.md` (vòng đời, bảng lưu trữ, API), `backend/README.md`.

## 10. Kiểm

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; FE `pnpm lint`, `tsc`, `pnpm test`, `pnpm build`.
- Telegram giả (`Telegram__ApiBase`): bấm nút từ 2 người, bấm trùng, nút cũ, callback giả mạo (sai chat / sai message),
  người chưa liên kết, 2 replica chỉ một poller.
- Bot thật trên group thử: liên kết, ack / snooze / resolve, ack timeout và Reminder với thời gian ngắn.

## 11. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Q1 — Nhận callback:** long polling `getUpdates`, một replica poll (mặc định) hay `setWebhook` (cần URL HTTPS công khai
   cho Telegram gọi vào)?
2. **Q2 — Ai bấm được nút:** chỉ người đã liên kết tài khoản (mặc định), hay cho mọi thành viên chat và ghi tên Telegram?
3. **Q3 — Liên kết:** mã một lần nhắn riêng cho bot `/link <mã>` (mặc định)?
4. **Q4 — Bộ nút:** như bảng mục 4, Snooze 1 / 4 / 24 giờ, Resolve không hỏi xác nhận (mặc định)?
5. **Q5 — Ack timeout:** theo Route, mặc định tắt; hết hạn → về Firing, bỏ Owner, loud (mặc định)?
6. **Q6 — Reminder:** theo Route, mặc định tắt; tối đa 3 lần cho mỗi lần Firing (mặc định)?
7. **Q7 — Công tắc:** thêm `Telegram:Actions` riêng, mặc định `false` (mặc định)?
8. **Q8 — Outgoing webhook:** tách thành plan riêng sau khi nút chạy ổn (mặc định), hay làm chung đợt này?
