# alert-api (Rust)

Backend của Alert Aggregation: nhận webhook Alertmanager, lưu Postgres, phục vụ API cho frontend.
Cùng nền với `logistics-be` (axum 0.8 + sqlx 0.8 + Postgres + JWT, cấu hình kiểu `appsettings.json`), gói trong một crate.

## Chạy

```bash
# Postgres: docker compose up -d postgres (ở thư mục gốc repo)
export Jwt__Secret="chuoi-bi-mat-dai-toi-thieu-32-ky-tu..."
export Admin__Email=admin@local Admin__Password=admin123   # tạo Admin đầu tiên khi bảng users trống
cargo run                                                  # http://localhost:5000
```

Biến môi trường ghi đè `appsettings.json` theo khoá, `:` đổi thành `__`
(vd `ConnectionStrings__Postgres`, `Server__Address`). Migration chạy tự động lúc khởi động (`Database__RunMigrations=false` để tắt).

## API

Thiết kế đầy đủ: [design/L1.md](../design/L1.md).

| Method | Đường dẫn | Ghi chú |
|---|---|---|
| GET | `/healthz` | probe |
| GET | `/metrics` | Prometheus text, không cần đăng nhập: snapshot pending / lỗi, nhóm đang mở, tuổi heartbeat, tin Telegram chờ / bị chặn, vòng lặp worker / dispatch, nhóm đang chạy escalation (`alert_api_escalations_active`), tin riêng chờ gửi / lỗi 24 giờ (`alert_api_direct_messages{status}`), silence đang hiệu lực và tuổi lần đồng bộ silence theo Integration (`alert_api_silences_active`, `alert_api_silence_sync_age_seconds`), Incident chưa Resolved theo SEV (`alert_api_incidents_open{severity}`), việc sau sự cố chưa xong (`alert_api_postmortem_actions_open{overdue}`). Rule: `deploy/k8s/monitoring.yaml` |
| POST | `/api/auth/login` | `{ email, password, totpCode?, recoveryCode? }` → `{ accessToken, user }`. Đã bật TOTP mà thiếu mã → 401 `code: totp_required`; sai mã 5 lần / 15 phút → khoá 15 phút |
| GET | `/api/auth/me` | Bearer JWT hoặc PAT; có `telegramLinked`, `mustChangePassword`, `totpEnabled`, `recoveryCodesLeft` |
| POST | `/api/me/totp/setup`, `/api/me/totp/enable` | Bật xác thực 2 lớp (không dùng PAT): setup → `{ secret, otpauthUri, qrSvg, expiresAt }` (hết hạn 10 phút); enable `{ code }` → `{ recoveryCodes }` (10 mã, hiện một lần) |
| POST | `/api/me/totp/disable`, `/api/me/totp/recovery-codes` | Tắt `{ password, code }` (mã 6 số hoặc mã khôi phục) → 204; tạo lại mã khôi phục `{ code }` (mã 6 số) → `{ recoveryCodes }` |
| POST | `/api/me/password` | `{ currentPassword, newPassword }` (≥ 10 ký tự) → `{ accessToken, user }`; các phiên khác bị đăng xuất |
| GET / POST | `/api/users` | Admin. POST `{ email, displayName, roles }` → `{ user, temporaryPassword }` (mật khẩu tạm hiện một lần) |
| PATCH | `/api/users/{id}` | Admin. `{ displayName?, roles?, disabled? }`; không khoá / hạ quyền Admin cuối cùng, không tự khoá mình |
| GET | `/api/audit-log` | Admin. Lọc `actorId`, `targetType`, `targetId`, `action`, `from`, `to`, phân trang `page` / `pageSize` → `{ items, total }`. Thay đổi cấu hình / tài khoản và đăng nhập, giữ 365 ngày, không chứa bí mật |
| POST | `/api/users/{id}/reset-totp` | Admin, không dùng PAT. Gỡ TOTP của người khác → `UserAdminDto` (`totpEnabled: false`) |
| POST | `/api/users/{id}/reset-password` | Admin. → `{ user, temporaryPassword }`; đăng xuất mọi phiên và thu hồi mọi PAT của người đó |
| GET / POST | `/api/me/tokens` | PAT của chính mình (cần đăng nhập bằng mật khẩu, không dùng PAT). GET: token còn hiệu lực + hết hạn trong 30 ngày `{ id, name, prefix, scope, createdAt, expiresAt, lastUsedAt }`; POST `{ name, scope: read\|write, expiresInDays: 30\|90\|365 }` → như trên + `token` (bản rõ một lần). Tối đa 10 token còn hiệu lực |
| DELETE | `/api/me/tokens/{id}` | Thu hồi PAT của chính mình → 204 |
| POST / DELETE | `/api/me/telegram-link` | POST: tạo mã liên kết một lần `{ code, expiresAt, botUsername }` (cần `Telegram__Actions=true`); DELETE: gỡ liên kết |
| POST | `/api/webhook/alertmanager` | Bearer **token của Integration**, payload webhook chuẩn (v4). Lưu snapshot rồi trả **202**; worker xử lý sau |
| GET | `/api/alert-groups` | lọc `status` (`open` mặc định, `all`, hoặc danh sách), `severity`, `routeId`, `integrationId`, `q`, `page`, `pageSize` |
| GET | `/api/alert-groups/summary` | số nhóm theo trạng thái, heartbeat từng Integration, top alertname |
| GET | `/api/alert-groups/{id}` | nhóm + alert + timeline + `messages` (trạng thái tin Telegram, `storm` = trong tin tóm tắt bão) + `stormId` + `oncall` (người đang trực theo lịch của Route khi nhóm chưa resolve, không thì `null`) + `escalation` (tiến độ escalation khi nhóm Firing và Route có policy: `policyName`, `step`/`steps`, `round`/`rounds`, `nextAt`; không thì `null`) + `silences` (silence còn hiệu lực do app tạo cho nhóm) |
| POST | `/api/alert-groups/{id}/{ack,unack,snooze,unsnooze,resolve,unresolve,notes}` | snooze: `{ minutes }` hoặc `{ until }`; notes: `{ text }` |
| POST | `/api/alert-groups/{id}/silence` | `{ minutes \| until, comment? }` (1 phút – 7 ngày) → 204: tạo silence trên Alertmanager của mọi Integration có alert firing trong nhóm, nhóm thành Snoozed tới lúc hết hạn. 400 khi Integration chưa có Alertmanager URL, 502 khi Alertmanager lỗi |
| POST | `/api/alert-groups/{id}/unsilence` | 204: gỡ silence của app cho nhóm, nhóm về Firing |
| GET | `/api/silences` | lọc `integrationId`, `state` (`active` mặc định, `expired`, `all`); silence đồng bộ từ Alertmanager, kèm `alertGroupId` / `alertGroupNumber` nếu do app tạo |
| DELETE | `/api/silences/{integrationId}/{silenceId}` | Admin, gỡ silence bất kỳ (kể cả tạo ngoài app) |
| GET / POST | `/api/integrations` | POST (Admin) trả `token` một lần duy nhất. `heartbeatMonitored` (mặc định `true`): theo dõi heartbeat. Trường Silence sync: `alertmanagerUrl` (rỗng = tắt), `alertmanagerAuth` (`none`/`bearer`), `alertmanagerTokenKey`; chỉ đọc `alertmanagerTokenPresent`, `silenceSyncAt`, `silenceSyncError` |
| PATCH / DELETE | `/api/integrations/{id}` | Admin |
| POST | `/api/integrations/{id}/rotate-token` | Admin, cấp token mới |
| POST | `/api/integrations/{id}/test-alertmanager` | Admin, gọi `GET /api/v2/status` → `{ version, cluster, uptime }`, lỗi → 502 |
| GET / POST | `/api/routes` | Admin để tạo; trường `destinationIds` (danh sách theo thứ tự, mọi loại, tối đa 5, `[]` = không gửi; hai Destination Telegram cùng chat + topic → 400; trường cũ `destinationId` gửi một mình → 400), trả thêm `destinations` (tên), `ackTimeoutMinutes`, `reminderMinutes` (có thể `null` = tắt), `oncallScheduleId` (lịch trực, `null` = không gắn), `escalationPolicyId` (`null` = không escalation; có thì không chạy Reminder) |
| PATCH / DELETE | `/api/routes/{id}` | Admin; Route mặc định không xoá được. Thêm Destination Telegram vào `destinationIds` → gửi bù tin gốc cho nhóm đang mở chưa có tin ở đó (loại khác chỉ nhận sự kiện mới), trả `attachedGroups`; bỏ Destination → tin đã gửi vẫn được cập nhật |
| POST | `/api/routes/test` | `{ labels }` → Route, Group key, tiêu đề |
| GET | `/api/snapshots`, `/api/snapshots/{id}` | body webhook nguyên văn |
| POST | `/api/snapshots/{id}/replay` | Admin, xử lý lại |
| GET / POST | `/api/destinations` | GET khi đăng nhập (trả `kind`, `hasSecret`, `failedDeliveries`, `lastError`, `activeStorm`; `config` chỉ trả cho Admin, người dùng thường nhận `null`). POST (Admin) `{ name, kind?, enabled?, minSeverity?, ... }`, `kind` mặc định `telegram`, không đổi sau khi tạo: `telegram` `{ chatId, messageThreadId?, stormThreshold?, stormWindowMinutes? }`; `email` `{ config: { to: [...], template? } }` (tối đa 10 địa chỉ, cần `Smtp__*`; `template` = `{ subject, body }`, xem mục Mẫu email); `webhook` `{ config: { url, template? }, secret? }` (`template` = `{ body }`, chuỗi JSON tự soạn; `https://`, `http://` chỉ khi `Channels__AllowHttp=true`; `secret` cần `Channels__Secret`); `msteams` `{ config: { url } }` (URL flow Workflows, mã hoá bằng `Channels__Secret`, không bao giờ trả lại). `minSeverity`: `info` mặc định \| `warning` \| `critical` |
| PATCH / DELETE | `/api/destinations/{id}` | Admin. PATCH như POST; gửi `kind` khác loại đang có → 400; `config` không gửi = giữ; email / webhook gửi `config` không có `template` = giữ mẫu cũ, `template: null` = về mẫu mặc định; `secret` (webhook): không gửi = giữ, `null` / `""` = xoá, chuỗi = đặt mới. Telegram hạ `minSeverity` thì gửi bù tin gốc cho nhóm đang mở nay đủ mức, trả thêm `attachedGroups`. DELETE trả 409 khi Route còn dùng |
| POST | `/api/destinations/{id}/test` · `/retry-failed` | Admin. Gửi tin thử ngay, kể cả Destination đang tắt (Telegram cần `Telegram__BotToken`, thành công thì mở lại tin bị chặn); lỗi gửi trả về trong `message`. `/retry-failed`: đưa mọi lần gửi `failed` (loại gửi theo sự kiện) về hàng đợi → `{ requeued }` |
| POST | `/api/destinations/email-preview` | Admin. `{ subject, body, event }` (`opened` / `severity_raised` / `resolved`) → `{ subject, text, html }` dựng bằng dữ liệu mẫu, không gửi thư |
| POST | `/api/destinations/webhook-preview` | Admin. `{ body, event }` (`body: null` = body mặc định) → `{ body }` là JSON sẽ gửi, dựng bằng dữ liệu mẫu, không gọi URL nào |
| GET | `/api/alert-groups/{id}/deliveries` | Lần gửi Email / Webhook / Teams của nhóm, cũ trước: `{ id, destinationId, destination, kind, event, status, attempts, lastError, createdAt, sentAt }` |
| GET / POST | `/api/oncall/schedules` | GET khi đăng nhập (kèm `current`, `next`, `members`, `routes`); POST (Admin) `{ name, memberIds, shiftDays?, handoffTime?, startDate? }` |
| PATCH / DELETE | `/api/oncall/schedules/{id}` | Admin; DELETE trả 409 khi Route còn dùng |
| GET | `/api/oncall/schedules/{id}/shifts?days=14` | Các ca từ bây giờ (1–60 ngày) + ca thay tạm sắp tới |
| POST | `/api/oncall/schedules/{id}/overrides` | `{ userId?, startsAt, endsAt }` ≤ 31 ngày; người không phải Admin chỉ tạo cho chính mình |
| DELETE | `/api/oncall/overrides/{id}` | Admin, hoặc người trực thay / người tạo |
| GET / POST | `/api/escalation-policies` | GET khi đăng nhập (kèm `steps`, `routes`); POST (Admin) `{ name, repeat (0–5), steps: [{ scheduleId? \| userId?, waitMinutes (1–1440) }] }`, 1–10 bước |
| PATCH / DELETE | `/api/escalation-policies/{id}` | Admin; gửi `steps` là thay cả danh sách; DELETE trả 409 khi Route còn dùng. DELETE lịch trực cũng trả 409 khi bước nào dùng lịch đó |
| GET / POST | `/api/incidents` | GET lọc `status` (`open` mặc định, `resolved`, `all`), `severity`, `postmortem=missing` (SEV1 / SEV2 đã Resolved chưa công bố postmortem), phân trang. POST `{ title?, severity?, summary?, commanderId?, destinationId?, alertGroupIds? }`: thiếu tiêu đề / SEV / Destination thì lấy theo nhóm đầu tiên (critical → `sev2`, còn lại `sev3`; Destination Telegram đầu tiên của Route; chọn Destination loại khác → 400), `destinationId: null` = không gửi Telegram; Chỉ huy mặc định là người khai báo |
| GET / PATCH / DELETE | `/api/incidents/{id}` | Thêm `startedAt`, `postmortemStatus`. GET kèm `groups`, `responders`, `suggestedGroups` (nhóm mở cùng `cluster` + `namespace`), `timeline`, `messages`. PATCH `{ title, severity, summary, status, commanderId, destinationId }`; Resolved chỉ mở lại về `investigating`. DELETE: Admin, gỡ các nhóm, tin Telegram đã gửi giữ nguyên |
| POST | `/api/incidents/{id}/updates` · `/notes` | `{ text, status? }` cập nhật (reply Telegram) / `{ text }` ghi chú (chỉ web) |
| POST / DELETE | `/api/incidents/{id}/groups`, `/api/incidents/{id}/groups/{groupId}` | `{ alertGroupIds }` (tối đa 100; nhóm thuộc Incident khác thì chuyển) / gỡ nhóm |
| POST / DELETE | `/api/incidents/{id}/responders`, `/api/incidents/{id}/responders/{userId}` | `{ userId }` hoặc `{ scheduleId }` (người đang trực lúc thêm; lịch trống → 400). Đã có → 409; Incident đã xử lý → 409. Người được thêm nhận tin riêng có nút Tham gia nếu đã liên kết Telegram |
| POST | `/api/incidents/{id}/join` | người gọi tự tham gia (chưa là người hỗ trợ thì thêm luôn) |
| GET | `/api/users/options` | mọi người đăng nhập: `[{ id, name }]` người dùng đang hoạt động |
| GET / PUT | `/api/incidents/{id}/postmortem` | GET → postmortem + `actions` (404 nếu chưa có). PUT tạo / sửa `{ summary?, impact?, rootCause?, whatWentWell?, whatWentWrong?, startedAt? }` (mỗi ô ≤ 20 000 ký tự; `startedAt` không sau lúc khai báo) |
| POST | `/api/incidents/{id}/postmortem/publish` · `/unpublish` | công bố cần Incident đã Resolved (409 nếu chưa); công bố gửi một reply vào luồng Telegram của Incident |
| GET | `/api/incidents/{id}/postmortem.md` | `text/markdown`, tải `INC-N-postmortem.md` (gồm cập nhật, không gồm ghi chú nội bộ) |
| POST | `/api/incidents/{id}/postmortem/actions` | `{ title, ownerId?, dueDate? }` (`YYYY-MM-DD`), cần đã có postmortem |
| GET / PATCH / DELETE | `/api/postmortem-actions`, `/api/postmortem-actions/{id}` | GET `owner=me` (mặc định) \| `all`, `status=open` (mặc định) \| `overdue` \| `done` \| `all`. PATCH `{ title?, ownerId?, dueDate?, done? }`. DELETE: việc đã xong → 409 |
| GET | `/api/incidents/stats?months=6` | 1–24 tháng, mới nhất trước, chia theo giờ Việt Nam: `total`, `sev1..sev4`, `resolved`, `mttaSeconds` / `mttrSeconds` `{ avg, p50 }`, `missingPostmortems` |

