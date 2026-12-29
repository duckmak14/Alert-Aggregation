#!/usr/bin/env bash
# Checkmk local check: heartbeat từng Integration của Alert Aggregation.
# Mỗi Integration là một service riêng: "AA Heartbeat <tên>".
URL="${AA_METRICS_URL:-http://172.16.66.98:30500/metrics}"
WARN=300   # giây
CRIT=600   # giây
# Tên các Integration ở lần đọc thành công gần nhất: app chết thì vẫn in đủ service, để Checkmk không gỡ nhầm.
CACHE="${MK_VARDIR:-/var/lib/check_mk_agent}/aa_heartbeat.names"

if ! body=$(curl -fsS --max-time 10 "$URL" 2>&1); then
  echo "2 \"AA Metrics\" - Không đọc được $URL: ${body//$'\n'/ }"
  [[ -r "$CACHE" ]] && while read -r name; do
    echo "3 \"AA Heartbeat $name\" - Không có dữ liệu vì không đọc được /metrics"
  done <"$CACHE"
  exit 0
fi
echo "0 \"AA Metrics\" - Đọc được /metrics"

names=""
while read -r age name; do
  name=${name//[\\\"]/}   # dấu " và \ trong tên làm hỏng cú pháp local check
  names+="$name"$'\n'
  state=0
  ((age > WARN)) && state=1
  ((age > CRIT)) && state=2
  echo "$state \"AA Heartbeat $name\" age=$age;$WARN;$CRIT Heartbeat gần nhất cách đây $age giây"
done < <(sed -nE 's/^alert_api_integration_heartbeat_age_seconds\{integration="(.*)"\} (-?[0-9]+)$/\2 \1/p' <<<"$body")
printf '%s' "$names" >"$CACHE.tmp" && mv "$CACHE.tmp" "$CACHE"
