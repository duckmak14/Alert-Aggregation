# Plan — Nhiều Destination cho một Route

Nhánh code dự kiến `feat/route-multi-destination` (cắt từ `main` khi duyệt). Mức **Lớn**: migration **có xoá cột**
(`routes.destination_id`), đổi quy tắc gửi tin Telegram và đổi API Route (mục 3 `CLAUDE.md`: sửa `design/L1.md` cùng lúc).
**Chưa code cho tới khi duyệt.**
Trạng thái: **đã duyệt "dùng mặc định" 23/12/2026**. Các quyết định dưới đây đã chốt qua hỏi đáp ngày 23/12/2026 (Q1–Q13).

## 1. Mục tiêu và phạm vi

Hiện mỗi Route gửi tới tối đa một Destination. Đội muốn cùng một cảnh báo vào nhiều chat (vd. chat trực đêm + chat của đội
sở hữu dịch vụ), mỗi chat có ngưỡng bão / mức gửi tối thiểu riêng.

Trong phạm vi:
- Route có **danh sách Destination ngang hàng, có thứ tự, tối đa 5** (Q1, Q2).
- Mỗi Destination đang bật có tin gốc riêng cho nhóm; nút, reply, bão, mức gửi tối thiểu tính riêng từng tin (Q3, Q4, Q11).
- Form Route chọn nhiều Destination; API, Audit log, tin riêng Escalation, khai báo Incident theo mô hình mới.

Ngoài phạm vi:
- Incident có nhiều Destination (Q5: Incident giữ một Destination).
- Nhiều bot / bảng Connection, messenger khác Telegram (mục "Để sau" của L1).
- Kéo thả đổi thứ tự Destination trên web (Q10).

## 2. Dữ liệu (migration `20261230000000_route_destinations.sql`, Q7)

```sql
CREATE TABLE route_destinations (
    route_id       UUID NOT NULL REFERENCES routes (id) ON DELETE CASCADE,
    destination_id UUID NOT NULL REFERENCES destinations (id) ON DELETE RESTRICT,
    position       INT  NOT NULL,
    PRIMARY KEY (route_id, destination_id),
    UNIQUE (route_id, position)
);
CREATE INDEX route_destinations_destination ON route_destinations (destination_id);
INSERT INTO route_destinations (route_id, destination_id, position)
    SELECT id, destination_id, 0 FROM routes WHERE destination_id IS NOT NULL;
ALTER TABLE routes DROP COLUMN destination_id;
```

- **Có xoá cột** `routes.destination_id` sau khi chép dữ liệu, trong cùng migration (một transaction). Giữ cột không giúp quay
  lại image cũ được (sqlx của image cũ báo lỗi với migration lạ), chỉ thêm một nguồn dữ liệu dễ lệch.
- Quay lại bản cũ = khôi phục bản sao lưu DB trước deploy (đã làm như mọi lần deploy có migration).
- `ON DELETE RESTRICT` giữ quy tắc hiện tại: không xoá được Destination khi Route còn dùng.
- `group_messages` giữ nguyên: khoá duy nhất `(alert_group_id, destination_id)` đã cho phép nhiều tin gốc cho một nhóm.

## 3. Quy tắc gửi tin (trong groups writer, dưới `groups::lock`)

1. `messenger::mark_dirty`: đánh dấu mọi tin đang có của nhóm như hiện nay; **thêm** tin gốc cho từng Destination của Route
   đang bật, đạt `min_severity`, mà nhóm chưa có tin ở đó (thay cho điều kiện "nhóm chưa có tin nào"). Mỗi tin mới đi qua
   `storm::place` của Destination đó (Q11: bão tính riêng từng chat).
2. **Thêm Destination vào Route** (Q6): gửi bù tin gốc cho nhóm đang mở chưa có tin ở Destination đó, không reply lịch sử,
   không vào bão — như `attach_open_groups` hiện tại, nay theo từng Destination mới thêm.