### Gọi API bằng Personal Access Token

Tạo token ở menu tài khoản → **Token API** trên web, rồi gửi như JWT:

```bash
curl -H "Authorization: Bearer $AA_TOKEN" http://<backend>/api/alert-groups?status=open
curl -X POST -H "Authorization: Bearer $AA_TOKEN" http://<backend>/api/alert-groups/<id>/ack   # cần token Đọc và ghi
```

Token có quyền như chủ token (Admin thì sửa được cấu hình). Token `read` chỉ gọi được GET (method khác → 403). PAT không
dùng được cho `/api/me/*` và `/api/users*` (403). Hết hạn, bị thu hồi hoặc chủ bị khoá → 401. Thao tác cấu hình bằng PAT
ghi Audit log `source = api`. Không đưa token vào URL hay log.

## Telegram (L1 giai đoạn 2 "Shadow", giai đoạn 3 "Act")

| Biến | Mặc định | Ghi chú |
|---|---|---|
| `Telegram__Enabled` | `false` | Công tắc tắt khẩn cấp: `false` thì không gửi gì, bật lại gửi theo trạng thái hiện tại |
| `Telegram__BotToken` | rỗng | Chỉ đặt qua env / Secret. Bắt buộc khi `Enabled=true` |
| `Telegram__ApiBase` | `https://api.telegram.org` | |
| `Telegram__Actions` | `false` | Nút Ack / Snooze / Resolve dưới tin gốc + nhận thao tác bằng `getUpdates` (một replica poll). `false` thì bỏ nút ở lần sửa tin kế tiếp |

