# Plan — Gửi cảnh báo qua Email và Webhook

> **Đã thay thế (28/12/2026):** "Kênh gửi" riêng được gộp vào Destination nhiều loại — xem
> [`destination-kinds.md`](destination-kinds.md). Hàng đợi, thử lại, chữ ký HMAC và quy tắc sự kiện dưới đây vẫn đúng;
> bảng `notification_channels` / `route_channels` và `/api/channels` không còn dùng.

Nhánh code dự kiến `feat/outgoing-email-webhook` (cắt từ `main` khi duyệt). Mức **Lớn**: thêm kênh gửi mới, bảng mới, quy tắc
gửi mới, cấu hình SMTP mới (mục 3 `CLAUDE.md`: sửa `design/L1.md` cùng lúc). Migration chỉ **thêm** bảng, không xoá / đổi cột.
Trạng thái: **đã duyệt (mặc định Q1–Q12). Đã code trên nhánh `feat/outgoing-email-webhook`, chưa commit / chưa deploy.**

**Thay đổi so với plan khi code:**
- Thêm trạng thái `skipped` cho `channel_deliveries`: kênh đang tắt (`enabled = false`) thì việc chờ được đánh dấu bỏ qua, không gửi.
- Reopen: nhóm mở lại gửi `opened` (đúng Q1 ở mục đầu; mục 4.6 được hiểu cùng nghĩa).
- Gắn kênh vào Route không gửi bù cho nhóm đang mở (khác với Telegram). Lý do: kênh là một chiều, gửi bù sẽ làm thư / webhook cũ đến muộn gây nhiễu. Đây là quyết định có chủ đích.
- Rate limit là bộ đếm trong một tiến trình; nhiều replica thì mỗi replica có hạn mức riêng.
- Việc chưa làm: dọn `channel_deliveries` cũ hơn 14 ngày (Q12), Mailpit trong dev.
- Gom PR: code đang là một thay đổi duy nhất (webhook + email), không tách hai PR như Q10. Cần quyết định trước khi tạo PR.

L1 đã ghi "Outgoing webhook tách plan riêng" (mục "Act" và "Để sau"); plan này là plan đó, mở rộng thêm Email.

## 1. Mục tiêu và phạm vi

Hiện mọi cảnh báo chỉ đi ra Telegram. Đội cần:
- **Email**: gửi tới một hoặc vài địa chỉ khi nhóm cảnh báo mở / tăng mức / resolve.
- **Webhook**: POST JSON tới URL của hệ thống khác (Slack / Teams qua gateway, hệ thống ticket, script nội bộ), có chữ ký HMAC.

Trong phạm vi (v1):
- Kênh gửi kiểu `email` và `webhook`, cấu hình trên màn web, Admin quản lý.
- Mỗi kênh có **mức tối thiểu** (`min_severity`) như Destination — tái dùng cùng quy tắc so sánh mức.
- Route chọn danh sách kênh (tối đa 10), cùng Route đang chọn Destination Telegram.
- Sự kiện gửi: nhóm **mở**, nhóm **tăng mức**, nhóm **resolve** (xem câu hỏi Q1).
- Nút **Gửi thử** cho từng kênh; log gửi (thành công / thất bại, lỗi cuối) xem được trên web.
- Audit log cho thêm / sửa / xoá kênh.

Ngoài phạm vi (v1):
- Ack / Snooze / Resolve qua email hoặc webhook (một chiều: chỉ thông báo).
- Gửi tin **Incident** và **tin riêng Escalation** qua kênh mới (Escalation vẫn qua Telegram).
- Email bằng API nhà cung cấp (SendGrid, SES...). v1 dùng SMTP.
- Tin tóm tắt bão (storm) cho email / webhook — xem Q3.
- Định dạng riêng cho Slack / Teams (block kit, adaptive card) — v1 là JSON chung.

## 2. Kiến trúc: bảng riêng, không nhồi vào `destinations`

`destinations` gắn chặt với Telegram (`chat_id`, `message_id`, reply, nút, bão). Email và webhook là **thông báo một chiều**
(không sửa, không reply), nên không đưa vào `destinations` và `group_messages`. Thay vào đó:

- Bảng `notification_channels` (kênh) và `route_channels` (Route ↔ kênh), tách hẳn khỏi Telegram.
- Bảng `channel_deliveries` là **hàng đợi gửi**: ghi trong cùng transaction với groups writer, như `group_messages`.
- Worker mới `channels::dispatch` nhận việc bằng lease (`claimed_until`), gọi mạng **ngoài** transaction và `groups::lock`.
  Đây là đúng mẫu của `messenger::dispatch`.

