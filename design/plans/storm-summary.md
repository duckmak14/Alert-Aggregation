# Plan — Storm summary (tin tóm tắt khi bão cảnh báo)

Nhánh code dự kiến `feat/storm-summary` (cắt từ `main` khi duyệt). Mức **Lớn**: có migration, đổi cách gửi tin Telegram
(mục 3 `CLAUDE.md`: quy tắc gửi / gom nhóm phải sửa `design/L1.md` cùng lúc). **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Một sự cố lớn (node chết, mất mạng một zone, Alertmanager nạp lại) có thể mở **hàng chục Alert Group trong vài phút**. Hiện
mỗi nhóm có một tin gốc riêng:
- Chat bị ngập: người trực không thấy tin nào quan trọng, không biết bắt đầu từ đâu.
- Telegram giới hạn khoảng 20 tin / phút cho mỗi group chat. Dispatcher đã giãn 1,1 s / lần gọi và chờ `retry_after` khi bị
  429, nên tin của nhóm thứ 40 có thể tới chậm vài phút. Trong lúc đó tin sửa / reply của các nhóm đã có cũng bị xếp hàng.

Trong phạm vi:
- Khi một Destination nhận quá nhiều **nhóm mới** trong một khoảng ngắn, các nhóm mới tiếp theo **không** có tin gốc riêng.
  Thay vào đó, Destination có **một tin tóm tắt bão**, được sửa theo trạng thái các nhóm trong bão.
- Cấu hình ngưỡng theo Destination trên web.
- Nhóm nằm trong bão vẫn có đủ trên web (timeline, Ack / Snooze / Resolve như thường).

Ngoài phạm vi:
- Gộp alert thành ít nhóm hơn (đổi quy tắc gom nhóm). Bão chỉ đổi cách **gửi tin**, không đổi Alert Group.
- Nút thao tác trên tin tóm tắt (Q7).
- Màn lịch sử các cơn bão (để sau, xem được qua bảng `storms`).
- Giới hạn tốc độ chung cho mọi chat của một bot (khi nhiều Destination cùng bão). Dispatcher hiện đã giãn nhịp chung.

## 2. Khi nào là bão (Q1, Q2, Q3, Q5)

- Tính **theo Destination** (một chat + topic), vì ngập là ngập trong một chat.
- Đếm **tin gốc mới** được tạo cho Destination (dòng `group_messages` mới). Reopen dùng lại tin cũ nên không tính. Gửi bù tin
  gốc khi gán Destination cho Route (`attach_open_groups`) cũng không tính, và không bao giờ đưa vào bão.
- Bắt đầu bão: lúc tạo tin gốc mới, nếu Destination **đã có ≥ `storm_threshold` tin gốc mới trong `storm_window_minutes` phút
  vừa qua** → nhóm này vào bão. Mặc định **10 nhóm / 5 phút**. `storm_threshold = 0` là tắt.
  - 10 nhóm đầu vẫn có tin gốc riêng như hiện nay. Từ nhóm thứ 11 trở đi vào tin tóm tắt.
- Đang có bão: mọi nhóm mới của Destination đều vào bão đó, không xét lại ngưỡng.
- `critical` **không** được đi riêng (Q5): bão thường chính là nhiều `critical` cùng lúc.
- Hết bão: **10 phút** không có nhóm mới nào vào bão (Q8). Bão sau tạo tin tóm tắt mới.

Quyết định "vào bão hay không" nằm trong `messenger::mark_dirty` (nhánh tạo tin gốc mới), tức là **trong groups writer, dưới
`groups::lock`**. Mọi lần tạo tin gốc đều đi tuần tự qua đây, nên nhiều replica không thể cùng mở hai cơn bão cho một
Destination, và không cần khoá thêm. Hết bão do `sweep` (30 s / lần, cũng dưới `groups::lock`) đánh dấu.

## 3. Nhóm trong bão được gửi thế nào (Q4, Q6, Q7)