Proxy ra ngoài: đặt `HTTPS_PROXY` / `NO_PROXY`. Tạo bot bằng BotFather, thêm bot vào group, tạo Destination với
`chat_id` của group (dạng `-100…`), bấm **Gửi tin thử**, rồi gán Destination cho Route. Thiết kế: [design/L1.md](../design/L1.md).

Nút thao tác: bật `Telegram__Actions=true`; bot không được đặt webhook (`getUpdates` báo 409 nếu có). Mỗi người dùng vào
menu tài khoản → **Liên kết Telegram**, nhắn riêng `/link <mã>` cho bot; chỉ người đã liên kết mới bấm được nút.

Incident (L3): nút `🚨 Incident` dưới tin gốc nhóm (có bước xác nhận), nút `🙋 Tham gia` trên tin riêng mời hỗ trợ, lệnh
`/update [investigating|identified|monitoring|resolved] nội dung` trong group (reply vào tin gốc Incident; không reply thì
dùng Incident đang mở duy nhất của chat). Bot ở privacy mode vẫn nhận lệnh và reply vào tin của bot.

## Destination Email / Webhook / MS Teams

Tạo trên web (Destinations, chọn loại), gắn vào Route như Destination Telegram. Gửi khi nhóm mở / mở lại, tăng mức,
resolve (chỉ Destination đã từng được báo); worker nền thử lại lỗi tạm (mạng, 5xx, 429, SMTP 4xx) tối đa 6 lần, lỗi cấu hình
(4xx, SMTP 5xx) đánh dấu `failed` ngay. Không có tin sống, nút bấm, tóm tắt bão hay tin Incident (chỉ Telegram).
- Webhook: POST JSON v1 (hoặc body tự soạn, xem dưới), ký `X-AA-Signature: sha256=HMAC(secret, X-AA-Timestamp + "." + body)` khi có secret.
- MS Teams: trong channel Teams chọn Workflows → mẫu "Post to a channel when a webhook request is received", chép URL
  HTTP POST vào Destination. Backend POST Adaptive Card 1.4 (tiêu đề theo mức, các trường của nhóm, nút mở web khi có
  `PublicUrl`). Ai có URL là post được vào channel: URL được mã hoá, không trả ra API — cần `Channels__Secret`.
