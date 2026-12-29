# Dead man's switch cho Alert Aggregation

Script chạy trên một máy **ngoài** cluster k8s, mỗi phút một lần (systemd timer). Nó đọc `/metrics` của `alert-api` qua
NodePort rồi báo thẳng Telegram qua Bot API, không đi qua cluster. Nhờ vậy cảnh báo vẫn tới được cả khi cluster, Prometheus /
Alertmanager hoặc chính Alert Aggregation đã chết.

| Lỗi khi | Phát hiện cái gì chết |
|---|---|
| `/metrics` không trả lời trong 10 s | cluster, node, pod `alert-api`, mạng, hoặc DB (handler đọc DB) |
| vòng `worker` / `dispatch` không chạy quá `LOOP_MAX_AGE` (300 s) | worker không xử lý snapshot / không gửi tin Telegram |
| heartbeat Integration khớp `INTEGRATIONS` cũ quá `HEARTBEAT_MAX_AGE` (600 s) | Prometheus / Alertmanager, hoặc webhook sang `alert-api` |

Lỗi `FAIL_THRESHOLD` (3) lần liên tiếp thì gửi "🔴 … không hoạt động". Còn lỗi thì nhắc lại mỗi `REPEAT_SECONDS` (1800 s).
Hết lỗi thì gửi "✅ … đã hoạt động lại". Gửi Telegram lỗi thì giữ trạng thái và thử lại ở lần chạy sau.

Phần lỗi "còn sống nhưng hỏng" (tồn snapshot, snapshot lỗi, tin bị chặn) do Prometheus trong cluster báo qua đường thường: xem
`deploy/k8s/monitoring.yaml`.

## Cài (root, máy ngoài cluster có `bash`, `curl`, `awk`, systemd)

```bash
install -m 755 deploy/watchdog/aa-watchdog.sh /usr/local/bin/aa-watchdog.sh
install -m 644 deploy/watchdog/aa-watchdog.service deploy/watchdog/aa-watchdog.timer /etc/systemd/system/
install -m 600 deploy/watchdog/aa-watchdog.env.example /etc/aa-watchdog.env
vi /etc/aa-watchdog.env          # điền AA_URL, TELEGRAM_BOT_TOKEN, TELEGRAM_CHAT_ID; nên đặt INTEGRATIONS
/usr/local/bin/aa-watchdog.sh    # chạy tay một lần: phải in "OK"
systemctl daemon-reload && systemctl enable --now aa-watchdog.timer
```

- `INTEGRATIONS`: regex tên Integration (so với **cả** tên). Mặc định `.*` là mọi Integration đang bật đã từng có
  heartbeat. Integration ngừng gửi Watchdog mà vẫn bật sẽ làm script báo mãi: tắt "Theo dõi heartbeat" của Integration đó trên
  web, hoặc đặt `INTEGRATIONS` chỉ gồm các nguồn cần theo dõi. `INTEGRATIONS` mà không khớp Integration nào đang được theo dõi thì
  script báo lỗi.
- Token chỉ nằm trong `/etc/aa-watchdog.env` (quyền 600). Script đưa token và nội dung tin cho `curl` qua stdin (`-K -`), nên
  không lộ trong `ps`, và không in token ra log.
- Trạng thái ở `/var/lib/aa-watchdog/state`. Xem log: `journalctl -u aa-watchdog -n 20`.
- Thử gửi tin: tạm đặt `AA_URL` tới cổng không có gì rồi chạy tay 3 lần; trả lại `AA_URL` đúng rồi chạy tiếp một lần để nhận tin
  "đã hoạt động lại".