- Dòng `group_messages` của nhóm vẫn được tạo (giữ ràng buộc một tin / nhóm / Destination), nhưng có `storm_id`. Dispatcher
  **không** gửi tin gốc, không reply cho dòng có `storm_id`.
- Mọi thay đổi của nhóm trong bão (`mark_dirty`) đánh dấu **tin tóm tắt** của bão đó cần sửa.
- Sau khi hết bão, nhóm trong bão **vẫn không** có tin gốc riêng (Q4). Tin tóm tắt tiếp tục được sửa tới khi mọi nhóm trong
  bão đã resolve, rồi sửa lần cuối và thôi. Lý do: gửi bù hàng chục tin gốc lúc hết bão là tạo lại đúng cơn ngập vừa tránh.
- Sự kiện loud của nhóm trong bão (severity lên `critical`, Reminder, ack timeout, firing lại sau snooze) **không** có reply
  riêng. Chúng thể hiện qua dòng của nhóm trong tin tóm tắt (đổi trạng thái / mức độ).
- Nhóm trong bão bị resolve rồi **reopen**:
  - Tin tóm tắt chưa "xử lý xong" (còn nhóm mở, hoặc đang bão): nhóm vẫn nằm trong tin tóm tắt.
  - Tin tóm tắt đã "xử lý xong" (`finished`): bỏ `storm_id` của nhóm, nhóm được gửi **tin gốc riêng** như bình thường.
    Không ai được bỏ lỡ một nhóm đang firing chỉ vì nó từng nằm trong một cơn bão đã khép.
- Nhóm đã có tin gốc trước bão: không đổi gì, vẫn sửa và reply như hiện nay (Q6).
- Tin tóm tắt **không có nút** (Q7). Muốn Ack / Snooze / Resolve nhóm trong bão: dùng web.

## 4. Nội dung tin tóm tắt (Q9, Q10)

```
🌪 BÃO CẢNH BÁO · <tên Destination>
Từ 14:02 · 23 nhóm · đang mở 19 (🔥 12 · ⚠️ 7) · đã resolve 4
━━━━━━━━━━━━━━━━━━━━
🔥 #812 NodeNotReady · firing 3
🔥 #815 KubePodCrashLooping · ack bởi An
⚠️ #820 HighLatency · snooze đến 15:00
… (tối đa 20 dòng, nhóm đang mở trước: critical → warning → info, mới trước; sau đó nhóm đã resolve)
… và 3 nhóm khác (xem trên web, màn Alert Group)
```

- Hết bão: dòng đầu đổi thành `🌪 BÃO ĐÃ QUA · 14:02–14:31`. Mọi nhóm đã resolve: `✅ BÃO ĐÃ XỬ LÝ XONG`.
- Không có link (mạng nội bộ, như tin gốc). Giờ theo giờ Việt Nam. Cắt cho vừa 4096 ký tự như `render_root`.
- Sửa tin tóm tắt **tối đa 1 lần / 30 s** (Q9), để tin tóm tắt không tự gây 429 khi nhóm đổi liên tục. Lần sửa cuối (hết bão /
  xử lý xong) không bị giãn.
- Dựng bằng hàm thuần `render::render_storm(...)`, giống `render_root`.

## 5. Gửi tin tóm tắt

Dùng lại đúng cơ chế đang có của `group_messages`, cho bảng `storms`:
- `dirty` / `version`, lease `claimed_until`, `next_attempt_at`, `attempts`, `last_error`, `blocked`, hash nội dung.
- Lỗi: 429 chờ `retry_after`; `not modified` coi như xong; tin bị xoá → gửi tin tóm tắt mới; 400 / 403 → `blocked` như
  Destination.
- Dispatcher lấy việc từ cả hai bảng theo `next_attempt_at`. Tin tóm tắt đầu tiên của bão được gửi **ưu tiên** trước các tin
  gốc đang chờ, để người trực biết ngay là đang có bão.
- `Telegram__Enabled=false`: vẫn đánh dấu, không gửi (như hiện nay).

## 6. Dữ liệu — một migration mới, chỉ thêm

