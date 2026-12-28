# Destination nhiều loại: Telegram, Email, Webhook, MS Teams

Trạng thái: **đã duyệt, dùng mặc định R1–R5** (28/12/2026). Code trên nhánh `feat/destination-kinds`. Thay cho mô hình "Kênh gửi" riêng của `outgoing-email-webhook.md` (PR #43).

## 1. Mục tiêu
Người dùng chỉ thấy **một khái niệm Destination**. Khi tạo, họ chọn loại: Telegram, Email, Webhook hoặc MS Teams.
Route chọn Destination từ một danh sách chung (tối đa 5). Trang "Kênh gửi" và `/api/channels` bị bỏ.

## 2. Đã chốt (28/12/2026)
| # | Quyết định |
|---|---|
| Q1 | Gộp hẳn Kênh gửi vào Destination. Bỏ trang "Kênh gửi", `/api/channels`, `route_channels`. |
| Q2 | Lần này làm 4 loại: `telegram`, `email`, `webhook`, `msteams`. Teams dùng Workflows (Power Automate), chỉ gửi. Teams Bot có nút bấm để sau. |
| Q3 | Email, Webhook và Teams nhận 3 sự kiện như PR #43: mở (gồm reopen), tăng mức, resolve. |
| Q4 | Secret HMAC và URL Teams được mã hoá, không bao giờ trả ra API. URL webhook và danh sách email chỉ Admin xem được. Người dùng thường chỉ thấy tên, loại, trạng thái, `minSeverity`. |
| Q5 | Giữ cột `chat_id` / `message_thread_id` cho Telegram (đổi thành nullable). Thêm `config JSONB` cho các loại khác. Có CHECK theo `kind`. |

Dữ liệu trên cụm lúc chốt:
- `destinations`: 1 dòng (Telegram);
- `notification_channels`: 1 dòng;
- `route_channels` và `channel_deliveries`: 0 dòng.

## 3. Hai cách gửi, chọn theo khả năng của loại
| Khả năng | telegram | email | webhook | msteams |
|---|---|---|---|---|
| Tin sống (một tin gốc, sửa khi đổi trạng thái), reply timeline | ✔ | ✘ | ✘ | ✘ |
| Nút ack / resolve / Incident gọi ngược | ✔ | ✘ | ✘ | ✘ |
| Link mở nhóm trên web (`PublicUrl`) | ✔ | ✔ | trường `url` | nút `Action.OpenUrl` |
| Tin tóm tắt bão | ✔ | xem R1 | xem R1 | xem R1 |
| Tin Incident | ✔ | xem R2 | xem R2 | xem R2 |

- **Tin sống** (`telegram`): giữ nguyên `group_messages`, `storms`, `incident_messages` và `messenger::dispatch`. Mọi truy vấn
  chọn Destination để tạo tin thêm điều kiện `d.kind = 'telegram'`.
- **Theo sự kiện** (các loại còn lại): dùng lại hàng đợi `channel_deliveries` và worker `channels::dispatch` của PR #43.
  Lease, backoff, phân lỗi Fatal / Transient, rate limit và quy tắc "không thêm việc khi còn việc chưa gửi" giữ nguyên.
  Hàng đợi chỉ đổi khoá từ kênh sang Destination.

## 4. Dữ liệu: migration `20270101000000_destination_kinds.sql` (chỉ thêm và chép)
```sql
ALTER TABLE destinations
  ADD COLUMN kind TEXT NOT NULL DEFAULT 'telegram' CHECK (kind IN ('telegram','email','webhook','msteams')),
  ADD COLUMN config JSONB NOT NULL DEFAULT '{}',
  ADD COLUMN secret_enc BYTEA,
  ALTER COLUMN chat_id DROP NOT NULL,
  ADD CONSTRAINT destinations_kind_target CHECK (
    (kind = 'telegram') = (chat_id IS NOT NULL) AND (kind = 'telegram' OR message_thread_id IS NULL));
```
- `config` theo loại:
  - email: `{"to": [...]}`;
  - webhook: `{"url": "https://..."}`;
  - msteams: `{}` (URL của flow nằm trong `secret_enc`, vì ai có URL đó là post được vào channel);
  - telegram: `{}`.
- `secret_enc`: HMAC của webhook hoặc URL Teams, mã hoá AES-256-GCM bằng `Channels__Secret` (giữ tên biến cũ, không đổi cấu hình
  cụm).
- Chép `notification_channels` → `destinations`:
  - giữ nguyên `id`, `kind`, `config`, `secret_enc`, `min_severity`, `enabled`;
  - nếu trùng tên thì thêm hậu tố ` (2)`;
  - ngưỡng bão lấy mặc định của bảng.
- Chép `route_channels` → `route_destinations`, `position` nối tiếp sau các Destination đã có của Route. Nếu vượt 5 thì
  migration vẫn chép, API sẽ chặn khi sửa Route (trên cụm hiện có 0 dòng).
- `channel_deliveries`:
  - thêm `destination_id UUID REFERENCES destinations ON DELETE CASCADE`;
  - điền bằng `channel_id`, đổi `channel_id` thành nullable;
  - thêm index `(destination_id, status)`.
- **Không xoá** `notification_channels`, `route_channels` hay `channel_deliveries.channel_id` ở bước này (xem R3).

## 5. Backend
| Chỗ | Sửa |
|---|---|
| `messenger/mod.rs` (`mark_dirty`, `attach`, `release_destination`) | Thêm `d.kind = 'telegram'` khi chọn Destination để tạo tin. |
| `routes/incidents.rs` (`declare`, kiểm `destination_id`) | Destination mặc định = Destination Telegram đầu tiên của Route. Chọn loại khác thì trả 400 (R2). |
| `channels/mod.rs` (`enqueue`) | Join `route_destinations` + `destinations` với `kind <> 'telegram'`, ghi `destination_id`. |
| `channels/dispatch.rs`, `send.rs` | Đọc Destination thay cho kênh. Thêm `send_msteams`: POST `{"type":"message","attachments":[{"contentType":"application/vnd.microsoft.card.adaptive","content":<card>}]}`. Card có tiêu đề, mức, trạng thái, Route, số alert và nút mở web. Trả 2xx là thành công, phân lỗi như webhook. |
| `routes/destinations.rs` | DTO thêm `kind`, `config` (chỉ Admin), `hasSecret`. Input theo loại, dùng lại phần validate của `routes/channels.rs` (email, URL, `AllowHttp`). Không đổi được `kind` sau khi tạo. `/test` chạy theo loại. Thêm `POST /destinations/{id}/retry-failed`. `DELETE` trả 409 khi còn Route dùng. Ngưỡng bão và topic chỉ áp dụng cho Telegram. |
| `routes/routing.rs` | Bỏ `channelIds` / `channels` và `check_channels`. Giới hạn 5 tính chung mọi loại. |
| `routes/channels.rs`, `routes/mod.rs` | Bỏ CRUD `/api/channels`. Giữ `GET /alert-groups/{id}/deliveries`, trả `destinationId` / `destinationName`. |
| Ghi log và audit | Không ghi URL, email hay secret vào log. Audit của Destination bỏ `config` / secret khỏi diff, chỉ ghi "đã đổi cấu hình". |

## 6. Frontend
- **Trang Destinations**:
  - danh sách có chip loại;
  - form tạo có ô chọn loại; các trường đổi theo loại: Telegram (chat, topic, bão), Email (danh sách địa chỉ), Webhook (URL,
    secret), Teams (URL flow);
  - khi sửa, secret và URL Teams để trống nghĩa là giữ nguyên;
  - thêm nút "Gửi lại các lần lỗi" cho loại gửi theo sự kiện.
- Bỏ trang, menu và path `channels`, cùng kiểu `NotificationChannel`, `endpoints.channels` và các hook liên quan.
- Form Route chỉ còn một ô chọn Destination, hiện biểu tượng loại.
- Chi tiết Alert Group: khung "Lịch sử gửi" hiện tên Destination.
- Sửa đủ bộ: `types/alerting.ts`, `utils/axios.ts`, `api/alerting.ts`.

## 7. Tài liệu
- `design/L1.md`:
  - bảng `destinations` (kind, config, secret);
  - bảng API;
  - bỏ `notification_channels` / `route_channels` khỏi mô tả dùng;
  - quy tắc chỉ Telegram có tin sống, bão và Incident.
- `backend/README.md`: bảng API; mục "Email và Webhook" đổi thành "Destination Email / Webhook / Teams", thêm cách tạo flow
  Teams.
- `outgoing-email-webhook.md`: ghi "đã thay bằng destination-kinds.md" ở đầu file.

## 8. Kiểm
- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`. Thêm test cho:
  - render Adaptive Card;
  - validate từng loại;
  - DTO che secret.
- `tsc`, `eslint`, `next build`.
- E2E trên DB mới và trên bản sao có dữ liệu cũ (1 kênh, 1 Route dùng kênh, 1 Destination Telegram):
  - migration chép đúng; kênh cũ thành Destination cùng id;
  - Route gồm Telegram + Email + Webhook + Teams (fake sink): Telegram vẫn tạo `group_messages`, 3 loại kia nhận đúng 3 sự
    kiện và không tạo `group_messages`;
  - người dùng thường không thấy `config`;
  - Incident mặc định chọn Destination Telegram;
  - 2 replica không gửi trùng.
- Chưa thử được: Alertmanager thật, cụm OpenShift thật, lượng alert thật, SMTP thật, flow Teams thật.

## 9. Triển khai
Merge và deploy là các bước duyệt riêng. Trước khi deploy phải backup DB như `deploy/README.md`. Image cũ
(`0.1.0-e4a614d`) vẫn chạy được trên schema mới, vì bước này chỉ thêm cột và bảng cũ vẫn còn, nên rollback được.

## 10. Câu hỏi còn mở (mặc định đã đề xuất)
- **R1. Bão với loại gửi theo sự kiện.** Mặc định: lần này **không gộp**. Mỗi nhóm vẫn là một tin. Rate limit
  30 tin/phút/Destination làm hàng đợi giãn ra chứ không mất tin. Gộp thành thư tóm tắt để sau.
- **R2. Incident.** Mặc định: chỉ Destination Telegram nhận tin Incident. Destination mặc định khi khai báo là Destination
  Telegram đầu tiên của Route; chọn loại khác thì trả 400.
- **R3. Bảng cũ.** Mặc định: migration này chỉ thêm và chép. Sau 1–2 tuần chạy ổn mới làm một migration riêng để xoá
  `notification_channels`, `route_channels`, `channel_deliveries.channel_id` (việc đó duyệt riêng).
- **R4. API cũ.** Mặc định: bỏ hẳn `/api/channels` và `channelIds` trong API Route, không giữ alias, vì chưa có client ngoài nào
  dùng.
- **R5. Email.** Mặc định: email vẫn cần `Smtp__*` trên cụm như PR #43. Chưa cấu hình SMTP thì form vẫn cho tạo, kèm cảnh báo,
  và lần gửi sẽ `failed`.
