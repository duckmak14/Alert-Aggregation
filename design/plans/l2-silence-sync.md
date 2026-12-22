# Plan — L2 giai đoạn 3: Silence sync

Thiết kế: [`../L2.md`](../L2.md). Trạng thái: **đã duyệt 21/12/2026 (dùng mặc định), code xong**. Mức **Lớn**: có migration, đổi quy tắc xử lý snapshot
(bằng chứng vắng mặt) và vòng đời nhóm, lưu thông tin xác thực gọi ra ngoài.

## Mục tiêu

Từ app (web) tạo / gỡ **silence trên Alertmanager** cho một Alert Group, để Alertmanager thôi gửi alert đó trong lúc
xử lý. Thấy được các silence đang có trên từng Alertmanager (kể cả silence tạo ngoài app). Hiện app chỉ *nhận* webhook;
giai đoạn này là lần đầu backend *gọi* Alertmanager.

Không làm: nút Silence trong Telegram, sửa silence (chỉ tạo / gỡ), silence theo matcher tự gõ không gắn với nhóm,
Alertmanager cluster nhiều peer (gọi một địa chỉ, AM tự đồng bộ peer).

## Vấn đề phải xử lý trước: silence làm alert "vắng mặt"

Alertmanager **không gửi** alert đang bị silence trong webhook. Quy tắc hiện tại (`L1.md`): alert firing vắng mặt trong
snapshot ≥ 15 phút → resolve lý do `gone`. Nếu không sửa, silence 1 giờ sẽ làm app tự resolve nhóm sau 15 phút, rồi
mở nhóm mới khi hết silence.

Quy tắc mới: alert **khớp một silence đang hiệu lực** (do app tạo hoặc đọc về từ Alertmanager của cùng Integration)
**không dùng làm bằng chứng vắng mặt** — giống snapshot bị cắt. Hết silence mà alert vẫn vắng thì tính lại từ đầu
(15 phút). Bảng quy tắc trong `L1.md` thêm một dòng.

## Mô hình

- **Integration** thêm `alertmanager_url` (không bắt buộc) — địa chỉ API Alertmanager mà backend gọi được, ví dụ
  `http://172.16.66.99:9093`. Để trống = Integration đó không có Silence.
- **Xác thực khi gọi Alertmanager**: `none` hoặc `bearer`. Token bearer **không lưu trong DB**: đọc từ cấu hình
  `Alertmanager__Tokens__<tên-khoá>` (k8s Secret), Integration chỉ lưu `<tên-khoá>`. Không log, không trả ra API.
- **Silence của nhóm**: bấm Silence trên nhóm → với **mỗi Integration** có alert firing trong nhóm, tạo một silence:
  - matcher `=` cho từng label trong Group key của nhóm, **bỏ các label tĩnh** của Integration (`static_labels`, vốn
    không có trên Alertmanager); luôn thêm `alertname` nếu Group key không có; Group key rỗng sau khi bỏ → từ chối.
  - thời hạn 1 giờ / 4 giờ / 24 giờ / tự nhập, tối đa 7 ngày; `createdBy` = tên người bấm; `comment` =
    `Alert Aggregation #<số nhóm>: <ghi chú>`.
  - Nhóm chuyển **Snoozed tới lúc silence hết hạn** (dùng lại Snooze: escalation, Reminder dừng như Snooze). Timeline
    `silenced` (loud) kèm id silence.
- **Gỡ silence** (Unsilence / Unsnooze nhóm đang có silence của app): expire các silence đó trên Alertmanager rồi nhóm
  về Firing như Unsnooze.
- **Đồng bộ** (mỗi 60 s, một replica làm — khoá advisory riêng, không phải `groups::lock`): đọc
  `GET /api/v2/silences` của từng Integration có URL, lưu vào bảng `am_silences` (cả silence tạo ngoài app). Silence
  của app bị expire từ ngoài (UI Alertmanager) → nhóm đang Snoozed vì nó được Unsnooze (dưới `groups::lock`).

## Thứ tự gọi mạng và khoá

Không gọi mạng khi đang giữ `groups::lock` (bất biến 2): tạo silence trên Alertmanager **trước**, rồi mở transaction,
`groups::lock`, ghi nhóm + `am_silences` + timeline. Ghi DB lỗi sau khi Alertmanager đã nhận → expire silence vừa tạo
(cố gắng một lần, log nếu lỗi). Một Integration tạo lỗi → expire các silence đã tạo cho các Integration khác của cùng
lần bấm, trả lỗi, nhóm không đổi.

## Dữ liệu (migration `20261225000000_silence_sync.sql`, chỉ thêm bảng / cột)