```sql
ALTER TABLE destinations
    ADD COLUMN storm_threshold      INT NOT NULL DEFAULT 10 CHECK (storm_threshold >= 0),
    ADD COLUMN storm_window_minutes INT NOT NULL DEFAULT 5  CHECK (storm_window_minutes BETWEEN 1 AND 60);

CREATE TABLE storms (
    id              BIGSERIAL PRIMARY KEY,
    destination_id  UUID NOT NULL REFERENCES destinations (id) ON DELETE CASCADE,
    chat_id         BIGINT NOT NULL,
    message_thread_id BIGINT,
    started_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_joined_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at        TIMESTAMPTZ,
    finished        BOOLEAN NOT NULL DEFAULT FALSE,   -- mọi nhóm đã resolve và đã sửa lần cuối
    message_id      BIGINT,
    rendered_hash   TEXT,
    dirty           BOOLEAN NOT NULL DEFAULT TRUE,
    version         BIGINT NOT NULL DEFAULT 1,
    claimed_until   TIMESTAMPTZ,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_edit_at    TIMESTAMPTZ,
    attempts        INT NOT NULL DEFAULT 0,
    last_error      TEXT,
    blocked         BOOLEAN NOT NULL DEFAULT FALSE
);
-- Mỗi Destination có tối đa một cơn bão đang diễn ra.
CREATE UNIQUE INDEX ux_storms_active ON storms (destination_id) WHERE ended_at IS NULL;
CREATE INDEX ix_storms_due ON storms (next_attempt_at) WHERE dirty AND NOT blocked;

ALTER TABLE group_messages
    ADD COLUMN storm_id   BIGINT REFERENCES storms (id) ON DELETE SET NULL,
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();
CREATE INDEX ix_group_messages_dest_created ON group_messages (destination_id, created_at);
```

- Destination đang có nhận ngưỡng mặc định 10 / 5 ngay khi migrate (Q2). Dòng `group_messages` cũ có `created_at = lúc
  migrate`, nhưng câu đếm còn đòi `alert_groups.created_at` nằm trong cửa sổ, nên dòng cũ và tin gửi bù cho nhóm cũ
  (`attach_open_groups`) không bị tính.
- Khi code: bảng `storms` có thêm `sent_at`; đổi chat / topic của Destination cũng kết thúc bão đang mở.
- Xoá Destination: hiện đã bị chặn khi còn Route dùng; `storms` xoá theo (`CASCADE`).
- Đổi / gỡ Destination của Route (`release_destination`): bão đang mở của Destination đó kết thúc luôn.

## 7. API và giao diện (Q11)

- `DestinationDto` thêm `stormThreshold`, `stormWindowMinutes`, `activeStorm` (`{ id, startedAt, groupCount } | null`).
  `POST` / `PATCH /api/destinations` nhận hai trường cấu hình. Ghi Audit log như các trường khác (`destination.update`).
- `AlertGroupDto` (chi tiết) thêm `stormId` để màn chi tiết ghi "Gửi trong tin tóm tắt bão, không có tin gốc riêng".
- Web: hộp sửa Destination thêm "Ngưỡng bão: N nhóm / M phút (0 = tắt)". Bảng Destinations hiện nhãn **Đang bão** khi có
  `activeStorm`.
- Không có API mới. Sửa đủ bộ theo mục 4 `CLAUDE.md`: route → `types/alerting.ts` → `endpoints` → hook → bảng API trong
  `design/L1.md` và `backend/README.md`.
- `/metrics`: thêm `alert_api_storms_active` (số bão đang diễn ra). Rule Prometheus `AlertAggregationStorm` (warning) để
  biết khi nào có bão, vì trong bão người trực có thể chỉ nhìn web.

## 8. Tài liệu phải sửa cùng lúc

`design/L1.md`: mục "Gửi tin Telegram" (thêm quy tắc bão), "Thuật ngữ" (Storm), bảng lưu trữ (`storms`), bảng giai đoạn 4.

## 9. Kiểm

