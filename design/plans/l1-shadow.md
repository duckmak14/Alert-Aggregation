# Plan — L1 giai đoạn 2 "Shadow": gửi Alert Group sang Telegram

Nhánh `feat/l1-shadow` (từ `main` @ `d2b914f`). Mức **Lớn** (migration, chạm định tuyến / vòng đời, nhiều module).
Thiết kế đã chốt qua buổi hỏi đáp ngày 2026-12-14; plan này chỉ ghi lại và chia bước. **Chưa code cho tới khi duyệt.**

## 1. Mục tiêu và phạm vi

Gửi **một chiều** mỗi Alert Group thành một tin nhắn Telegram (root message), sửa theo trạng thái hiện tại, cùng reply
cho các sự kiện `loud`. Chạy song song receiver `telegram_configs` cũ của Alertmanager trong 1–2 tuần để so sánh bằng mắt.

Ngoài phạm vi: nút Ack / Snooze / Resolve trong Telegram, ack timeout, Reminder, outgoing webhook (giai đoạn 3);
nhiều bot / bảng `connections`, lọc theo mức độ trên Destination, nhiều Destination cho một Route, Slack / Teams / email.

## 2. Vận hành song song

- Alertmanager: giữ nguyên receiver cũ, thêm receiver `alert-aggregation` (webhook) với `continue: true`.
- Tin của hệ thống mới vào **chat hoặc topic riêng**, không chung chat của receiver cũ.
- Rút lui: đặt `Telegram__Enabled=false` là dừng gửi, không cần deploy lại code.

## 3. Cấu hình mới (`appsettings.json`, ghi đè bằng env)

| Khoá | Mặc định | Ghi chú |
|---|---|---|
| `Telegram:Enabled` | `false` | Tắt: dispatcher không gọi Telegram, dữ liệu vẫn đánh dấu dirty |
| `Telegram:BotToken` | rỗng | Chỉ qua env `Telegram__BotToken`. Không log, không trả qua API |
| `Telegram:ApiBase` | `https://api.telegram.org` | Đổi được để thử với mock / proxy ngược |
| `App:PublicUrl` | rỗng | Dựng link `Xem chi tiết`; rỗng thì bỏ link |

Proxy ra ngoài: `reqwest` tự đọc `HTTPS_PROXY` / `NO_PROXY`. Cụm hiện tại ra được internet.
`Enabled=true` mà thiếu `BotToken` → app dừng lúc khởi động với lỗi rõ ràng.

## 4. Dữ liệu — migration `20261215000000_l1_shadow.sql` (chỉ thêm, không xoá / đổi kiểu cột cũ)

```sql
CREATE TABLE destinations (
    id                UUID PRIMARY KEY,
    name              TEXT NOT NULL UNIQUE,
    chat_id           BIGINT NOT NULL,
    message_thread_id BIGINT,               -- topic của supergroup, tuỳ chọn
    enabled           BOOLEAN NOT NULL DEFAULT TRUE,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE routes ADD COLUMN destination_id UUID REFERENCES destinations (id) ON DELETE RESTRICT;

CREATE TABLE group_messages (
    id                    BIGSERIAL PRIMARY KEY,
    alert_group_id        UUID NOT NULL REFERENCES alert_groups (id) ON DELETE CASCADE,
    destination_id        UUID REFERENCES destinations (id) ON DELETE SET NULL,
    chat_id               BIGINT NOT NULL,      -- chép lúc tạo: tin gắn cố định với nơi gửi
    message_thread_id     BIGINT,
    message_id            BIGINT,               -- NULL = chưa gửi root
    rendered_hash         TEXT,                 -- hash nội dung root đã gửi; trùng thì không edit
    dirty                 BOOLEAN NOT NULL DEFAULT TRUE,
    version               BIGINT NOT NULL DEFAULT 1,  -- tăng mỗi lần mark_dirty
    claimed_until         TIMESTAMPTZ,                -- lease của dispatcher đang gửi
    last_timeline_id_sent BIGINT NOT NULL DEFAULT 0,  -- con trỏ reply
    attempts              INT NOT NULL DEFAULT 0,
    next_attempt_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    blocked               BOOLEAN NOT NULL DEFAULT FALSE, -- lỗi 400/403: dừng thử tới khi Admin sửa
    last_error            TEXT,
    sent_at               TIMESTAMPTZ,
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (alert_group_id, destination_id)
);

CREATE INDEX ix_group_messages_due ON group_messages (next_attempt_at) WHERE dirty AND NOT blocked;
```

