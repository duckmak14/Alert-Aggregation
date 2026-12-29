# Plan — Tuỳ chọn "Theo dõi heartbeat" cho từng Integration

Nhánh code: `feat/heartbeat-option`. Mức **Lớn**: có migration và chạm vòng đời alert nội bộ `HeartbeatLost`.
Đã duyệt 29/12/2026, dùng mặc định cho mọi câu hỏi ở mục 7.

## 1. Mục tiêu và phạm vi

Có nguồn không muốn cấu hình `Watchdog` vì họ đã tự giám sát theo cách khác. Admin cần tắt được việc theo dõi heartbeat của riêng
Integration đó. Integration vẫn bật, vẫn nhận và xử lý alert như thường.

Hiện trạng:
- Integration **chưa từng** gửi `Watchdog` vốn đã không bị báo, nhưng web hiện "Chưa có heartbeat": không phân biệt được "cố ý không
  theo dõi" với "quên cấu hình".
- Integration **đã từng** gửi `Watchdog` rồi ngừng thì bị báo `HeartbeatLost`. Cách duy nhất để hết báo là tắt hẳn Integration.

Ngoài phạm vi: ngưỡng riêng cho từng Integration (vẫn 5 phút), heartbeat bằng loại tin khác `Watchdog`.

## 2. Hành vi

| | Theo dõi **bật** (mặc định, như hiện nay) | Theo dõi **tắt** |
|---|---|---|
| Nhận webhook, tạo alert, gửi tin | có | **có, không đổi** |
| Nhận `Watchdog` | cập nhật `last_heartbeat_at` | vẫn cập nhật `last_heartbeat_at` |
| Mất heartbeat quá 5 phút | tạo `HeartbeatLost` | không tạo |
| `HeartbeatLost` đang firing lúc tắt | | tự resolve ở lượt `sweep` kế tiếp (≤ 30 s), lý do `heartbeat` |
| `alert_api_integration_heartbeat_age_seconds` | có dòng (khi đã từng có heartbeat) | không có dòng |
| Checkmk, dead man's switch | theo dõi | không theo dõi |
| Nhãn trên web | Heartbeat OK / Mất heartbeat / Chưa có heartbeat | **Không theo dõi** |

Bật lại khi nguồn đã ngừng gửi quá 5 phút: có `HeartbeatLost` ở lượt `sweep` kế tiếp (Q3).

## 3. Dữ liệu — một migration, chỉ thêm cột

`20270102000000_integration_heartbeat_monitored.sql`:

```sql
ALTER TABLE integrations ADD COLUMN heartbeat_monitored BOOLEAN NOT NULL DEFAULT TRUE;
```

Mọi Integration đang có nhận giá trị `TRUE`, nên hành vi sau khi deploy không đổi. Bản backend cũ không đọc cột này nên vẫn chạy được
trong lúc rolling update.

## 4. Các bước

1. Migration ở mục 3.
2. `groups.rs`, hàm `heartbeats` (trong `sweep`, đã giữ `groups::lock`): truy vấn resolve thêm `NOT i.heartbeat_monitored`, truy vấn
   tìm Integration mất heartbeat thêm `i.heartbeat_monitored`.
3. `metrics.rs`: truy vấn heartbeat thêm `AND heartbeat_monitored`.
4. `routes/integrations.rs`: `heartbeatMonitored` trong DTO, POST (không gửi = `true`) và PATCH; trạng thái `heartbeat` có thêm
   `off`. Audit log tự ghi thay đổi vì trường không nằm trong `AUDIT_IGNORED`.
5. `routes/alert_groups.rs` (Tổng quan): cùng trạng thái `off`.
6. Frontend: `types/alerting.ts`, nhãn "Không theo dõi" ở `sections/alert/labels.tsx`, công tắc "Theo dõi heartbeat" trong form Thêm /
   Sửa Integration.
7. Tài liệu: `design/L1.md` (đoạn Mất Heartbeat, bảng API), `backend/README.md`, `deploy/checkmk/README.md`,
   `deploy/watchdog/README.md`.

## 5. Ảnh hưởng tới giám sát ngoài

- **Checkmk:** dòng của Integration biến mất như khi xoá: service UNKNOWN tới lần discovery kế tiếp rồi tự gỡ (nếu bật xoá service đã
  biến mất).
- **Dead man's switch:** nếu `INTEGRATIONS` chỉ khớp đúng Integration vừa tắt, script báo "Không thấy heartbeat của Integration khớp
  ...". Phải sửa `/etc/aa-watchdog.env` trước khi tắt.

## 6. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`; frontend `npm run lint`, `tsc`, `next build`.
- E2E với Postgres thật:
  - Nguồn ngừng gửi `Watchdog` khi theo dõi tắt: không có `HeartbeatLost`, không có dòng trong `/metrics`.
  - Tắt khi `HeartbeatLost` đang firing: alert và nhóm tự resolve.
  - Integration đang tắt theo dõi vẫn nhận alert thường và tạo nhóm.
  - Bật lại khi heartbeat đã cũ: có `HeartbeatLost`.
  - PATCH không gửi `heartbeatMonitored`: giữ nguyên giá trị.
- Migration chạy trên DB trống và DB đã có dữ liệu.

## 7. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Q1 — Integration mới:** theo dõi **bật** sẵn, ai không cần thì tắt (mặc định), hay tắt sẵn?
2. **Q2 — `/metrics`:** bỏ hẳn dòng của Integration không theo dõi, để Checkmk và dead man's switch tự bỏ theo (mặc định), hay vẫn giữ
   dòng để công cụ ngoài tự quyết?
3. **Q3 — Bật lại khi nguồn đã ngừng gửi:** báo `HeartbeatLost` ngay (mặc định), hay chờ `Watchdog` đầu tiên rồi mới bắt đầu theo dõi?
4. **Q4 — Bật theo dõi nhưng chưa từng có heartbeat:** không báo, chỉ hiện "Chưa có heartbeat" như hiện nay (mặc định), hay báo sau
   N giờ để bắt trường hợp quên cấu hình?
