# alert-api (Rust)

Backend của Alert Aggregation: nhận webhook Alertmanager, lưu Postgres, phục vụ API cho frontend.
Cùng nền với `logistics-be` (axum 0.8 + sqlx 0.8 + Postgres + JWT, cấu hình kiểu `appsettings.json`), gói trong một crate.

## Chạy

```bash
# Postgres: docker compose up -d postgres (ở thư mục gốc repo)
export Jwt__Secret="chuoi-bi-mat-dai-toi-thieu-32-ky-tu..."
export Admin__Email=admin@local Admin__Password=admin123   # tạo Admin đầu tiên khi bảng users trống
cargo run                                                  # http://localhost:5000
```

Biến môi trường ghi đè `appsettings.json` theo khoá, `:` đổi thành `__`
(vd `ConnectionStrings__Postgres`, `Server__Address`). Migration chạy tự động lúc khởi động (`Database__RunMigrations=false` để tắt).

## API

Thiết kế đầy đủ: [design/L1.md](../design/L1.md).

| Method | Đường dẫn | Ghi chú |
|---|---|---|
| GET | `/healthz` | probe |
| GET | `/metrics` | Prometheus text, không cần đăng nhập: snapshot pending / lỗi, nhóm đang mở, tuổi heartbeat, tin Telegram chờ / bị chặn, vòng lặp worker / dispatch. Rule: `deploy/k8s/monitoring.yaml` |
| POST | `/api/auth/login` | `{ email, password }` → `{ accessToken, user }` |
| GET | `/api/auth/me` | Bearer JWT; có `telegramLinked`, `mustChangePassword` |
| POST | `/api/me/password` | `{ currentPassword, newPassword }` (≥ 10 ký tự) → `{ accessToken, user }`; các phiên khác bị đăng xuất |
| GET / POST | `/api/users` | Admin. POST `{ email, displayName, roles }` → `{ user, temporaryPassword }` (mật khẩu tạm hiện một lần) |
| PATCH | `/api/users/{id}` | Admin. `{ displayName?, roles?, disabled? }`; không khoá / hạ quyền Admin cuối cùng, không tự khoá mình |
| GET | `/api/audit-log` | Admin. Lọc `actorId`, `targetType`, `targetId`, `action`, `from`, `to`, phân trang `page` / `pageSize` → `{ items, total }`. Thay đổi cấu hình / tài khoản và đăng nhập, giữ 365 ngày, không chứa bí mật |
| POST | `/api/users/{id}/reset-password` | Admin. → `{ user, temporaryPassword }`; đăng xuất mọi phiên của người đó |
| POST / DELETE | `/api/me/telegram-link` | POST: tạo mã liên kết một lần `{ code, expiresAt, botUsername }` (cần `Telegram__Actions=true`); DELETE: gỡ liên kết |
| POST | `/api/webhook/alertmanager` | Bearer **token của Integration**, payload webhook chuẩn (v4). Lưu snapshot rồi trả **202**; worker xử lý sau |
| GET | `/api/alert-groups` | lọc `status` (`open` mặc định, `all`, hoặc danh sách), `severity`, `routeId`, `integrationId`, `q`, `page`, `pageSize` |
| GET | `/api/alert-groups/summary` | số nhóm theo trạng thái, heartbeat từng Integration, top alertname |
| GET | `/api/alert-groups/{id}` | nhóm + alert + timeline + `messages` (trạng thái tin Telegram, `storm` = trong tin tóm tắt bão) + `stormId` |
| POST | `/api/alert-groups/{id}/{ack,unack,snooze,unsnooze,resolve,unresolve,notes}` | snooze: `{ minutes }` hoặc `{ until }`; notes: `{ text }` |
| GET / POST | `/api/integrations` | POST (Admin) trả `token` một lần duy nhất |
| PATCH / DELETE | `/api/integrations/{id}` | Admin |
| POST | `/api/integrations/{id}/rotate-token` | Admin, cấp token mới |
| GET / POST | `/api/routes` | Admin để tạo; trường `destinationId`, `ackTimeoutMinutes`, `reminderMinutes` (có thể `null` = tắt) |
| PATCH / DELETE | `/api/routes/{id}` | Admin; Route mặc định không xoá được. Gán `destinationId` → gửi bù tin gốc cho nhóm đang mở |
| POST | `/api/routes/test` | `{ labels }` → Route, Group key, tiêu đề |
| GET | `/api/snapshots`, `/api/snapshots/{id}` | body webhook nguyên văn |
| POST | `/api/snapshots/{id}/replay` | Admin, xử lý lại |
| GET / POST | `/api/destinations` | GET khi đăng nhập; POST (Admin) `{ name, chatId, messageThreadId?, enabled?, stormThreshold?, stormWindowMinutes? }`; trả thêm `activeStorm` |
| PATCH / DELETE | `/api/destinations/{id}` | Admin; DELETE trả 409 khi Route còn dùng |
| POST | `/api/destinations/{id}/test` | Admin, gửi tin thử ngay (cần `Telegram__BotToken`), thành công thì mở lại tin bị chặn |

