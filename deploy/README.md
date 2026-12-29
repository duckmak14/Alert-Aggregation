# Triển khai Alert Aggregation lên k8s

Cluster `172.16.66.98` (master `vicmetrics`). Không có ArgoCD / Flux và chưa có registry: image build ngay trên master,
nạp vào containerd, rồi `kubectl apply` bằng tay. Manifest trên `main` là nguồn sự thật.

| File | Nội dung | Truy cập |
|---|---|---|
| `k8s/postgres.yaml` | Namespace `alert-aggregation`, Postgres 16 (StatefulSet, PVC 5Gi) | NodePort `30432` |
| `k8s/backend.yaml` | `alert-api` (Rust) | NodePort `30500`; trong cluster `http://alert-api.alert-aggregation.svc:5000` |
| `k8s/frontend.yaml` | `alert-web` (Next.js), gọi `/api/*` sang `alert-api` | `http://172.16.66.98:30501` |
| `k8s/monitoring.yaml` | ServiceMonitor + PrometheusRule: Prometheus scrape `/metrics` của `alert-api`, báo tồn / lỗi snapshot, tin bị chặn, vòng lặp đứng | cần CRD của kube-prometheus-stack |
| `watchdog/` | Dead man's switch **ngoài** cluster: báo thẳng Telegram khi cluster / `alert-api` / heartbeat chết. Cài: [`watchdog/README.md`](watchdog/README.md) | systemd timer trên máy khác |
| `checkmk/` | Local check cho Checkmk: mỗi Integration một service theo tuổi heartbeat. Cài: [`checkmk/README.md`](checkmk/README.md) | Checkmk agent trên máy ngoài cluster |
| `monitoring/kube-prometheus-stack-values.yaml` | Alertmanager gửi webhook sang `alert-api` | Grafana `30030`, Prometheus `30090`, Alertmanager `30093` |

## 1. Secret (tạo tay, không để trong repo)

```bash
kubectl apply -f deploy/k8s/postgres.yaml   # lần đầu: tạo namespace (pod chờ tới khi có Secret postgres)

PGPASS="$(openssl rand -base64 24 | tr -d '/+=')"
kubectl -n alert-aggregation create secret generic postgres \
  --from-literal=POSTGRES_USER=alert \
  --from-literal=POSTGRES_PASSWORD="$PGPASS" \
  --from-literal=POSTGRES_DB=alert_aggregation

kubectl -n alert-aggregation create secret generic alert-api \
  --from-literal=Jwt__Secret="$(openssl rand -base64 48)" \
  --from-literal=ConnectionStrings__Postgres="postgres://alert:$PGPASS@postgres:5432/alert_aggregation" \
  --from-literal=Telegram__BotToken="<token của bot>" \
  --from-literal=Admin__Email="<email Admin đầu tiên>" \
  --from-literal=Admin__Password="<mật khẩu Admin đầu tiên>"
```

- Thêm khoá vào Secret đã có: `kubectl -n alert-aggregation edit secret alert-api` (giá trị base64), hoặc xoá rồi tạo lại.
- `POSTGRES_PASSWORD` chỉ có tác dụng khi Postgres khởi tạo thư mục dữ liệu lần đầu. **DB đã có dữ liệu** thì đổi mật khẩu
  bằng `ALTER USER`, rồi cập nhật cả hai Secret và restart `alert-api`:
  ```bash
  kubectl -n alert-aggregation exec -it postgres-0 -- psql -U alert -d alert_aggregation -c "ALTER USER alert PASSWORD '<mới>'"
  ```
- Token webhook cho Alertmanager: tạo Integration trên web, rồi xem chú thích đầu `monitoring/kube-prometheus-stack-values.yaml`.

## 2. Build image (trên master)

```bash
git clone https://github.com/duckmak14/Alert-Aggregation && cd Alert-Aggregation   # hoặc git pull trên main
TAG=0.1.0-$(git rev-parse --short HEAD)

docker build -t alert-api:$TAG backend
docker save alert-api:$TAG | ctr -n k8s.io images import --base-name docker.io/library/alert-api -

# BACKEND_URL ghi vào bản build: đổi địa chỉ backend phải build lại frontend.
docker build --build-arg BACKEND_URL=http://alert-api:5000 -t alert-web:$TAG frontend
docker save alert-web:$TAG | ctr -n k8s.io images import --base-name docker.io/library/alert-web -
```