Hệ quả: đường ghi groups không đổi về cơ bản, chỉ thêm một bước "xếp hàng gửi" cùng chỗ với `messenger::mark_dirty`.

## 3. Dữ liệu (migration mới, chỉ thêm)

```sql
CREATE TABLE notification_channels (
    id            UUID PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    kind          TEXT NOT NULL CHECK (kind IN ('email', 'webhook')),
    -- email: { "to": ["a@x", "b@x"] } ; webhook: { "url": "https://...", "hasSecret": true }
    config        JSONB NOT NULL,
    -- Bí mật (HMAC của webhook): mã hoá, không bao giờ trả ra API (xem Q4).
    secret_enc    BYTEA,
    min_severity  TEXT NOT NULL DEFAULT 'info' CHECK (min_severity IN ('info', 'warning', 'critical')),
    enabled       BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE route_channels (
    route_id   UUID NOT NULL REFERENCES routes (id) ON DELETE CASCADE,
    channel_id UUID NOT NULL REFERENCES notification_channels (id) ON DELETE RESTRICT,
    PRIMARY KEY (route_id, channel_id)
);
CREATE INDEX route_channels_channel ON route_channels (channel_id);

CREATE TABLE channel_deliveries (
    id               BIGSERIAL PRIMARY KEY,
    alert_group_id   UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    channel_id       UUID NOT NULL REFERENCES notification_channels (id) ON DELETE CASCADE,
    event            TEXT NOT NULL CHECK (event IN ('opened', 'severity_raised', 'resolved')),
    status           TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed')),
    attempts         INT NOT NULL DEFAULT 0,
    last_error       TEXT,
    next_attempt_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    claimed_until    TIMESTAMPTZ,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at          TIMESTAMPTZ
);
CREATE INDEX channel_deliveries_due ON channel_deliveries (next_attempt_at) WHERE status = 'pending';
CREATE INDEX channel_deliveries_group ON channel_deliveries (alert_group_id);
```

- `ON DELETE RESTRICT` ở `route_channels`: không xoá kênh đang được Route dùng (giống Destination).
- `channel_deliveries` giữ theo thời gian: xoá bản ghi `sent` / `failed` cũ hơn 14 ngày (cùng chu kỳ `snapshots`).
- Quay lại bản cũ: bảng mới không ảnh hưởng code cũ, chỉ cần không bật tính năng.

## 4. Sự kiện và quy tắc xếp hàng

Xếp hàng nằm trong groups writer, dưới `groups::lock`, ngay chỗ `messenger::mark_dirty` được gọi:

1. Với mỗi sự kiện `opened` / `severity_raised` / `resolved` của nhóm, lấy các kênh **đang bật** của Route, đạt `min_severity`,
   rồi `INSERT channel_deliveries (..., event)`. Không gọi mạng trong lock.
2. `opened`: tạo khi nhóm mới được tạo (mức đã là mức thật, xem ghi chú "nhóm tạo từ alert info" trong plan destination-min-severity).
3. `severity_raised`: tạo khi nhóm **vượt** ngưỡng kênh lần đầu. Nhóm đã ở trên ngưỡng rồi tăng tiếp thì vẫn tạo (mức mới).
4. `resolved`: tạo khi nhóm chuyển `resolved`, **chỉ** với kênh đã từng nhận `opened` hoặc `severity_raised` của nhóm đó
   (tránh gửi "resolved" cho nhóm mà kênh chưa từng được báo).
5. Kênh bị tắt / xoá sau khi đã xếp hàng: bản ghi `pending` của kênh đó bị bỏ qua (dispatcher kiểm `enabled` trước khi gửi).
6. Nhóm đã resolved mà alert mở lại (reopen): tạo `opened` lại, như Destination hiện tại.
7. Kênh còn một việc `opened` / `severity_raised` **chưa gửi** (chưa bị worker nhận) của nhóm thì không thêm việc mở / tăng
   mức mới: nội dung dựng lúc gửi nên việc đang chờ đã mang mức hiện tại. Tránh hai tin liền nhau khi nhóm vừa tạo ở
   `warning` đã được alert `critical` nâng mức trong cùng snapshot.

Gửi lỗi (`failed`) không chặn các sự kiện sau: mỗi `channel_deliveries` là một việc độc lập.

## 5. Worker gửi (`channels::dispatch`)

- Claim: `UPDATE ... WHERE status='pending' AND next_attempt_at <= now() AND (claimed_until IS NULL OR claimed_until < now())
  ORDER BY next_attempt_at LIMIT 1 FOR UPDATE SKIP LOCKED`, lease 120 s — cùng mẫu với `messenger::dispatch`.