- Xoá Destination: Route còn dùng → `RESTRICT` (API trả **409** kèm tên Route). Chỉ còn `group_messages` → `SET NULL`,
  dispatcher bỏ qua các dòng có `destination_id IS NULL`.
- Tác động khi app tự migrate: chỉ thêm bảng / cột nullable, không khoá lâu bảng lớn, chạy ngay trên DB đang có dữ liệu.

## 5. Ghi (trong groups writer, giữ advisory lock)

Không gọi mạng trong đường ghi. Thêm `messenger::mark_dirty(conn, group_id)` vào `groups.rs`:

1. Nếu nhóm chưa có `group_messages` và Route của nhóm có Destination (đang `enabled`) → `INSERT` dòng mới
   (chép `chat_id`, `message_thread_id`; con trỏ = 0 để reply cả sự kiện `created`? — xem **Câu hỏi 2**).
2. Có rồi → `UPDATE ... SET dirty = true, version = version + 1` (không đụng `next_attempt_at`, `claimed_until`, `blocked`).
   Dòng này không bao giờ bị dispatcher khoá lâu (xem mục 6), nên groups writer không phải chờ lệnh gọi mạng.
3. `pg_notify('messenger', '')`.

Gọi ở: cuối `timeline()` (mọi sự kiện, loud hay quiet, đều có thể đổi nội dung root) và trong `refresh_group`
(đổi `firing_count` / `severity` không kèm timeline). Lệnh người dùng (`execute`) và `sweep` đi qua `timeline()` nên được phủ.

**Gán Destination cho Route** (`PATCH /api/routes/{id}`): khi `destination_id` đổi từ rỗng / khác sang giá trị mới, chạy
trong transaction có `groups::lock`: tạo `group_messages` cho các nhóm **đang mở** của Route chưa có tin, với
`last_timeline_id_sent = MAX(timeline_entries.id)` của nhóm đó (gửi bù root, không gửi reply lịch sử). Đổi Destination
không động vào tin đã có: nhóm cũ tiếp tục sửa ở nơi cũ.

## 6. Dispatcher (`src/messenger/`)

Tokio task cạnh `worker`, khởi động trong `main.rs`. Đánh thức bằng `LISTEN messenger` hoặc quét 5 s/lần.
`Telegram:Enabled=false` → không spawn (dirty vẫn tích lại; bật lên thì gửi theo trạng thái hiện tại).

Mỗi vòng, lặp tới khi hết việc:

1. **Nhận việc** — transaction ngắn, commit ngay: `UPDATE group_messages SET claimed_until = now() + 2 phút
   WHERE id = (SELECT id ... WHERE dirty AND NOT blocked AND destination_id IS NOT NULL AND next_attempt_at <= now()
   AND (claimed_until IS NULL OR claimed_until < now()) ORDER BY next_attempt_at LIMIT 1 FOR UPDATE SKIP LOCKED)
   RETURNING ..., version`. Đọc nhóm + alert firing + timeline `loud` có `id > last_timeline_id_sent`.
   **Không** giữ `groups::lock`, **không** giữ khoá dòng khi gọi mạng; lease 2 phút chặn replica khác gửi trùng,
   process chết giữa chừng thì lease tự hết hạn.
2. Gọi Telegram (ngoài transaction):
   - `message_id IS NULL` → `sendMessage` root.
   - Nội dung root đổi (`rendered_hash` khác) → `editMessageText`.
   - Mỗi sự kiện `loud` mới → `sendMessage` với `reply_parameters.message_id = root`; **> 5** sự kiện dồn → gộp một reply.
