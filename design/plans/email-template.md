# Plan — Mẫu email sửa được trên giao diện cho từng Destination

Nhánh code: `feat/email-template`. Mức **Vừa**: không migration, không đổi định tuyến / vòng đời / quyền.
Đã duyệt 29/12/2026, dùng mặc định cho mọi câu hỏi ở mục 9.

> **Cập nhật 29/12/2026:** bỏ ba mẫu có sẵn OM, AM, Quản lý theo yêu cầu; ô Mẫu thư chỉ còn **Mặc định** và **Tự soạn**.
> Destination đã lưu chữ của các mẫu cũ vẫn giữ nguyên, hiện là Tự soạn. Nhãn loại `email` trên giao diện đổi thành **Mail**.

## 1. Mục tiêu và phạm vi

Tiêu đề và nội dung email đang viết cứng trong `backend/src/channels/send.rs` (`build`), nên OM, AM, Quản lý nhận cùng một thư.
Admin cần sửa được tiêu đề và nội dung của **từng Destination Email** ngay trên web.

Cách dùng: tạo mỗi bên một Destination Email (người nhận, mức tối thiểu, mẫu thư riêng), rồi gắn các Destination đó vào Route.

Ngoài phạm vi: Telegram, Webhook, MS Teams; soạn HTML / logo / màu; mẫu khác nhau cho từng người trong cùng Destination; thư viện mẫu
dùng chung; đổi thời điểm gửi (vẫn là mở, tăng mức, đã xử lý).

## 2. Giao diện (form Thêm / Sửa Destination, chỉ khi Loại = Email)

- **Mẫu thư**: `Mặc định` | `OM (kỹ thuật)` | `AM` | `Quản lý` | `Tự soạn`. Chọn mẫu có sẵn thì điền chữ của mẫu vào hai ô dưới để sửa
  tiếp. Đang có chữ tự sửa thì hỏi trước khi ghi đè.
- **Tiêu đề**: một dòng, tối đa 200 ký tự.
- **Nội dung**: nhiều dòng, tối đa 5000 ký tự.
- **Chèn biến**: danh sách nút, bấm thì chèn vào vị trí con trỏ.
- **Xem trước**: dựng tiêu đề và nội dung bằng dữ liệu mẫu, chọn được sự kiện (mở / tăng mức / đã xử lý).
- Chọn `Mặc định` thì ẩn hai ô, thư giữ đúng như hiện nay.
- Nút **Gửi thử** sẵn có trên bảng dùng mẫu đã lưu.

## 3. Biến

Cú pháp `{{ten_bien}}`. Chỉ thay chữ, không có điều kiện hay vòng lặp.

| Biến | Giá trị |
|---|---|
| `number`, `title` | số và tên nhóm |
| `event` | mở / tăng mức / đã xử lý |
| `severity`, `status` | mức (chữ hoa); trạng thái bằng tiếng Việt |
| `route`, `owner` | tên Route; người nhận xử lý hoặc "chưa ai nhận" |
| `firing_count` | số alert đang firing |
| `integrations`, `clusters`, `namespaces` | các giá trị khác nhau trong nhóm, cách nhau dấu phẩy |
| `started_at`, `resolved_at`, `duration` | giờ Việt Nam; thời lượng từ lúc mở tới lúc xử lý xong hoặc tới lúc gửi |
| `summary` | annotation `summary` của alert đầu tiên có trường này |
| `alerts` | khối nhiều dòng, mỗi alert: tên, instance, namespace, summary, giờ bắt đầu; tối đa 20 alert, còn lại ghi "và N alert khác" |
| `url` | link tới nhóm (cần `PublicUrl`) |

Không có giá trị thì hiện `—`.

## 4. Mẫu có sẵn (bản nháp, sửa theo Q1)

**OM (kỹ thuật)** — `[{{severity}}] #{{number}} {{title}} - {{event}}`
```
{{title}} ({{severity}}) - {{event}}
Nguồn: {{integrations}} / Cluster: {{clusters}} / Namespace: {{namespaces}}
Bắt đầu: {{started_at}}
Alert đang firing: {{firing_count}}

{{alerts}}

Người xử lý: {{owner}}
Chi tiết: {{url}}
```

**AM** — `[{{event}}] Sự cố {{title}} trên {{clusters}}`
```
Hệ thống ảnh hưởng: {{clusters}}
Vấn đề: {{summary}}
Mức độ: {{severity}}
Trạng thái: {{status}}
Bắt đầu: {{started_at}}
Người xử lý: {{owner}}

Chi tiết: {{url}}
```

**Quản lý** — `{{title}}: {{status}}`
```
Sự cố: {{title}}
Mức độ: {{severity}}
Trạng thái: {{status}}
Thời gian: {{started_at}} (kéo dài {{duration}})
Người phụ trách: {{owner}}
```