| Bảng / cột | Nội dung |
|---|---|
| `integrations.alertmanager_url`, `alertmanager_auth` (`none`/`bearer`), `alertmanager_token_key` | Cách gọi Alertmanager; NULL = không có Silence |
| `integrations.silence_sync_at`, `silence_sync_error` | Lần đồng bộ gần nhất, lỗi gần nhất (hiện trên web) |
| `am_silences` | `integration_id`, `silence_id` (id của AM), `matchers` JSONB, `starts_at`, `ends_at`, `state`, `created_by`, `comment`, `alert_group_id` (NULL = tạo ngoài app), `created_by_user_id`, `synced_at`; khoá (`integration_id`, `silence_id`) |

## API

| Method | Đường dẫn | Quyền | Ghi chú |
|---|---|---|---|
| POST | `/api/alert-groups/{id}/silence` | đăng nhập | `{ minutes \| until, comment? }`; 502 kèm thông báo khi Alertmanager lỗi; 400 khi Integration chưa có URL |
| POST | `/api/alert-groups/{id}/unsilence` | đăng nhập | Expire silence của app cho nhóm, nhóm về Firing |
| GET | `/api/silences?integrationId=&state=active` | đăng nhập | Silence đã đồng bộ, kèm nhóm (nếu do app tạo) |
| DELETE | `/api/silences/{integrationId}/{silenceId}` | Admin | Expire một silence bất kỳ (cả silence tạo ngoài app) |
| POST | `/api/integrations/{id}/test-alertmanager` | Admin | Gọi `GET /api/v2/status`, trả phiên bản / lỗi |
| PATCH `/api/integrations/{id}` | | Admin | thêm `alertmanagerUrl`, `alertmanagerAuth`, `alertmanagerTokenKey` |
| GET `/api/alert-groups/{id}` | | | thêm `silences` (silence đang hiệu lực của nhóm) |

Audit log: `silence.create`, `silence.expire`, `integration.update` ghi thêm các trường Alertmanager.
Metrics: `alert_api_silences_active{integration}`, `alert_api_silence_sync_age_seconds{integration}`.

## Web

- Chi tiết nhóm: nút **Silence ▾** (1 giờ / 4 giờ / 24 giờ / tuỳ chọn, ô ghi chú) cạnh Snooze; xem trước matcher sẽ
  tạo; khi đang có silence: danh sách silence (Integration, hết hạn, người tạo) + nút Gỡ silence.
- Form Integration: Alertmanager URL, Xác thực (Không / Bearer + tên khoá), nút Thử kết nối; bảng Integrations hiện
  trạng thái đồng bộ.
- Màn mới **Silences** (`/dashboard/silences`, nhóm Cảnh báo): silence đang hiệu lực của mọi Alertmanager, lọc theo
  Integration, nhãn "tạo từ app #N" / "tạo ngoài app"; Admin expire được.

## Kiểm

- `cargo test`: dựng matcher từ Group key (bỏ label tĩnh, thêm alertname, rỗng → lỗi); alert khớp silence không bị
  tính vắng mặt; parse phản hồi `GET /api/v2/silences`.
- Alertmanager thật trên .99 (đã có, `amtool` để đối chiếu) + Postgres thật (DB thử): tạo silence từ web → thấy trên
  AM; Alertmanager thôi gửi → nhóm **không** bị resolve `gone` sau 15 phút; gỡ silence → AM gửi lại, nhóm Firing;
  expire từ UI AM → app Unsnooze; AM không gọi được → 502, nhóm không đổi.
- Frontend: `tsc`, `lint`, `vitest`, mở màn ở 1280 / 375 px.

## Câu hỏi (có mặc định)

1. Token gọi Alertmanager để ở cấu hình / k8s Secret (`Alertmanager__Tokens__<khoá>`), DB chỉ lưu tên khoá — không
   thêm thư viện mã hoá, thêm Alertmanager có token thì phải sửa Secret và khởi động lại pod? **Mặc định: có.**
2. Silence nhóm = Snooze nhóm tới lúc silence hết hạn (dùng lại trạng thái Snoozed, không thêm trạng thái mới)?
   **Mặc định: có.**
3. Matcher lấy từ Group key của nhóm (bỏ label tĩnh, thêm `alertname`), không cho người dùng tự sửa matcher ở giai
   đoạn này? **Mặc định: có.**
4. Mọi người dùng đăng nhập được Silence / gỡ silence của nhóm (như Snooze); chỉ Admin expire silence tạo ngoài app
   và cấu hình URL? **Mặc định: có.**
5. Thời hạn silence tối đa 7 ngày? **Mặc định: 7 ngày.**
6. Đồng bộ 60 s / lần, chỉ một replica chạy? **Mặc định: có.**
7. Chưa làm nút Silence trong Telegram (Snooze trong Telegram vẫn chỉ trong app)? **Mặc định: chưa làm.**
8. Alertmanager trên OpenShift (cần token ServiceAccount, route qua oauth-proxy) để lúc có cụm thật mới cấu hình; giai
   đoạn này kiểm với Alertmanager .99 (không xác thực)? **Mặc định: có.**