- Nội dung tin được dựng **lúc gửi** từ trạng thái nhóm hiện tại (như Telegram), kèm `event` của bản ghi.
- Phân loại lỗi (theo mẫu `TgError`):
  - `Fatal` (cấu hình sai: SMTP xác thực lỗi, webhook 4xx trừ 408 / 429): `failed` ngay, ghi `last_error`, không thử lại.
    Admin sửa kênh rồi bấm "Gửi lại" (chuyển các `failed` cùng kênh về `pending`).
  - `Transient` (mạng, 5xx, timeout, 429): thử lại với backoff `min(2^attempts s, 300 s)`, tối đa **6 lần**, sau đó `failed`.
- Webhook: `POST`, timeout 10 s, header `X-AA-Timestamp` + `X-AA-Signature: sha256=<HMAC(secret, timestamp + "." + body)>`
  nếu kênh có secret. Không log body đầy đủ, không log secret.
- Email: `lettre` (SMTP, STARTTLS hoặc TLS trực tiếp theo cấu hình), một thư tới mọi địa chỉ của kênh.
- Nhịp gửi: giới hạn số thư / phút / kênh (cấu hình, mặc định 30) để tránh spam hộp thư khi có bão alert (Q3).

### Nội dung

- Email: tiêu đề `[CRITICAL] <tên nhóm> — <mở / tăng mức / đã resolve>`; thân text + HTML tối giản: số nhóm, tên, mức, Route,
  người trực, số alert đang firing, link tới trang Alert Group (cần `PublicUrl`, xem Q9).
- Webhook JSON (phiên bản 1):

```json
{
  "version": 1,
  "event": "opened",
  "occurredAt": "2026-12-26T10:00:00Z",
  "group": {
    "number": 123, "title": "...", "status": "firing", "severity": "critical",
    "route": "...", "owner": null, "firingCount": 3, "url": "https://.../dashboard/alerts/<id>"
  }
}
```

## 6. Cấu hình hệ thống (env)

```
Smtp__Host, Smtp__Port, Smtp__Username, Smtp__Password, Smtp__From, Smtp__Tls (none | starttls | tls)
PublicUrl                      # gốc để dựng link trong thư / webhook
Channels__Secret               # khoá mã hoá secret của kênh (Q4)
Channels__RatePerMinute        # mặc định 30 / kênh
```

Thiếu `Smtp__Host` thì kênh email không gửi được: `test` báo rõ "chưa cấu hình SMTP", kênh vẫn lưu được.

## 7. API

- `GET /api/channels`, `POST /api/channels`, `PATCH /api/channels/{id}`, `DELETE /api/channels/{id}` — Admin.
  - POST / PATCH: `{ name, kind, config, secret?, minSeverity, enabled }`. `secret` chỉ nhận khi ghi, **không bao giờ trả ra**
    (trả `hasSecret: true`).
  - Kiểm: `kind` ∈ {email, webhook}; email: 1–10 địa chỉ hợp lệ; webhook: URL `https://` (cho phép `http://` chỉ khi
    `Channels__AllowHttp=true`, mặc định tắt).
  - DELETE: 409 nếu Route còn dùng.
- `POST /api/channels/{id}/test` — Admin, gửi một tin thử, trả kết quả đồng bộ (không xếp hàng).
- `POST /api/channels/{id}/retry-failed` — Admin, chuyển các `failed` về `pending`.
- `/api/routes` GET / POST / PATCH: thêm `channelIds: string[]` (tối đa 10, không trùng, mọi id tồn tại).
  Không ảnh hưởng `destinationIds`.
- `GET /api/alert-groups/{id}/deliveries` — log gửi của nhóm (kênh, sự kiện, trạng thái, lỗi cuối).
- Audit: `channel.create` / `channel.update` / `channel.delete`, ghi diff trừ `secret` (chỉ ghi `secretChanged: true`).
- Sửa đủ bộ: route → `types/alerting.ts` → `endpoints` → hook → `design/L1.md` + `backend/README.md`.

## 8. Web

- Trang mới `/dashboard/channels` (Admin): bảng kênh (tên, loại, mức tối thiểu, trạng thái, lỗi gửi gần nhất), form
  Email / Webhook, nút Gửi thử, nút Gửi lại lỗi.
- Form Route: thêm ô chọn kênh (Autocomplete multiple), đặt cạnh ô Destination Telegram.
- Chi tiết Alert Group: mục "Đã gửi tới" liệt kê log gửi (kênh, sự kiện, trạng thái). Đây là thay đổi UI duy nhất ở màn nhóm.
- Màn Nhật ký: ghi `channel.*`.
- Ẩn trang kênh với người không phải Admin (theo quyền hiện có).