## Telegram (L1 giai đoạn 2 "Shadow", giai đoạn 3 "Act")

| Biến | Mặc định | Ghi chú |
|---|---|---|
| `Telegram__Enabled` | `false` | Công tắc tắt khẩn cấp: `false` thì không gửi gì, bật lại gửi theo trạng thái hiện tại |
| `Telegram__BotToken` | rỗng | Chỉ đặt qua env / Secret. Bắt buộc khi `Enabled=true` |
| `Telegram__ApiBase` | `https://api.telegram.org` | |
| `Telegram__Actions` | `false` | Nút Ack / Snooze / Resolve dưới tin gốc + nhận thao tác bằng `getUpdates` (một replica poll). `false` thì bỏ nút ở lần sửa tin kế tiếp |

Proxy ra ngoài: đặt `HTTPS_PROXY` / `NO_PROXY`. Tạo bot bằng BotFather, thêm bot vào group, tạo Destination với
`chat_id` của group (dạng `-100…`), bấm **Gửi tin thử**, rồi gán Destination cho Route. Thiết kế: [design/L1.md](../design/L1.md).

Nút thao tác: bật `Telegram__Actions=true`; bot không được đặt webhook (`getUpdates` báo 409 nếu có). Mỗi người dùng vào
menu tài khoản → **Liên kết Telegram**, nhắn riêng `/link <mã>` cho bot; chỉ người đã liên kết mới bấm được nút.

## Cấu hình Alertmanager

```yaml
receivers:
  - name: alert-aggregation
    webhook_configs:
      - url: https://<alert-api>/api/webhook/alertmanager
        send_resolved: true
        http_config:
          authorization:
            credentials: <token của nguồn>
```

## Heartbeat

Gửi alert `Watchdog` (luôn firing) tới cùng receiver, `repeat_interval: 1m`. Không nhận Watchdog trong 5 phút → Integration báo "mất heartbeat". Watchdog không được lưu thành alert.

## Giám sát chính Alert Aggregation

- Trong cluster: Prometheus scrape `/metrics`, rule ở `deploy/k8s/monitoring.yaml` (tồn snapshot > 2 phút, snapshot lỗi, tin
  Telegram bị chặn, vòng worker / dispatch không chạy > 5 phút). Cảnh báo đi đường thường qua Alertmanager → Alert Aggregation.
- Ngoài cluster: dead man's switch `deploy/watchdog/` đọc `/metrics` mỗi phút và báo thẳng Telegram khi API, vòng lặp hoặc
  heartbeat chết.
- Counter (`*_total`) và mốc vòng lặp tính theo từng tiến trình; số đọc từ DB giống nhau ở mọi replica (rule dùng `max`).

Mất heartbeat thì hệ thống tự tạo alert nội bộ `HeartbeatLost` (critical, label `integration=<tên>` + Static labels), đi qua Route → Alert Group → Telegram như alert thường; Watchdog có lại (hoặc Integration bị tắt) thì alert tự resolve. Integration chưa từng gửi Watchdog không bị báo. 5 phút đầu sau khi backend khởi động chỉ resolve, không tạo mới.

## Kiểm thử

`cargo test` chạy unit test (parse payload, matcher, định tuyến). Luồng end-to-end cần Postgres thật.
