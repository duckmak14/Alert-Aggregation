# Plan — Lọc mức độ trên Destination

Nhánh code dự kiến `feat/destination-min-severity` (cắt từ `main` khi duyệt). Mức **Lớn**: có migration và đổi quy tắc gửi tin
Telegram (mục 3 `CLAUDE.md`: phải sửa `design/L1.md` cùng lúc). **Chưa code cho tới khi duyệt.**
Trạng thái: **đã duyệt "dùng mặc định" 23/12/2026**.

## 1. Mục tiêu và phạm vi

Hiện mọi Alert Group đang mở của một Route có Destination đều có tin gốc trên Telegram, kể cả `info` / `warning`. Một chat
dành cho người trực đêm bị lẫn cảnh báo nhẹ, người trực dễ bỏ sót `critical`.

Trong phạm vi:
- Mỗi Destination có **mức độ tối thiểu** (`min_severity`): nhóm có mức thấp hơn **không có tin gốc** trên Destination đó.
- Nhóm sau đó **tăng mức** tới ngưỡng thì có tin gốc từ lúc đó.
- Sửa ngưỡng trên màn Destinations; Audit log ghi thay đổi.
- Nhóm bị lọc vẫn đủ trên web (timeline, Ack / Snooze / Resolve, Escalation, gắn Incident) như thường.

Ngoài phạm vi:
- Lọc theo label khác (namespace, team...): đã làm được bằng Route + matcher.
- Nhiều Destination cho một Route (mục "Để sau" riêng). Khi có, mỗi Destination lọc theo ngưỡng của nó, không cần đổi plan này.
- Lọc tin Incident: Incident có Destination riêng, người khai báo chọn có gửi hay không (Q7).
- Lọc tin riêng (DM) của Escalation (Q5).

## 2. Mức độ và ngưỡng (Q1)

- Mức nhóm hiện có ba giá trị: `critical` > `warning` > `info` (giá trị lạ đã được tính là `warning` từ L1).
- `destinations.min_severity`: `info` (mặc định, = gửi tất cả, **không đổi hành vi** Destination đang có) | `warning` | `critical`.
- Điều kiện có tin gốc: `rank(nhóm.severity) >= rank(destination.min_severity)`.

## 3. Quy tắc gửi tin

Mọi quyết định nằm trong `messenger::mark_dirty` / `attach_open_groups` — **trong groups writer, dưới `groups::lock`**, đúng chỗ
đang kiểm `d.enabled`. Không thêm đường ghi mới, không gọi mạng trong lock.

1. **Tạo tin gốc**: nhánh "nhóm đang mở chưa có tin" của `mark_dirty` thêm điều kiện mức. Nhóm dưới ngưỡng → không tạo dòng
   `group_messages`, không đếm vào bão (bão chỉ đếm tin gốc mới).
2. **Nhóm tăng mức tới ngưỡng** (Q2): `mark_dirty` đã được gọi mỗi khi mức đổi → lúc này tạo tin gốc. Con trỏ reply bắt đầu từ
   sự kiện mới nhất, **không** reply lại lịch sử; sự kiện `severity_raised` ghi cùng lúc cũng không reply (tin gốc đã hiện mức
   mới — cùng quy tắc "sự kiện đã thể hiện trong tin gốc" của L1). Có thể vào bão như nhóm mới.
3. **Nhóm giảm mức xuống dưới ngưỡng sau khi đã có tin** (Q3): giữ tin, tiếp tục sửa / reply tới khi resolve. Tin đã gửi gắn cố
   định như quy tắc 4 của L1.
4. **Reopen**: nhóm đã có tin thì dùng lại tin cũ như hiện nay, kể cả khi mức lúc reopen dưới ngưỡng. Nhóm chưa có tin thì xét
   ngưỡng như tạo mới.
5. **Admin đổi ngưỡng** (Q4):
   - Hạ ngưỡng (vd. `critical` → `warning`): **gửi bù** tin gốc cho các nhóm **đang mở** của các Route trỏ tới Destination, nay
     đủ mức mà chưa có tin — giống khi gán Destination cho Route (`attach_open_groups`): không reply lịch sử, không vào bão.
   - Nâng ngưỡng: tin đã có giữ nguyên, chỉ áp dụng cho nhóm chưa có tin.
6. **Gửi thử** (`POST /api/destinations/{id}/test`) không bị lọc.

## 4. Escalation, Reminder, Incident (Q5, Q6, Q7)

- **Escalation (L2)** chạy theo Route như cũ: nhóm bị lọc vẫn leo thang và vẫn gửi **tin riêng** cho người trực. Chỉ phần mention
  trong group không có (không có tin gốc để reply). Muốn nhóm nhẹ không leo thang → dùng Route riêng không gắn policy.
- **Reminder / ack timeout** vẫn chạy và ghi timeline; không có tin gốc thì không có reply nhắc.
- **Nút "Khai báo Incident" trong Telegram** chỉ có trên tin gốc → nhóm bị lọc khai báo từ web.
- **Tin Incident** không bị lọc theo `min_severity` (Q7).

## 5. Dữ liệu (migration, chỉ thêm)