3. **Bỏ Destination khỏi Route** (Q6): tin đã gửi ở đó vẫn được sửa / reply tới khi nhóm resolve (tin gắn cố định với nơi gửi
   lúc tạo); nhóm mới không có tin ở đó.
4. Nút Ack / Snooze / Resolve có trên mọi tin gốc; bấm ở chat nào thì mọi tin gốc được sửa theo trạng thái nhóm (Q3) — đã
   đúng sẵn vì `callback_data` trỏ `group_messages.id` và mọi tin cùng dirty.
5. Sự kiện loud và mention Escalation reply vào **mọi** chat có tin gốc (Q4) — cơ chế reply theo từng tin đã có sẵn.
6. Destination tắt (`enabled = false`) bị bỏ qua khi tạo tin mới, như hiện nay.

Ghi chú: nhóm cũ được thêm tin ở Destination mới qua bước 1 (vd. lần sửa kế tiếp sau khi Route đổi) cũng đi qua
`storm::place`; khi Destination đó không có bão đang mở thì không ảnh hưởng (bão chỉ đếm nhóm **mới tạo** trong cửa sổ).

## 4. Incident và Escalation

- Incident giữ một Destination (Q5).
  - Khai báo từ web / API, không gửi `destinationId`: mặc định là Destination **đầu tiên** (theo `position`) của Route của
    nhóm đầu tiên; form vẫn đổi được.
  - Khai báo bằng nút trong tin Telegram của nhóm: Destination **của tin vừa bấm** (`group_messages.destination_id`).
- Tin riêng Escalation: dòng "Destination: …" liệt kê mọi Destination đang bật của Route theo thứ tự, cách nhau dấu phẩy;
  Route không có Destination đang bật thì bỏ dòng (Q12).

## 5. API (Q8, Q9, Q13)

- `/api/routes` GET / POST / PATCH: **thay** `destinationId` bằng `destinationIds: string[]` (thứ tự = thứ tự gửi / mặc định
  Incident). Không giữ trường cũ: client gửi `destinationId` sẽ bị bỏ qua — PATCH chỉ có `destinationId` → 400
  "Dùng destinationIds" để người dùng Token API thấy ngay thay vì lặng lẽ không đổi.
- Kiểm tra: tối đa 5; không trùng id; mọi id tồn tại; hai Destination **trùng chat + topic** → 400 (Q9).
- PATCH đổi danh sách → gửi bù cho Destination mới thêm (mục 3.2), trả thêm `attachedGroups` như PATCH Destination.
- `/api/destinations`: `routes` giữ nguyên (tên các Route dùng Destination), đọc từ bảng mới.
- Audit `route.update` / `route.create`: `destinations` `{ from: [tên…], to: [tên…] }` (Q13), bỏ `destinationId` khỏi diff.
- Sửa đủ bộ: route → `types/alerting.ts` → `endpoints` → hook → bảng API `design/L1.md` + `backend/README.md`.

## 6. Web (Q10)

- Form Route: ô chọn nhiều dạng chip (Autocomplete multiple), thứ tự = thứ tự chọn, tối đa 5, báo lỗi khi trùng chat.
- Bảng Routes: cột Destination hiện tên các Destination cách nhau dấu phẩy.
- Chi tiết Alert Group: mục Tin nhắn đã liệt kê theo từng Destination — không đổi.
- Dialog khai báo Incident: mặc định Destination đầu tiên của Route.
- Màn Nhật ký: hiện `destinations` từ / thành bằng tên.

## 7. Tài liệu

- `design/L1.md`: định nghĩa Destination / Route ("tối đa 5 Destination"), quy tắc gửi tin (mục tin gốc, gửi bù, bỏ
  Destination), bảng lưu trữ (`route_destinations`, bỏ `routes.destination_id`), bảng API, bỏ mục khỏi "Để sau", dòng trạng thái.
- `design/L3.md`: mặc định Destination khi khai báo Incident.
- `backend/README.md`: bảng API.

## 8. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (+ test thuần cho kiểm tra danh sách: trần 5, trùng id,
  trùng chat + topic).
