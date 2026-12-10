# Alert Aggregation

Nơi tập trung, tổng hợp và quản lý cảnh báo từ mọi Alertmanager (VM, OpenShift).

```
Alertmanager (OCP, VM, ...) ──webhook + token──► backend (Rust) ──► PostgreSQL
                                                     ▲
                                  frontend (Next.js) ┘  /api/* qua Next rewrites
```

| Thư mục | Nội dung |
|---|---|
| [`frontend/`](frontend/) | Next.js 16 + React 19 + MUI, dựng từ khung core-fe |
| [`backend/`](backend/) | Rust: axum + sqlx + Postgres, cùng nền với logistics-be |
| [`design/`](design/) | Thiết kế theo level (L1: Alert Group, vòng đời, định tuyến) |
| `docker-compose.yml` | Postgres + backend + frontend cho máy dev |

## Chạy nhanh

```bash
docker compose up -d --build
# FE:  http://localhost:3000  (admin@local.dev / admin123)
# API: http://localhost:5000
```

Hoặc chạy riêng từng phần:

```bash
docker compose up -d postgres
cd backend && Jwt__Secret=... Admin__Email=admin@local.dev Admin__Password=admin123 cargo run
cd frontend && pnpm install && pnpm dev
```

## Nhận cảnh báo

1. Đăng nhập, vào **Integrations**, tạo một Integration cho mỗi cụm Alertmanager, lưu lại `token` trả về (chỉ hiện một lần).
2. Thêm receiver vào Alertmanager:

```yaml
receivers:
  - name: alert-aggregation
    webhook_configs:
      - url: https://<alert-api>/api/webhook/alertmanager
        send_resolved: true
        http_config:
          authorization:
            credentials: <token>
```