3. Thành công → lưu `message_id` **ngay sau** khi `sendMessage` root trả về (để lỗi ở bước reply không làm gửi root
   lần hai), rồi `rendered_hash`, con trỏ, `claimed_until = NULL`, `attempts = 0`, `last_error = NULL`, và
   `dirty = (version <> version đã nhận)` — có ghi mới trong lúc gửi thì vẫn dirty cho vòng sau.
4. Lỗi (luôn `claimed_until = NULL`, `attempts + 1`, ghi `last_error`):
   | Lỗi Telegram | Xử lý |
   |---|---|
   | 429 | `next_attempt_at = now() + retry_after` |
   | `message is not modified` | coi như thành công |
   | `message to edit not found` | xoá `message_id`, gửi root mới ở lần sau |
   | 400 / 403 khác (sai `chat_id`, bot bị kick) | `blocked = true`, ghi `last_error`; Admin sửa / bấm gửi thử thì mở lại |
   | Mạng / 5xx | backoff `min(5 phút, 5 s × 2^attempts)` |

Tách **hàm thuần** để unit test: `render_root(group, alerts, public_url) -> String`, `render_reply(entries) -> String`,
`plan(state) -> Vec<Action>` (send root / edit / reply / gộp), `classify(error) -> Retry`.

Client: `reqwest` dùng chung một `Client`, timeout 10 s. Bot token chỉ nằm trong URL gọi API, **không bao giờ log URL**
(log `method` + mã lỗi + `description` của Telegram).

## 7. Nội dung tin (HTML, tiếng Việt, escape mọi giá trị từ label / annotation)

```
🔴 CRITICAL · Đang firing
#42 KubePodCrashLooping
Route: ocp-prod · 3 alert đang firing · Owner: Nguyễn A
• pod=api-7f9 namespace=payments
• ... (tối đa 5 dòng, còn lại "và 4 alert khác")
Xem chi tiết → {App__PublicUrl}/dashboard/alerts/{id}
```

Trạng thái: 🔴 firing · 🟡 acknowledged · 💤 snoozed (kèm hạn) · ✅ resolved (kèm người / hệ thống). Giới hạn 4096 ký tự:
cắt danh sách alert trước khi vượt. Reply: một dòng cho mỗi sự kiện (`Mở lại`, `Đã resolve bởi hệ thống`, `Lên CRITICAL`, ...).

## 8. API (đủ bộ theo mục 4 `CLAUDE.md`)

| Method | Đường dẫn | Quyền |
|---|---|---|
| GET | `/api/destinations` | đăng nhập |
| POST, PATCH, DELETE | `/api/destinations`, `/api/destinations/{id}` | Admin; DELETE trả 409 nếu Route còn dùng |
| POST | `/api/destinations/{id}/test` | Admin; gửi tin thử ngay, trả lỗi Telegram nếu có; thành công thì bỏ `blocked` của các dòng thuộc Destination |
| PATCH | `/api/routes/{id}` | thêm trường `destinationId` (nullable) |
| GET | `/api/routes` | thêm `destinationId` |
| GET | `/api/alert-groups/{id}` | thêm `messages: [{ destinationName, state: sent \| pending \| failed \| blocked, lastError, sentAt }]` |

## 9. Frontend

- Màn mới `/dashboard/destinations`: `app/dashboard/destinations/page.tsx`, `sections/destination/view/`, `paths.ts`,
  `config-navigation.tsx`; bảng + form thêm/sửa + nút **Gửi tin thử** (chỉ Admin).
- Form Route: ô chọn Destination (có "Không gửi").
- Chi tiết nhóm: khối "Telegram" hiện trạng thái gửi và `lastError`.
- `types/alerting.ts`, `endpoints` trong `utils/axios.ts`, hook trong `api/alerting.ts`; chữ hiển thị vào `vi.json` + `en.json`.

## 10. Dependency

