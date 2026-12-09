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

| Method | Đường dẫn | Ghi chú |
|---|---|---|
| GET | `/healthz` | probe |
| POST | `/api/auth/login` | `{ email, password }` → `{ accessToken, user }` |
| GET | `/api/auth/me` | Bearer JWT |
| POST | `/api/webhook/alertmanager` | Bearer **token của nguồn**, payload webhook chuẩn (v4) |
| GET | `/api/alerts` | lọc `status`, `severity`, `sourceId`, `namespace`, `q`, `page`, `pageSize` |
| GET | `/api/alerts/summary` | tổng firing / critical / warning / resolved 24h, theo nguồn, theo severity, top alert |
| GET | `/api/alerts/{id}` | chi tiết + lịch sử nhận |
| GET / POST | `/api/sources` | POST (Admin) trả `token` một lần duy nhất |
| PATCH / DELETE | `/api/sources/{id}` | Admin |
| POST | `/api/sources/{id}/rotate-token` | Admin, cấp token mới |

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

## Lưu trữ

- `alerts`: một dòng cho mỗi lần firing (`source_id + fingerprint + startsAt`), upsert khi Alertmanager gửi lại.
  `alertname`, `severity`, `namespace`, `instance` tách thành cột; toàn bộ label / annotation giữ trong JSONB.
- `alert_events`: mỗi lần webhook chạm vào alert (dòng thời gian firing → resolved).
