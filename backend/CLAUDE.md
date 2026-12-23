# CLAUDE.md — backend (alert-api, Rust)

Nạp khi Claude làm việc trong `backend/`. Bất biến nghiệp vụ ở `../CLAUDE.md` mục 3 vẫn áp dụng đầy đủ.

## Cấu trúc
| File | Vai trò |
|---|---|
| `src/routes/` | HTTP handler: `webhook`, `alert_groups`, `integrations`, `routing`, `snapshots`, `auth`; ghép router ở `mod.rs` |
| `src/groups.rs` | Lõi nghiệp vụ (~600 dòng): xử lý snapshot, định tuyến, gom nhóm, vòng đời, `sweep`, `lock`. Grep tên hàm trước khi đọc |
| `src/worker.rs` | Worker nền: snapshot `pending` qua NOTIFY hoặc 5 s/lần; savepoint cho từng snapshot |
| `src/messenger/` | Gửi Telegram: `mark_dirty` (gọi trong groups writer), `render.rs` (hàm thuần), `telegram.rs` (client), `dispatch.rs` (lease, không giữ lock khi gọi mạng), `actions.rs` (bàn phím, `callback_data`), `poll.rs` (`getUpdates`, một replica) |
| `src/alertmanager.rs`, `src/matchers.rs` | Parse payload webhook v4, cú pháp matcher (`=`, `!=`, `=~`, `!~`) |
| `src/error.rs` | `AppError` → JSON `{ status, message }` |
| `src/config.rs` | `appsettings.json` (+ `appsettings.{APP_ENVIRONMENT}.json`), env ghi đè với `__` thay `:` |
| `migrations/` | Migration sqlx, tự chạy khi khởi động (`Database__RunMigrations=false` để tắt) |

## Lệnh
```bash
docker compose up -d postgres     # ở thư mục gốc repo
cargo run                         # cần Jwt__Secret; Admin__Email / Admin__Password để tạo Admin đầu tiên
cargo test                        # unit test, không cần DB
cargo fmt --check
cargo clippy -- -D warnings
```

## Quy ước
- Comment, log, thông báo lỗi trả cho người dùng: **tiếng Việt**, theo mã hiện có.
- Lỗi API luôn qua `AppError`; frontend đọc trường `message`. Không trả chi tiết lỗi nội bộ ra ngoài (`Internal` → "Lỗi hệ thống.").
- Truy vấn dùng `sqlx::query` / `query_as` dạng chuỗi, không dùng macro kiểm tra lúc compile — build không cần DB.
- Mọi đường ghi vào Alert Group: mở transaction → `groups::lock(&mut tx)` → ghi → commit.
- Migration: **thêm file mới** `YYYYMMDDHHMMSS_<tên>.sql`, không sửa migration đã có. Ghi rõ chỉ thêm hay có xoá / đổi kiểu cột.
- Router đã `trim_trailing_slash` vì frontend bật `trailingSlash` — không gỡ.
- Dockerfile: giữ `chgrp -R 0 /app && chmod -R g=u /app` và `USER 1001` (OpenShift chạy UID ngẫu nhiên).

## Kiểm theo loại thay đổi
| Loại | Bằng chứng tối thiểu |
|---|---|
| Parse payload / matcher / định tuyến | `cargo test` + test mới cho ca vừa sửa (biên + âm) |
| Logic Alert Group / worker | Chạy với Postgres thật, gửi webhook thử, kiểm bảng `alert_groups`, `timeline_entries` |
| Migration | Chạy trên DB dev trống **và** DB đã có dữ liệu; nêu tác động khi app tự migrate |
| API | Kiểm shape JSON khớp `frontend/src/types/alerting.ts` |
| Mọi thay đổi | `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` |