`reqwest = { version = "0.13", default-features = false, features = ["json", "rustls", "http2"] }` — xem **Câu hỏi 1**
về crypto provider. Không thêm dev-dependency mock HTTP.

## 11. Tài liệu (cùng nhánh)

`design/L1.md`: bảng giai đoạn (Shadow → đang làm), thuật ngữ Destination, mục xử lý gửi tin, bảng Lưu trữ, bảng API,
"Để sau" (lọc mức độ, nhiều Destination / Route, nhiều bot). `backend/README.md`: cấu hình `Telegram__*`, API mới.
`CLAUDE.md` gốc mục 9: thêm giai đoạn 2 đang làm. `backend/CLAUDE.md`: thêm `src/messenger/` vào bảng cấu trúc.

## 12. Thứ tự làm (mỗi bước một commit)

1. Migration + cấu hình + `reqwest`, app khởi động được với DB cũ và DB trống.
2. `messenger/render.rs`, `plan.rs` (hàm thuần) + unit test.
3. `mark_dirty` trong `groups.rs` + backfill khi gán Destination.
4. Dispatcher + client Telegram.
5. API Destinations, mở rộng Route / chi tiết nhóm.
6. Frontend.
7. Tài liệu.

## 13. Kiểm

| Loại | Cách |
|---|---|
| Mọi bước | `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`; FE: `pnpm lint`, `pnpm exec tsc --noEmit`, `pnpm test` |
| Hàm thuần | test: escape HTML, cắt 4096 ký tự, gộp > 5 reply, phân loại lỗi 429 / not modified / not found / 403 |
| E2E | Postgres thật + bot thử và group thử của anh (token qua env trên máy anh). Gửi webhook firing → root xuất hiện; ack trên UI → root đổi; resolve → root ✅ + reply; firing lại trong reopen window → cùng root + reply "Mở lại"; `Enabled=false` → không gửi, bật lại → gửi trạng thái hiện tại; chat_id sai → `blocked`, gửi thử sau khi sửa → hết blocked |
| Nhiều replica | chạy 2 process `cargo run` (cổng khác) cùng DB, bắn 20 webhook: mỗi nhóm đúng một root |
| Migration | DB trống và DB đã có dữ liệu giai đoạn 1 |

**Chưa thử được trong nhánh**: Alertmanager thật, cụm OpenShift thật, lượng alert thật, chạy song song 1–2 tuần.

## 14. Câu hỏi (trả lời "dùng mặc định" để lấy hết)

1. **Crypto provider của TLS.** `reqwest` 0.13 với feature `rustls` dùng `aws-lc-rs`, còn sqlx đang dùng `ring` →
   binary có hai provider và rustls có thể panic khi không biết chọn cái nào. **Mặc định:** dùng `rustls`
   (aws-lc-rs), gọi `rustls::crypto::aws_lc_rs::default_provider().install_default()` đầu `main()` (thêm `rustls`
   làm dependency trực tiếp, cùng bản 0.23 đã có trong lockfile), kiểm `docker build` trên image slim.
   Phương án khác: `rustls-no-provider` + cài `ring`, binary nhỏ hơn nhưng tự cấu hình verifier.
2. **Reply cho sự kiện `created`.** Root đã thể hiện nhóm mới, reply "Đã tạo" là thừa. **Mặc định:** con trỏ bắt đầu
   bằng id sự kiện `created`, không reply cho nó.
3. **Nhóm resolved bao lâu thì thôi sửa root.** **Mặc định:** không giới hạn — mọi thay đổi (vd Reopen) vẫn sửa root cũ.
   Telegram cho bot sửa tin của chính nó không giới hạn thời gian trong group.
4. **Destination `enabled = false`.** **Mặc định:** coi như Route không có Destination cho nhóm **mới**; tin đã có vẫn
   được cập nhật.
5. **Link chi tiết khi thiếu `App__PublicUrl`.** **Mặc định:** bỏ dòng link, ghi cảnh báo một lần lúc khởi động.