Thiết kế: [design/plans/destination-kinds.md](../design/plans/destination-kinds.md).

| Biến | Mặc định | Ghi chú |
|---|---|---|
| `Channels__Secret` | rỗng | ≥ 32 ký tự, chỉ đặt qua env / Secret. Khoá mã hoá secret webhook và URL Teams; đổi giá trị thì không giải mã được giá trị đã lưu |
| `Smtp__Host`, `Smtp__Port` | rỗng, `587` | Không đặt `Smtp__Host` thì Destination email báo lỗi khi gửi (loại khác vẫn chạy) |
| `Smtp__Username`, `Smtp__Password` | rỗng | Mật khẩu chỉ đặt qua env / Secret |
| `Smtp__From` | | Bắt buộc khi có `Smtp__Host`, ví dụ `Alert Aggregation <alert@example.com>` |
| `Smtp__Tls` | `starttls` | `starttls` / `tls` / `none` (chỉ dev) |
| `PublicUrl` | rỗng | Gốc URL web để dựng link `/dashboard/alerts/{id}` trong thư và payload; thiếu thì bỏ link |
| `Channels__RatePerMinute` | `30` | Số lần gửi tối đa mỗi Destination (loại gửi theo sự kiện) mỗi phút (mỗi replica); vượt thì chờ, không tính là lỗi |
| `Channels__AllowHttp` | `false` | Cho phép URL webhook / Teams `http://` (chỉ dev) |

