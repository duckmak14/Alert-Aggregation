# Checkmk: giám sát heartbeat từng Integration

[`aa_heartbeat.sh`](aa_heartbeat.sh) là một **local check** của Checkmk agent. Nó đọc `/metrics` của `alert-api` và in mỗi
Integration thành một service riêng, dựa trên `alert_api_integration_heartbeat_age_seconds`. Script không kiểm vòng `worker` /
`dispatch`: phần đó do dead man's switch [`../watchdog/`](../watchdog/README.md) lo.

| Service | OK | WARN | CRIT | UNKNOWN |
|---|---|---|---|---|
| `AA Metrics` | đọc được `/metrics` | | không đọc được trong 10 s | |
| `AA Heartbeat <tên>` | ≤ 300 s | > 300 s | > 600 s | không đọc được `/metrics` |

## Cài (root, **một** máy Linux ngoài cluster có Checkmk agent, `bash`, `curl`)

```bash
install -m 755 deploy/checkmk/aa_heartbeat.sh /usr/lib/check_mk_agent/local/aa_heartbeat
/usr/lib/check_mk_agent/local/aa_heartbeat    # chạy tay: phải thấy AA Metrics và từng Integration
```

- Cài nhiều máy sẽ bị cảnh báo trùng. Địa chỉ app và ngưỡng sửa ở đầu script.
- Tên Integration ở lần đọc thành công gần nhất lưu trong `/var/lib/check_mk_agent/aa_heartbeat.names`. Nhờ đó khi app chết, script
  vẫn in đủ service (UNKNOWN) và discovery không gỡ nhầm.

## Cấu hình trong Checkmk

1. Chạy service discovery cho host đó, nhận các service `AA ...`, rồi Activate changes.
2. Để tự thêm / gỡ service: tạo rule **Periodic service discovery** cho host, bật thêm service mới, xoá service đã biến mất và tự
   activate changes. Tự activate có thể kích hoạt luôn thay đổi khác đang chờ.
3. Gửi thông báo **thẳng** tới người trực, không qua Alert Aggregation. Nên gửi khi CRIT và UNKNOWN; ở mốc 5 phút app đã tự tạo
   `HeartbeatLost`.

## Khi Integration thay đổi

| Việc | Trong `/metrics` | Checkmk (khi đã bật rule ở trên) |
|---|---|---|
| Nguồn ngừng gửi `Watchdog` | còn, số giây tăng | WARN rồi CRIT, không bị gỡ |
| Thêm Integration | có sau lần `Watchdog` đầu tiên | tự thêm |
| Xoá / tắt Integration, tắt theo dõi heartbeat | mất | UNKNOWN tới lần discovery kế tiếp, rồi tự gỡ |
| Đổi tên | mất tên cũ, có tên mới | gỡ service cũ, thêm service mới (mất lịch sử) |

Integration chưa từng gửi `Watchdog` không có trong `/metrics`, nên Checkmk không thấy. Sau khi thêm Integration, kiểm service của nó
đã xuất hiện. Nguồn không phải Alertmanager (script, `curl`): xem mục Heartbeat trong
[`backend/README.md`](../../backend/README.md).