## 9. Tài liệu

- `design/L1.md`: mục Act / "Để sau" (bỏ "Outgoing webhook", ghi trạng thái), bảng dữ liệu (3 bảng mới), bảng API, quy tắc xếp hàng.
- `backend/README.md`: bảng API, biến môi trường SMTP / PublicUrl / Channels.
- `deploy/README.md`: biến môi trường mới, cần egress tới SMTP và tới các URL webhook.

## 10. Kiểm

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`. Test thuần: chữ ký HMAC (vector cố định), backoff, phân loại lỗi
  (400 / 401 / 408 / 429 / 500), kiểm danh sách địa chỉ, quy tắc `severity_raised` / `resolved` chỉ khi đã báo `opened`.
- E2E với Postgres thật:
  - Webhook: receiver giả (một HTTP server nhỏ) nhận đúng `event`, đúng chữ ký; 500 → retry rồi `failed` sau 6 lần;
    401 → `failed` ngay; timeout → retry.
  - Email: Mailpit (thêm vào `docker-compose.yml` cho máy dev) nhận thư đúng tiêu đề, đúng người nhận.
  - Mức: kênh `critical` không nhận nhóm `warning`; nhóm `warning` vượt lên `critical` → nhận `severity_raised`.
  - `resolved` không gửi cho kênh chưa từng nhận `opened`.
  - Kênh bị tắt sau khi xếp hàng → bản ghi bỏ qua, không gửi.
  - Giới hạn tốc độ: 100 sự kiện trong một phút → không quá 30 thư / kênh / phút.
  - Secret không lộ: API, log, audit đều không có giá trị secret.
  - Migration trên DB trống và DB có dữ liệu cũ (chỉ thêm bảng, dữ liệu Telegram không đổi).
  - Hồi quy: e2e Shadow / Storm / Escalation / L3 / lọc mức độ / Destination nhiều chat.
- Frontend: `tsc`, `eslint`, `vitest`, `next build`; trang Kênh và form Route ở 1280 / 390 px, không lỗi console.

## 11. Triển khai

- Migration chỉ thêm bảng: rollback = deploy lại image cũ (bảng mới bị bỏ qua), không cần khôi phục DB.
- Trước khi bật: đặt `Smtp__*`, `PublicUrl`, `Channels__Secret` trong Secret của cụm; kiểm egress tới SMTP.
- Bật từng bước: tạo 1 kênh webhook test, gắn vào 1 Route thử, quan sát log gửi trước khi gắn Route thật.
- Hai PR tách nhau (xem Q10): PR 1 là webhook (không cần SMTP); PR 2 là email.

## 12. Câu hỏi (mặc định in đậm)

| # | Câu hỏi | Mặc định đề xuất |
|---|---|---|
| Q1 | Sự kiện nào gửi? | **Mở (gồm reopen, xem mục 4 quy tắc 6), tăng mức, resolve**. Không gửi ack / snooze / Incident. Chốt 28/12/2026: reopen vẫn gửi như mở mới |
| Q2 | Mức tối thiểu theo kênh? | **Có, một ngưỡng `min_severity` như Destination** |
| Q3 | Khi có bão alert (hàng trăm nhóm cùng lúc)? | **Giới hạn 30 thư/webhook mỗi kênh mỗi phút, phần dư ở trạng thái pending chờ**. Tin tóm tắt bão để sau |
| Q4 | Lưu secret webhook? | **Mã hoá AES-GCM bằng `Channels__Secret`** (thêm crate `aes-gcm`); không trả ra API |
| Q5 | Địa chỉ email? | **Danh sách trong một kênh, tối đa 10** |
| Q6 | Gửi email bằng gì? | **SMTP** (`lettre`). API nhà cung cấp để sau |
| Q7 | Định dạng webhook? | **JSON chung v1**. Preset Slack / Teams để sau |
| Q8 | Cấp kênh? | **Kênh toàn cục, gắn vào từng Route** (không cấu hình riêng từng Route) |
| Q9 | Link trong thư / webhook? | **Cần biến `PublicUrl`** (URL web công khai). Thiếu thì bỏ link, vẫn gửi |
| Q10 | Chia PR? | **Hai PR: webhook trước, email sau** |
| Q11 | Escalation qua kênh mới? | **Không** — Escalation vẫn qua Telegram (v1) |
| Q12 | Giữ log gửi bao lâu? | **14 ngày**, xoá theo chu kỳ như `snapshots` |

Câu hỏi còn mở: Q3 (bão), Q4 (mã hoá secret cần thêm crate), Q9 (giá trị `PublicUrl` thực tế). Các câu còn lại dùng mặc định.