### Mẫu email riêng cho từng Destination

Trong form Destination loại Email, **Mẫu thư** chọn Mặc định, OM, AM, Quản lý hoặc Tự soạn, rồi sửa tiêu đề (tối đa 200 ký tự) và nội dung
(tối đa 5000 ký tự). Muốn mỗi bên nhận một kiểu thư: tạo mỗi bên một Destination rồi gắn tất cả vào Route (tối đa 5).

Mẫu là chữ thuần, biến viết `{{ten_bien}}`; không có điều kiện, vòng lặp hay HTML. Sai tên biến hoặc thiếu `}}` thì API trả 400.

| Biến | Giá trị |
|---|---|
| `number`, `title` | Số và tên nhóm |
| `event` | mở / tăng mức / đã xử lý / tin thử |
| `event_code`, `status_code` | Mã cho máy đọc: `opened` / `severity_raised` / `resolved` / `test`; `firing` / `acknowledged` / `snoozed` / `resolved` |
| `label.<tên>` | Giá trị của label đó trong các alert của nhóm, gồm Static label của Integration; nhiều giá trị khác nhau thì nối bằng dấu phẩy |
| `severity`, `status` | Mức (chữ hoa); đang xảy ra / đang xử lý / tạm hoãn / đã xử lý |
| `route`, `owner`, `firing_count` | Route, người nhận xử lý, số alert đang firing |
| `integrations`, `clusters`, `namespaces` | Các giá trị khác nhau trong nhóm. Cluster lấy từ label `ocp_cluster`, không có thì `cluster` |
| `started_at`, `resolved_at`, `duration` | Lúc tạo nhóm, lúc xử lý xong (giờ VN), thời lượng. Nhóm mở lại tính từ lần tạo đầu tiên |
| `summary` | Annotation `summary` của alert đầu tiên có trường này |
| `alerts` | Tối đa 20 alert: tên, instance, namespace, summary, giờ bắt đầu. Nhóm còn mở chỉ liệt kê alert đang firing |
| `url` | Link tới nhóm, cần `PublicUrl` |