## 5. Dữ liệu và API — không migration

Lưu trong cột JSONB `destinations.config` sẵn có:

```json
{ "to": ["om@example.com"], "template": { "subject": "...", "body": "..." } }
```

- Không có `template` = mẫu mặc định. Mọi Destination đang có giữ nguyên thư hiện tại.
- PATCH: `config` không có khoá `template` thì **giữ mẫu cũ**; `template: null` thì về mặc định. Frontend bản cũ chỉ gửi `{ to }` nên
  không làm mất mẫu.
- `POST /api/destinations/email-preview` (Admin): `{ subject, body, event }` → `{ subject, text, html }`, dữ liệu mẫu cố định, không gửi
  thư. Dùng chung hàm dựng với lúc gửi thật, nên xem trước đúng với thư nhận được.
- Lỗi 400 khi: biến không tồn tại (nêu tên biến), `{{` không đóng, tiêu đề hoặc nội dung rỗng, quá dài.
- Audit log vẫn chỉ ghi "đã đổi cấu hình" như hiện nay, vì `config` chứa địa chỉ email.

## 6. An toàn

- Mẫu và giá trị đều là chữ thuần. App tự dựng bản HTML: escape toàn bộ, đổi xuống dòng thành `<br>`, chỉ `{{url}}` thành link. Không
  chèn được HTML / script qua mẫu hoặc qua nội dung alert.
- Thay biến **một lượt**: giá trị alert có chứa `{{...}}` không bị thay tiếp.
- Tiêu đề bỏ mọi ký tự xuống dòng (tên alert từ bên ngoài không chèn được header thư) và cắt ở 200 ký tự sau khi thay biến.
- Mẫu lưu trong DB mà hỏng (sửa tay) thì gửi bằng mẫu mặc định và ghi log cảnh báo: **không để mất cảnh báo vì lỗi mẫu**.
- Label alert có thể chứa thông tin nội bộ. Biến `alerts` chỉ gồm các trường ở mục 3, không in toàn bộ label.

## 7. Các bước

1. `backend/src/channels/template.rs` (mới, hàm thuần): kiểm mẫu, thay biến, dựng text + HTML; unit test. Không thêm dependency.
2. `channels/send.rs`, `dispatch.rs`: đọc thêm dữ liệu nhóm và alert **chỉ khi** Destination là email có mẫu riêng; đọc ngoài
   `groups::lock` như hiện nay.
3. `routes/destinations.rs`: kiểm và lưu `template`, API xem trước, Gửi thử dùng mẫu.
4. Frontend: `types/alerting.ts`, `endpoints`, `api/alerting.ts`, phần mẫu thư tách thành component riêng trong `sections/destination/`.
   Chữ của các mẫu có sẵn để ở frontend.
5. Tài liệu: `design/L1.md` (bảng API), `backend/README.md` (danh sách biến).

## 8. Kiểm

- Backend: `cargo fmt --check`, `clippy`, `cargo test`. Ca test: biến sai, `{{` không đóng, giá trị chứa HTML, giá trị chứa `{{}}`, tên
  alert có xuống dòng, hơn 20 alert, giá trị trống.
- Frontend: `lint`, `tsc`, `test`, `build`; mở form ở khổ rộng và 390 px.
- E2E với Postgres thật và SMTP giả trên máy: ba Destination ba mẫu cùng một Route → một alert tạo ba thư khác nhau đúng người nhận; đã
  xử lý thì có thư thứ hai; Destination cũ không có mẫu nhận thư y như trước; PATCH `{ to }` không làm mất mẫu.
- Chưa thử được: SMTP thật, hiển thị trên Outlook / Gmail thật.

## 9. Câu hỏi (trả lời "Duyệt, dùng mặc định" để lấy hết mặc định)

1. **Q1 — Nội dung mẫu OM / AM / Quản lý:** dùng bản nháp ở mục 4, sửa tiếp trên web sau (mặc định), hay anh gửi mẫu thư đang dùng?
2. **Q2 — Nội dung thư:** chữ thuần có xuống dòng và link (mặc định), hay cần HTML (bảng, màu, logo)? HTML cần thêm bước lọc thẻ và tốn
   công hơn đáng kể.
3. **Q3 — Mẫu theo sự kiện:** một mẫu cho cả ba sự kiện, phân biệt bằng `{{event}}` và `{{status}}` (mặc định), hay mẫu riêng cho thư "đã
   xử lý"?
4. **Q4 — Nơi lưu mẫu:** riêng trong từng Destination (mặc định), hay thư viện mẫu dùng chung cho nhiều Destination? Thư viện cần bảng mới
   và migration.
