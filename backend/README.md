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
| POST | `/api/auth/login` | `{ email, password }` → `{ accessToken, user }` |
| GET | `/api/auth/me` | Bearer JWT |
| POST | `/api/webhook/alertmanager` | Bearer **token của Integration**, payload webhook chuẩn (v4). Lưu snapshot rồi trả **202**; worker xử lý sau |
| GET | `/api/alert-groups` | lọc `status` (`open` mặc định, `all`, hoặc danh sách), `severity`, `routeId`, `integrationId`, `q`, `page`, `pageSize` |
| GET | `/api/alert-groups/summary` | số nhóm theo trạng thái, heartbeat từng Integration, top alertname |
| GET | `/api/alert-groups/{id}` | nhóm + alert + timeline |
| POST | `/api/alert-groups/{id}/{ack,unack,snooze,unsnooze,resolve,unresolve,notes}` | snooze: `{ minutes }` hoặc `{ until }`; notes: `{ text }` |
| GET / POST | `/api/integrations` | POST (Admin) trả `token` một lần duy nhất |
| PATCH / DELETE | `/api/integrations/{id}` | Admin |
| POST | `/api/integrations/{id}/rotate-token` | Admin, cấp token mới |
| GET / POST | `/api/routes` | Admin để tạo |
| PATCH / DELETE | `/api/routes/{id}` | Admin; Route mặc định không xoá được |
| POST | `/api/routes/test` | `{ labels }` → Route, Group key, tiêu đề |
| GET | `/api/snapshots`, `/api/snapshots/{id}` | body webhook nguyên văn |
| POST | `/api/snapshots/{id}/replay` | Admin, xử lý lại |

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

## Kiểm thử

`cargo test` chạy unit test (parse payload, matcher, định tuyến). Luồng end-to-end cần Postgres thật.