Không có giá trị thì hiện `—`. **Gửi thử** dùng mẫu đã lưu với dữ liệu mẫu, tiêu đề có `[Tin thử]`. Mẫu trong DB bị hỏng thì gửi bằng mẫu mặc
định và ghi log cảnh báo.

**Tiêu đề theo từng hệ thống:** đặt Static label cho mỗi Integration, vd. `system=Core Banking`, rồi dùng chung một tiêu đề
`[{{label.system}}] {{title}} - {{event}}`. Static label chỉ gắn vào alert nhận sau khi đặt.
Thêm label đó vào **Group key** của Route (vd. `alertname, system`): Route chỉ gom theo `alertname` thì hai hệ thống cùng tên alert nằm
chung một nhóm, chỉ có một tin và biến hiện cả hai giá trị.

### Body riêng cho từng Destination Webhook

Body mặc định:

```json
{
  "version": 1,
  "event": "opened",
  "occurredAt": "2026-12-29T05:10:00+00:00",
  "group": {
    "number": 128, "title": "DiskFull", "status": "firing", "severity": "critical", "route": "Production",
    "owner": null, "firingCount": 2, "url": "https://<PublicUrl>/dashboard/alerts/<id>"
  }
}
```

Chọn **Mẫu body → Tự soạn** để đổi, vd.:

```json
{
  "event": "{{event_code}}",
  "title": "[{{label.system}}] {{title}} - {{event}}",
  "severity": "{{severity}}",
  "description": "{{summary}}\n{{alerts}}",
  "link": "{{url}}"
}
```

- Body là object hoặc mảng JSON, tối đa 10000 ký tự. Biến (cùng bảng ở trên) chỉ đặt trong chuỗi, không đặt trong tên trường; mọi biến
  ra dạng chuỗi, kể cả số.
- Trường chỉ gồm một biến không có giá trị thì là `""`; biến nằm giữa chữ khác thì hiện `—`.
- **Gửi thử** gửi dữ liệu mẫu tới URL thật, với `event` = `tin thử`, `event_code` = `test`. Body không có hai biến này thì bên nhận không phân
  biệt được tin thử.

## Silence sync (L2 giai đoạn 3)

Integration có Alertmanager URL thì tạo / gỡ silence được từ web; backend đồng bộ silence 60 s/lần (một replica).
Alertmanager cần xác thực: chọn `bearer` + tên khoá trên web, đặt token ở biến `Alertmanager__Tokens__<khoá>` (Secret)
rồi khởi động lại pod. Token không lưu DB, không log, không trả ra API. Thiết kế: [design/L2.md](../design/L2.md).

## Cấu hình Alertmanager

```yaml
receivers:
  - name: alert-aggregation
    webhook_configs:
      - url: https://<alert-api>/api/webhook/alertmanager
        send_resolved: true
        http_config:
          authorization:
            credentials: <token của nguồn>
```

## Heartbeat

Gửi alert `Watchdog` (luôn firing) tới cùng receiver, `repeat_interval: 1m`. Không nhận Watchdog trong 5 phút → Integration báo "mất heartbeat". Watchdog không được lưu thành alert.

### Tắt theo dõi cho một Integration