## 3. Apply và đổi image

```bash
kubectl apply -f deploy/k8s/postgres.yaml -f deploy/k8s/backend.yaml -f deploy/k8s/frontend.yaml
kubectl -n alert-aggregation set image deploy/alert-api alert-api=docker.io/library/alert-api:$TAG
kubectl -n alert-aggregation set image deploy/alert-web alert-web=docker.io/library/alert-web:$TAG
kubectl -n alert-aggregation rollout status deploy/alert-api
kubectl -n alert-aggregation rollout status deploy/alert-web
```

- Image trong manifest ghi tag đã build gần nhất. Deploy bản mới thì sửa tag trong manifest cùng lúc (commit lên `main`), để
  manifest luôn cho biết cụm đang chạy bản nào.
- `alert-api` tự chạy migration khi khởi động: xem log trước khi coi là xong
  (`kubectl -n alert-aggregation logs deploy/alert-api`).
- `monitoring.yaml` cần CRD của kube-prometheus-stack: cài stack trước (lệnh ở đầu `monitoring/kube-prometheus-stack-values.yaml`), rồi
  `kubectl apply -f deploy/k8s/monitoring.yaml`.

## 4. Công tắc Telegram (`k8s/backend.yaml`)

| Biến | Giá trị | Ý nghĩa |
|---|---|---|
| `Telegram__Enabled` | `"true"` | Gửi Alert Group sang Telegram (giai đoạn Shadow, chạy song song receiver cũ) |
| `Telegram__Actions` | `"true"` | Nút Ack / Snooze / Resolve trong Telegram; chỉ người đã liên kết tài khoản bấm được |

Destination (chat Telegram) và Route cấu hình trên web, lưu trong DB.

## 5. Email và Webhook (tuỳ chọn)

Kênh gửi ra ngoài được cấu hình trên web (Kênh gửi), lưu trong DB. Bảo mật: secret của Kênh được mã hoá bằng `Channels__Secret`.

| Biến | Ý nghĩa |
|---|---|
| `Channels__Secret` | Bắt buộc từ 32 ký tự, lấy từ Secret (không để trong repo). Đổi giá trị này làm mất khả năng giải mã secret đã lưu |
| `Smtp__Host`, `Smtp__Port` (587), `Smtp__Username`, `Smtp__Password`, `Smtp__From` | Máy chủ SMTP. Không đặt `Smtp__Host` thì kênh Email không gửi được (Webhook vẫn chạy) |
| `Smtp__Tls` | `starttls` (mặc định) / `tls` / `none` (chỉ cho dev) |
| `PublicUrl` | Gốc URL web (ví dụ `https://alert.example.internal`), dùng làm link trong thư và payload |
| `Channels__RatePerMinute` | Mặc định 30 lần gửi / kênh / phút; vượt thì việc chờ, không tính là lỗi |
| `Channels__AllowHttp` | Mặc định `false`: webhook phải dùng `https://` |

`PublicUrl` đã đặt trong `deploy/k8s/backend.yaml` (`http://172.16.66.98:30501`). Các biến còn lại thêm vào Secret
`alert-api` có sẵn (không để trong repo), rồi restart:

```bash
kubectl -n alert-aggregation patch secret alert-api --type merge -p "{\"stringData\":{
  \"Channels__Secret\":\"$(openssl rand -hex 32)\",
  \"Smtp__Host\":\"<máy chủ SMTP>\", \"Smtp__Port\":\"587\", \"Smtp__Tls\":\"starttls\",
  \"Smtp__Username\":\"<tài khoản>\", \"Smtp__Password\":\"<mật khẩu>\", \"Smtp__From\":\"Alert Aggregation <alert@...>\"}}"
kubectl -n alert-aggregation rollout restart deploy/alert-api
```

Chỉ dùng webhook thì chỉ cần `Channels__Secret` (và cũng chỉ khi webhook có secret ký HMAC).

**Egress:** pod `alert-api` cần ra được tới máy chủ SMTP (cổng 587 / 465) và tới các URL webhook. Nếu cluster có NetworkPolicy chặn egress, mở thêm rule này.
