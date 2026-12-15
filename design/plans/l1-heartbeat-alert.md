# Plan — L1 giai đoạn 4: Internal alert khi mất Heartbeat

Nhánh code dự kiến `feat/l1-heartbeat-alert` (cắt từ `main` khi duyệt). Mức **Lớn**: có migration, và chạm vòng đời
Alert Group (alert do hệ thống tự tạo / tự resolve). **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Hiện tại, khi một Alertmanager ngừng gửi `Watchdog`, web hiện "Mất heartbeat" nhưng **không ai được báo**. Alertmanager chết,
mất mạng hay cấu hình sai receiver đều dẫn tới "im lặng mà tưởng là yên".

Mục tiêu: một Integration mất Heartbeat thì Alert Aggregation tự tạo một **alert nội bộ** đi đúng đường của alert thường
(Route → Alert Group → Telegram). Ack, Snooze, Resolve, Reminder và tin Telegram dùng lại nguyên cơ chế sẵn có. Heartbeat
quay lại thì alert nội bộ tự resolve.

Ngoài phạm vi:
- Giám sát chính Alert Aggregation. Nó chạy cùng cụm với Alertmanager `k8s-vicmetrics`: cụm chết thì cả hai cùng chết và
  không ai báo. Việc này cần dead man's switch ở ngoài cụm, xem Q7.
- `/metrics`, Storm summary, các mục khác của giai đoạn 4.

## 2. Cơ chế (Q1)

`sweep` đã chạy 30 giây một lần dưới `groups::lock`. Thêm một bước `heartbeats` vào `sweep`:

| Integration | Điều kiện | Hành động |
|---|---|---|
| Mất Heartbeat | `enabled`, `last_heartbeat_at` không null và cũ hơn **5 phút** (Q2), không còn snapshot `pending` của Integration đó, process đã chạy ≥ 5 phút (mục 4) | Alert nội bộ chưa firing → firing, định tuyến như alert mới |
| Có Heartbeat | `last_heartbeat_at` trong 5 phút | Alert nội bộ đang firing → resolve, lý do `heartbeat` |
| Bị tắt (`enabled = false`) | — | Alert nội bộ đang firing → resolve, lý do `heartbeat` |
| Chưa từng có Heartbeat (`unknown`) | — | Không làm gì (Q4) |

Alert nội bộ là một dòng bình thường trong bảng `alerts` của chính Integration đó:
- `fingerprint = "internal:heartbeat"`. Bảng có `UNIQUE (integration_id, fingerprint)`, nên mỗi Integration có tối đa một dòng.
  Firing lại thì dùng lại dòng đó, giống alert Alertmanager firing lại.
- `am_group_key = NULL`. Logic "vắng mặt / all resolved" theo `groupKey` của snapshot vì vậy không bao giờ chạm vào nó.
- Label (Q3): `alertname=HeartbeatLost`, `severity=critical`, `integration=<tên Integration>`, cộng **Static labels** của
  Integration (vd `cluster=ocp-prod`). Nhờ vậy Route lọc được theo cụm như alert thường.
- Annotation:
  - `summary`: "Không nhận Watchdog từ Integration <tên> trong 5 phút".
  - `description`: "Lần cuối nhận Heartbeat: <giờ VN>. Kiểm Alertmanager, mạng tới Alert Aggregation và route Watchdog."
- `starts_at`: thời điểm phát hiện, tức `now()`, không phải `last_heartbeat_at`. Như vậy mỗi lần mất là một lần firing mới.

Firing dùng lại `insert_alert` / `refresh_alert` + `route_alert` + `refresh_group`. Resolve dùng lại `note_resolved` +
`refresh_group`. Kết quả:
- Nhóm mới được tạo với sự kiện loud `created`, dispatcher gửi tin gốc vào Destination của Route.
- Heartbeat về thì alert resolve, nhóm được hệ thống resolve và tin gốc chuyển ✅ RESOLVED.
- Mất rồi có lại liên tục (flapping) trong `reopen_window` (60 phút) thì **mở lại nhóm cũ**, không tạo nhóm mới mỗi lần.

Thời gian báo: mất Watchdog cuối + 5 phút + tối đa 30 giây (chu kỳ `sweep`), cộng thời gian dispatcher gửi.

## 3. Gom nhóm

Route Mặc định có Group key `alertname`, nên mọi Integration mất Heartbeat gom vào **một** nhóm `HeartbeatLost`, mỗi
Integration một alert trong nhóm. Muốn tách theo cụm: Admin thêm Route `alertname="HeartbeatLost"` với Group key
`alertname, integration`. Việc này chỉ cần cấu hình trên web, không cần code.

## 4. Tránh báo nhầm

- **Alert Aggregation vừa khởi động.** Nếu backend đã tắt hơn 5 phút (deploy, node khởi động lại), mọi `last_heartbeat_at`
  đều cũ dù Alertmanager vẫn khoẻ. Vì vậy, khi process mới chạy chưa đủ 5 phút, bước `heartbeats` **chỉ resolve, không tạo
  mới**. Mốc khởi động lưu trong bộ nhớ của từng replica. `sweep` chạy trên replica nào giữ lock thì xét theo replica đó.