Nguồn không gửi `Watchdog`, hoặc đã có cách giám sát khác: tắt **Theo dõi heartbeat** trong form Sửa Integration. Integration vẫn nhận
alert và gửi tin như thường, chỉ khác:

- Không tạo `HeartbeatLost`; cái đang firing tự resolve sau tối đa khoảng 30 giây.
- Web hiện "Không theo dõi". Không còn dòng trong `alert_api_integration_heartbeat_age_seconds`, nên Checkmk và dead man's switch thôi
  theo dõi. Nếu `INTEGRATIONS` của dead man's switch chỉ khớp Integration này thì sửa file env trước khi tắt.
- Bật lại khi nguồn đã ngừng gửi quá 5 phút thì có `HeartbeatLost` ngay.

### Nguồn không phải Alertmanager (script, `curl`)

App không phân biệt ai gửi: alert tên đúng `Watchdog`, `status` là `firing`, dùng token của Integration nào thì tính heartbeat cho
Integration đó. Nguồn tự viết muốn được theo dõi thì gửi thêm tin này đều đặn, dưới 5 phút một lần (nên mỗi phút):

```bash
#!/usr/bin/env bash
TOKEN=$(cat /etc/aa-token)   # file quyền 600, chứa token của Integration
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
curl -fsS --max-time 10 http://<backend>/api/webhook/alertmanager \
  -H @- -H 'Content-Type: application/json' \
  -d '{"status":"firing","alerts":[{"status":"firing","labels":{"alertname":"Watchdog"},"startsAt":"'"$now"'"}]}' \
  <<<"Authorization: Bearer $TOKEN"
```

- Token đi qua stdin (`-H @-`, cần curl ≥ 7.55) nên không lộ trong `ps`. Không gửi `groupKey`, để tin này không ảnh hưởng alert khác.
- Script giám sát chạy định kỳ dưới 5 phút: đặt lệnh gửi ở **cuối** chính script đó, chỉ gửi khi đã kiểm xong. Script hỏng thì heartbeat
  cũng dừng. Đặt ở cron riêng thì heartbeat chỉ chứng minh máy nguồn, mạng và token còn tốt.
- Nguồn chỉ gửi khi có sự kiện: không cần gửi `Watchdog`. Integration chưa từng gửi `Watchdog` hiện "Chưa có heartbeat", không bị báo
  `HeartbeatLost`, không có trong `/metrics`, nên Checkmk và dead man's switch cũng không theo dõi.
- Đã gửi một lần thì phải gửi đều: dừng quá 5 phút là có `HeartbeatLost`. Muốn ngừng hẳn thì tắt theo dõi heartbeat như trên.

## Giám sát chính Alert Aggregation

- Trong cluster: Prometheus scrape `/metrics`, rule ở `deploy/k8s/monitoring.yaml` (tồn snapshot > 2 phút, snapshot lỗi, tin
  Telegram bị chặn, vòng worker / dispatch không chạy > 5 phút). Cảnh báo đi đường thường qua Alertmanager → Alert Aggregation.
- Ngoài cluster: dead man's switch `deploy/watchdog/` đọc `/metrics` mỗi phút và báo thẳng Telegram khi API, vòng lặp hoặc
  heartbeat chết.
- Counter (`*_total`) và mốc vòng lặp tính theo từng tiến trình; số đọc từ DB giống nhau ở mọi replica (rule dùng `max`).

Mất heartbeat thì hệ thống tự tạo alert nội bộ `HeartbeatLost` (critical, label `integration=<tên>` + Static labels), đi qua Route → Alert Group → Telegram như alert thường; Watchdog có lại (hoặc Integration bị tắt) thì alert tự resolve. Integration chưa từng gửi Watchdog không bị báo. 5 phút đầu sau khi backend khởi động chỉ resolve, không tạo mới.

## Kiểm thử

`cargo test` chạy unit test (parse payload, matcher, định tuyến). Luồng end-to-end cần Postgres thật.