`migrations/20261229000000_destination_min_severity.sql` (tên chính xác lúc code):
```sql
ALTER TABLE destinations ADD COLUMN min_severity TEXT NOT NULL DEFAULT 'info'
  CHECK (min_severity IN ('info', 'warning', 'critical'));
```
Không xoá / đổi kiểu cột. Destination đang có nhận `info` → hành vi y như trước khi app tự migrate lúc khởi động.

## 6. API

- `GET/POST/PATCH /api/destinations[/{id}]`: thêm `minSeverity` (`info | warning | critical`, mặc định `info`; giá trị khác → 400).
- PATCH đổi `minSeverity` xuống thấp hơn → gửi bù như mục 3.5, trong cùng transaction có `groups::lock`. Trả thêm
  `attachedGroups` (số nhóm được gửi bù) như khi gán Destination cho Route (Q8).
- Audit `destination.update` ghi `minSeverity` `{from, to}` (đã có `audit::diff`).
- Sửa đủ bộ: route → `types/alerting.ts` → `endpoints` → hook → bảng API `design/L1.md` + `backend/README.md`.

## 7. Web

- Form Destination: ô chọn "Mức tối thiểu" — Tất cả (info) / Warning trở lên / Chỉ Critical, kèm dòng giải thích.
- Bảng Destinations: cột / nhãn mức tối thiểu khi khác `info`.
- Sau khi lưu mà có gửi bù: thông báo "Đã gửi bù N nhóm đang mở".
- Chi tiết Alert Group: không thêm gì (Q6) — mục Tin nhắn trống như nhóm của Route không có Destination.

## 8. Tài liệu

- `design/L1.md`: định nghĩa Destination, quy tắc gửi tin (mục tin gốc / gửi bù), bảng lưu trữ `destinations`, bảng API, bỏ
  "lọc mức độ trên Destination" khỏi "Để sau", thêm dòng trạng thái.
- `backend/README.md`: bảng API.

## 9. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (+ test thuần cho so sánh mức nếu tách hàm).
- E2E với Postgres thật + Telegram giả:
  - Destination `warning`: nhóm `info` không có tin; nhóm `warning` / `critical` có tin.
  - Nhóm `info` tăng lên `critical`: có tin gốc đúng một lần, không có reply `severity_raised`, không reply lịch sử.
  - Nhóm có tin giảm về `info`: tin vẫn được sửa, resolve vẫn reply.
  - Hạ ngưỡng → gửi bù đúng các nhóm đang mở đủ mức; nhóm resolved không gửi; nâng ngưỡng không xoá tin.
  - Bão: nhóm bị lọc không được đếm.
  - Escalation trên nhóm bị lọc vẫn gửi tin riêng.
  - Migration trên DB trống và DB có dữ liệu (Destination cũ = `info`, hành vi không đổi).
  - Hồi quy: các script e2e L1 Shadow / Storm / L3.
- Frontend: `tsc`, `eslint`, `vitest`, `next build`; màn Destinations ở 1280 / 390 px, không lỗi console.

## 10. Câu hỏi (mặc định in đậm — "Duyệt, dùng mặc định" = lấy hết)

1. Kiểu lọc: **một ngưỡng tối thiểu** (`info` / `warning` / `critical`) — hay chọn tập mức tuỳ ý (vd. chỉ `warning`, bỏ `critical`)?
2. Nhóm dưới ngưỡng sau tăng tới ngưỡng: **tạo tin gốc lúc đó, không reply lịch sử** — hay không bao giờ gửi?
3. Nhóm đã có tin rồi giảm dưới ngưỡng: **giữ tin, cập nhật tới khi resolve** — hay ngừng cập nhật?
4. Hạ ngưỡng: **gửi bù cho nhóm đang mở đủ mức** — hay chỉ áp dụng cho nhóm có thay đổi sau đó?
5. Escalation cho nhóm bị lọc: **vẫn chạy, vẫn gửi tin riêng** — hay bỏ qua Escalation khi Destination lọc nhóm?
6. Chi tiết Alert Group: **không thêm lý do "bị lọc"** — hay hiện dòng "Không gửi Telegram: dưới mức tối thiểu của Destination"?
7. Tin Incident: **không lọc** — hay lọc theo SEV tương ứng?
8. PATCH trả `attachedGroups` và web báo số nhóm gửi bù: **có**.
9. Mặc định cho Destination mới tạo: **`info`** (như cũ) — hay `warning`?

## Ghi chú khi code (23/12/2026)

- Nhóm mới trước đây luôn được tạo với mức `warning` rồi mới tính lại theo alert, nên sự kiện `created` tạo tin gốc trước khi
  biết mức thật. Nay nhóm tạo từ alert `info` mang mức `info` ngay (reopen bởi alert `info` cũng vậy). Alert mức khác giữ cách
  cũ (`warning` → `severity_raised` khi là `critical`) nên timeline không đổi.
- Web: mức gửi hiện thành nhãn cạnh tên Destination (chỉ khi khác "Tất cả") thay cho cột riêng, để bảng vừa khổ 1280 px.
- Không cần sửa dispatcher: tin gốc gửi lần đầu đã bỏ qua các sự kiện có trước nó, nên nhóm tăng mức không bị reply
  `severity_raised` hay Escalation cũ.