- E2E với Postgres thật + Telegram giả (2–3 chat giả):
  - Route 2 Destination: nhóm mới có 2 tin gốc; bấm Ack ở chat A → cả 2 tin được sửa; resolve reply ở cả 2.
  - `min_severity` khác nhau: nhóm `warning` chỉ có tin ở chat ngưỡng `warning`.
  - Bão: chat A ngưỡng thấp vào bão, chat B vẫn có tin gốc riêng.
  - Thêm Destination → gửi bù đúng nhóm đang mở, `attachedGroups` đúng; bỏ Destination → tin cũ vẫn được cập nhật, nhóm mới
    không có tin ở đó.
  - 400: quá 5, trùng id, trùng chat + topic, chỉ gửi `destinationId`.
  - Khai báo Incident: web mặc định Destination đầu; nút Telegram ở chat B → Incident gửi về chat B.
  - Tin riêng Escalation liệt kê đủ Destination.
  - Xoá Destination đang được Route dùng → 409; Audit log `destinations` theo tên.
  - Migration trên DB trống và DB có dữ liệu (bản sao DB cụm cũ): Route cũ giữ đúng Destination, gửi tin như trước.
  - Hồi quy: e2e Shadow / Storm / Escalation / L3 / lọc mức độ.
- Frontend: `tsc`, `eslint`, `vitest`, `next build`; màn Routes, form, Nhật ký ở 1280 / 390 px, không lỗi console.

## 9. Triển khai

- Sao lưu DB trước deploy (migration xoá cột). Sau deploy kiểm `route_destinations` có đúng số Route đang có Destination.
- Người dùng Token API đang PATCH Route bằng `destinationId` phải đổi sang `destinationIds` (ghi trong mô tả PR).

## 10. Câu hỏi đã chốt (23/12/2026, mặc định)

| # | Quyết định |
|---|---|
| Q1 | Danh sách Destination ngang hàng, có thứ tự (thứ tự chỉ dùng cho mặc định Incident) |
| Q2 | Tối đa 5 Destination mỗi Route |
| Q3 | Mọi tin gốc có nút; thao tác ở chat nào cũng sửa mọi tin |
| Q4 | Sự kiện loud và mention Escalation reply vào mọi chat |
| Q5 | Incident một Destination; web mặc định Destination đầu, nút Telegram lấy chat vừa bấm |
| Q6 | Thêm → gửi bù nhóm đang mở; bỏ → tin cũ vẫn cập nhật tới khi resolve |
| Q7 | Chép dữ liệu rồi xoá `routes.destination_id` trong cùng migration |
| Q8 | Thay `destinationId` bằng `destinationIds`, không giữ trường cũ |
| Q9 | Trùng chat + topic trong một Route → 400 |
| Q10 | Ô chọn nhiều dạng chip, thứ tự theo lúc chọn, không kéo thả |
| Q11 | Bão và mức gửi tối thiểu tính riêng từng Destination |
| Q12 | Tin riêng Escalation liệt kê mọi Destination đang bật |
| Q13 | Audit log ghi danh sách Destination trước / sau theo tên |

Câu hỏi còn mở: không. "Duyệt" = bắt đầu code trên nhánh `feat/route-multi-destination`.

## Ghi chú khi code
- `mark_dirty` tạo tin còn thiếu cho mọi Destination hiện tại của Route (lọc `min_severity`, theo `position`), nên thêm
  Destination sau đó thì sự kiện kế tiếp của nhóm cũng tạo tin ở đó; `PATCH` thêm Destination gửi bù ngay qua
  `attach_open_groups` và trả `attachedGroups`.
- Tin riêng Escalation liệt kê Destination đang bật theo thứ tự (`Dest-A, Dest-C`).
- Kiểm: e2e `mdest.mjs` 38/38 (danh sách, 2 tin gốc, nút ở chat A sửa tin chat B, `min_severity` / bão riêng, gửi bù,
  bỏ Destination, Incident, Audit). Hồi quy storm, inc, coord, pm, esc, dms đều đạt. Migration chạy trên DB có dữ liệu:
  Route giữ đúng Destination cũ.
