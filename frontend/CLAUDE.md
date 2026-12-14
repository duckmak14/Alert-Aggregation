# CLAUDE.md — frontend (Next.js 16)

Nạp khi Claude làm việc trong `frontend/`. Luật của Next.js do `next dev` tự sinh, nhập từ file dưới đây (không xoá `AGENTS.md`):

@AGENTS.md

## Cấu trúc
| Thư mục | Vai trò |
|---|---|
| `src/app/` | Route: `/auth/login`, `/dashboard`, `/dashboard/alerts[/id]`, `/dashboard/integrations`, `/dashboard/routes`, `/dashboard/snapshots`, `/dashboard/destinations` |
| `src/sections/<màn>/view/` | Màn hình: `overview`, `alert`, `integration`, `route`, `snapshot`, `destination`, `auth`, `error` |
| `src/api/alerting.ts` | Hook SWR gọi API, tự làm mới 15 s (giai đoạn 1 chưa có SSE) |
| `src/types/alerting.ts` | Kiểu DTO, khớp JSON backend (camelCase) |
| `src/utils/axios.ts` | Axios + danh sách `endpoints` |
| `src/routes/paths.ts`, `src/layouts/dashboard/config-navigation.tsx` | Đường dẫn và menu |
| `src/locales/langs/` | Chữ hiển thị: `vi.json`, `en.json` |
| `src/components`, `theme`, `assets`, `layouts/common` | Khung template `core-fe`: dùng lại, chỉ sửa khi thật cần |

## Lệnh
```bash
pnpm install
pnpm dev                    # :3000; NEXT_PUBLIC_AUTH_SKIP=true trong .env.local nếu chưa có backend
pnpm lint
pnpm test                   # vitest
pnpm exec tsc --noEmit
pnpm build
```

## Quy ước
- Next.js 16 khác dữ liệu huấn luyện: trước khi dùng API của Next, đọc tài liệu trong `node_modules/next/dist/docs/`.
- Gọi API qua hook trong `src/api/alerting.ts` và `endpoints`, không gọi `axios` thẳng trong component.
- Màn mới: `app/dashboard/<x>/page.tsx` + `sections/<x>/view/` + `routes/paths.ts` + `config-navigation.tsx`.
- Chữ hiển thị đi qua i18n, thêm khoá vào cả `vi.json` và `en.json`.
- Giữ `trailingSlash: true` trong `next.config.mjs` (backend đã bỏ dấu `/` cuối).
- Trình duyệt chỉ gọi `/api/...` cùng tên miền; Next rewrites chuyển sang `BACKEND_URL`. `BACKEND_URL` được ghi vào bản build
  lúc `pnpm build` — đổi địa chỉ backend phải build lại.
- Dockerfile: giữ chạy bằng user không phải root (OpenShift).

## Kiểm theo loại thay đổi
| Loại | Bằng chứng tối thiểu |
|---|---|
| Mọi thay đổi | `pnpm lint`, `pnpm exec tsc --noEmit`, `pnpm test` |
| Giao diện | Mở trang ở khổ 1280 và 390 px, sáng / tối nếu có; không lỗi console mới |
| Gọi API mới | Chạy với backend thật (`docker compose up -d --build`) hoặc ghi rõ "chưa thử với backend thật" |
