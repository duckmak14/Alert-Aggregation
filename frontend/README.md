# Alert Aggregation — Frontend

Giao diện tập trung, tổng hợp và quản lý cảnh báo từ các Alertmanager (VM, OpenShift).
Dựng từ khung `core-fe` (Next.js + MUI), đã bỏ toàn bộ nghiệp vụ CiCi.

## Yêu cầu

- Node.js >= 20.9
- pnpm (`npx pnpm@10 ...` nếu chưa cài)

## Chạy dev

```bash
pnpm install
cp .env.example .env.local
pnpm dev            # http://localhost:3000
```

Chưa có backend: đặt `NEXT_PUBLIC_AUTH_SKIP=true` trong `.env.local` để bỏ qua đăng nhập.

## Cấu trúc

| Thư mục | Nội dung |
|---|---|
| `src/app` | Route: `/auth/login`, `/dashboard` (Tổng quan), `/dashboard/alerts`, `/dashboard/sources` |
| `src/sections` | Màn hình theo nghiệp vụ: `overview`, `alert`, `source`, `auth`, `error` |
| `src/layouts` | Layout dashboard (thanh bên / thu gọn / ngang), header, layout đăng nhập |
| `src/components` | Component dùng chung của template (table, chart, label, hook-form, ...) |
| `src/auth` | JWT: `POST /api/auth/login`, `GET /api/auth/me` |
| `src/utils/axios.ts` | Axios + danh sách endpoint |

## API

Trình duyệt gọi `/api/...`; Next rewrites chuyển tiếp sang `BACKEND_URL` (mặc định `http://localhost:5000`).

## Lệnh khác

```bash
pnpm build && pnpm start
pnpm test
pnpm lint
```