- **Worker đang tồn snapshot.** Watchdog đã tới nhưng chưa xử lý thì `last_heartbeat_at` chưa được cập nhật. Integration còn
  snapshot `pending` thì chưa coi là mất.
- **Snapshot chứa Watchdog bị `failed`.** Trường hợp này vẫn báo mất: hệ thống thật sự không đọc được Heartbeat, nên đáng báo.

## 5. Dữ liệu — một migration mới, chỉ nới ràng buộc

`YYYYMMDDHHMMSS_l1_heartbeat_alert.sql`: thêm giá trị `heartbeat` vào CHECK của `alerts.resolved_reason`. Cách làm là
`DROP CONSTRAINT alerts_resolved_reason_check` rồi `ADD` lại với thêm `'heartbeat'`.

Migration này không thêm hay xoá cột, không đổi dữ liệu. App tự migrate khi khởi động; lệnh chỉ khoá bảng `alerts` trong lúc
kiểm lại ràng buộc, và bảng hiện rất nhỏ.

## 6. Hiển thị

- **Telegram:** không đổi `render.rs`. Tin gốc hiện tiêu đề `#N HeartbeatLost`, mức 🔥 CRITICAL, `summary` và `description`
  như mục 2.
- **Web:** không đổi API hay kiểu TS. Alert nội bộ hiện trong nhóm như alert thường. Trường `generatorURL` trống nên không
  có nút "Mở trong Prometheus". Lý do resolve `heartbeat` hiện trong timeline và chi tiết alert, cần thêm nhãn tiếng Việt
  và giá trị mới cho kiểu `resolvedReason` (vài dòng, mục 7 bước 5).
- **`design/L1.md`:** thêm một dòng vào bảng quy tắc, một đoạn ở mục Vòng đời, và bỏ "Internal alert khi mất Heartbeat" khỏi
  mục "Để sau".

## 7. Các bước

1. Migration nới CHECK `resolved_reason`.
2. Mốc khởi động: `worker.rs` (nơi gọi `sweep`) giữ `Instant` lúc worker khởi động và truyền cho `sweep`.
3. `groups::heartbeats(conn, started)` trong `sweep`: hai truy vấn chọn Integration mất / có lại Heartbeat, rồi firing /
   resolve qua các hàm sẵn có. Hằng `HEARTBEAT_LOST_MINUTES = 5` dùng chung với API (`integrations.rs`, `alert_groups.rs`
   hiện viết cứng 5 phút).
4. Hàm thuần dựng `Incoming` cho alert nội bộ (label, annotation), kèm unit test.
5. Frontend: thêm `heartbeat` vào kiểu `resolvedReason` (`types/alerting.ts`) và vào hai bảng nhãn lý do resolve
   (`sections/alert/labels.tsx`, `alert-details-view.tsx`).
6. Cập nhật `design/L1.md`, `backend/README.md` (mục Heartbeat).

## 8. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (test mới cho hàm dựng alert nội bộ: label, Static labels
  không ghi đè `alertname` / `severity`).
- E2E với Postgres thật và Telegram giả:
  - Gửi Watchdog, rồi ngừng: sau khoảng 5,5 phút có nhóm `HeartbeatLost` firing và tin gốc được gửi.
  - Gửi lại Watchdog: alert resolve, nhóm resolve, tin sửa sang RESOLVED.
  - Mất lại trong 60 phút: nhóm cũ mở lại (`reopened`).
  - Tắt Integration đang mất Heartbeat: alert resolve.
  - Khởi động lại backend sau khi tắt hơn 5 phút: không tạo nhóm nhầm trong 5 phút đầu.
  - Có snapshot `pending` tồn: không báo.
  - `frontend`: `npm run lint`, `tsc`.
- Migration chạy trên DB trống và DB đã có dữ liệu (DB thử 5433).
- Trên cụm, sau khi deploy: tạm tắt route Watchdog trong Alertmanager, xem group Telegram nhận tin, rồi bật lại. Bước này
  làm sau khi anh đồng ý, vì nó gửi tin thật vào group.

## 9. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Q1 — Cơ chế:** alert nội bộ đi qua Route như alert thường (mặc định), hay gửi thẳng tới một Destination cố định, bỏ qua
   Route?
2. **Q2 — Ngưỡng:** cố định 5 phút cho mọi Integration, khớp nhãn "Mất heartbeat" trên web (mặc định), hay cấu hình riêng từng
   Integration (thêm cột và ô trên web)?
3. **Q3 — Tên và mức độ:** `alertname=HeartbeatLost`, `severity=critical`, label `integration=<tên>` + Static labels
   (mặc định)?
4. **Q4 — Integration chưa từng có Heartbeat:** không báo (mặc định), hay báo nếu Integration đã tạo quá N giờ mà chưa có
   Watchdog?
5. **Q5 — Khi Heartbeat về:** hệ thống tự resolve alert nội bộ, và flapping trong `reopen_window` mở lại nhóm cũ (mặc định)?
6. **Q6 — Khởi động:** 5 phút đầu sau khi backend khởi động chỉ resolve, không tạo mới (mặc định)?
7. **Q7 — Giám sát chính Alert Aggregation:** để plan riêng cùng `/metrics` (mặc định). Cách khả dĩ là một dead man's switch
   ngoài cụm, ví dụ máy khác gọi `/healthz` và báo thẳng Telegram khi lỗi.