| Phần | Cách kiểm |
|---|---|
| Hàm thuần | `cargo test`: quyết định vào bão (dưới / đúng / trên ngưỡng, ngưỡng 0), `render_storm` (thứ tự, cắt 20 dòng, "… và N", tiêu đề hết bão / xử lý xong, ≤ 4096 ký tự), giãn sửa 30 s |
| E2E với Telegram giả, DB tạm trống | Route có Destination ngưỡng 3 / 5 phút; gửi webhook mở 8 nhóm khác khoá → đúng 3 `sendMessage` tin gốc + 1 tin tóm tắt, các lần sau chỉ `editMessageText` tin tóm tắt |
| | Ack / resolve nhóm trong bão trên web → tin tóm tắt đổi dòng, không có reply; nhóm có tin gốc trước bão vẫn được reply |
| | Đổi nhóm liên tục → tin tóm tắt sửa ≤ 1 lần / 30 s |
| | Chờ hết cửa sổ yên (đặt ngắn trong test) → bão kết thúc; nhóm mới sau đó có tin gốc riêng; bão mới tạo tin tóm tắt mới |
| | Resolve hết nhóm trong bão → sửa lần cuối "đã xử lý xong", sau đó không gọi Telegram nữa |
| | Ngưỡng 0 → không bao giờ vào bão; `Telegram__Enabled=false` → không gửi gì |
| | Tin tóm tắt bị xoá (giả lập lỗi "message to edit not found") → gửi tin tóm tắt mới; 403 → `blocked` |
| Migration | DB trống và bản sao DB có dữ liệu (`group_messages` cũ có `created_at`) |
| Giao diện | Hộp sửa Destination, nhãn Đang bão, màn chi tiết nhóm; khổ 1280 và 390 px |
| Mọi thay đổi | `cargo fmt --check`, `clippy -D warnings`, `cargo test`; frontend `tsc`, `eslint`, `vitest` |

Chưa thử được: bão thật trên cụm OpenShift, giới hạn 429 thật của Telegram với lượng lớn.

## 10. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy mọi mặc định)

1. **Phạm vi tính bão?** Mặc định: theo **Destination**. (Khác: theo Route; toàn hệ thống.)
2. **Ngưỡng mặc định và có bật sẵn không?** Mặc định: **10 nhóm mới / 5 phút**, **bật sẵn** cho mọi Destination kể cả
   Destination đang có. Sửa được trên web, `0` = tắt.
3. **Tính gì vào ngưỡng?** Mặc định: chỉ tin gốc mới (nhóm mới). Không tính reopen, không tính gửi bù khi gán Destination.
4. **Hết bão thì nhóm trong bão có được gửi tin gốc riêng không?** Mặc định: **không**; tin tóm tắt được sửa tới khi mọi nhóm
   resolve. (Khác: gửi tin gốc cho nhóm còn mở lúc hết bão, giãn nhịp.)
5. **`critical` có được đi riêng ngoài bão không?** Mặc định: **không**.
6. **Nhóm đã có tin gốc trước bão có bị tắt reply trong bão không?** Mặc định: **không**, giữ như hiện nay.
7. **Tin tóm tắt có nút thao tác không?** Mặc định: **không**, thao tác trên web.
8. **Bao lâu không có nhóm mới thì hết bão?** Mặc định: **10 phút** (cố định, không cấu hình trên web).
9. **Sửa tin tóm tắt tối đa bao lâu một lần?** Mặc định: **30 s**, trừ lần sửa cuối.
10. **Tin tóm tắt liệt kê bao nhiêu nhóm?** Mặc định: **20 dòng**, nhóm đang mở trước (critical → warning → info, mới trước),
    còn lại "… và N nhóm khác".
11. **Giao diện?** Mặc định: cấu hình ngưỡng trong hộp sửa Destination, nhãn **Đang bão** ở bảng Destinations, ghi chú trên
    màn chi tiết nhóm. Không làm màn lịch sử bão.
12. **Rule Prometheus `AlertAggregationStorm`?** Mặc định: **có**, mức `warning`, thêm vào `deploy/k8s/monitoring.yaml`.
