#!/usr/bin/env bash
# Dead man's switch cho Alert Aggregation: chạy trên máy NGOÀI cluster, mỗi phút một lần (systemd timer).
# Đọc /metrics của alert-api qua NodePort; báo thẳng Telegram (Bot API), không đi qua cluster.
#
# Lỗi khi một trong các điều kiện sau đúng:
#   - /metrics không trả lời (cluster, node, pod, mạng hoặc DB chết);
#   - vòng lặp worker / dispatch không chạy quá LOOP_MAX_AGE giây;
#   - heartbeat (Watchdog) của Integration khớp INTEGRATIONS cũ quá HEARTBEAT_MAX_AGE giây
#     (Prometheus / Alertmanager chết hoặc không gửi được webhook).
# Lỗi FAIL_THRESHOLD lần liên tiếp thì báo; còn lỗi thì nhắc lại mỗi REPEAT_SECONDS; hết lỗi thì báo đã có lại.
#
# Cấu hình: file env (mặc định /etc/aa-watchdog.env, quyền 600) hoặc biến môi trường. Không in token ra log.
set -euo pipefail

ENV_FILE="${AA_WATCHDOG_ENV:-/etc/aa-watchdog.env}"
if [[ -r "$ENV_FILE" ]]; then
  # shellcheck disable=SC1090
  source "$ENV_FILE"
fi

: "${AA_URL:?Thiếu AA_URL, ví dụ http://172.16.66.98:30500}"
: "${TELEGRAM_BOT_TOKEN:?Thiếu TELEGRAM_BOT_TOKEN}"
: "${TELEGRAM_CHAT_ID:?Thiếu TELEGRAM_CHAT_ID}"
TELEGRAM_THREAD_ID="${TELEGRAM_THREAD_ID:-}"
TELEGRAM_API_BASE="${TELEGRAM_API_BASE:-https://api.telegram.org}"
INTEGRATIONS="${INTEGRATIONS:-.*}"
HEARTBEAT_MAX_AGE="${HEARTBEAT_MAX_AGE:-600}"
LOOP_MAX_AGE="${LOOP_MAX_AGE:-300}"
FAIL_THRESHOLD="${FAIL_THRESHOLD:-3}"
REPEAT_SECONDS="${REPEAT_SECONDS:-1800}"
STATE_DIR="${STATE_DIR:-/var/lib/aa-watchdog}"
NAME="${WATCHDOG_NAME:-Alert Aggregation}"

STATE_FILE="$STATE_DIR/state"
mkdir -p "$STATE_DIR"

now=$(date +%s)
fails=0 alerting=0 last_notify=0 since=0
if [[ -r "$STATE_FILE" ]]; then
  read -r fails alerting last_notify since <"$STATE_FILE" || true
fi

# --- Kiểm ---------------------------------------------------------------------------------------------------------
problem=""
if ! body=$(curl -fsS --max-time 10 "$AA_URL/metrics" 2>&1); then
  problem="Không đọc được $AA_URL/metrics: ${body:0:200}"
else
  # Từng vòng lặp worker / dispatch đã từng chạy (có trong /metrics) phải còn chạy.
  problem=$(awk -v now="$now" -v max="$LOOP_MAX_AGE" '
    /^alert_api_loop_last_run_timestamp_seconds\{/ {
      match($0, /loop="[^"]*"/); name = substr($0, RSTART + 6, RLENGTH - 7)
      age = now - $NF
      if (age > max) printf "Vòng %s của alert-api không chạy %d giây. ", name, age
    }' <<<"$body")
  # Heartbeat của các Integration khớp INTEGRATIONS (regex, so với tên gốc): lấy cái cũ nhất.
  # Regex đọc qua ENVIRON vì `awk -v` xử lý escape (`\\` → `\`), làm đổi nghĩa regex.
  hb=$(INTEGRATIONS="$INTEGRATIONS" awk '
    BEGIN { pat = "^(" ENVIRON["INTEGRATIONS"] ")$" }
    /^alert_api_integration_heartbeat_age_seconds\{/ {
      match($0, /integration="([^"\\]|\\.)*"/); name = substr($0, RSTART + 13, RLENGTH - 14)
      # Bỏ escape của label Prometheus: \\ \" \n (đặt \\ tạm thành \001 để không đụng hai lần).
      gsub(/\\\\/, "\001", name); gsub(/\\"/, "\"", name); gsub(/\\n/, " ", name); gsub(/\001/, "\\", name)
      if (name ~ pat && ($NF > worst || n == 0)) { worst = $NF; who = name; n++ }
    }
    END { if (n) printf "%d %s", worst, who }' <<<"$body")
  if [[ -n "$hb" ]]; then
    hb_age=${hb%% *}
    hb_name=${hb#* }
    if ((hb_age > HEARTBEAT_MAX_AGE)); then
      problem+="Mất heartbeat của $hb_name ${hb_age} giây (Prometheus / Alertmanager hoặc webhook). "
    fi
  elif [[ "$INTEGRATIONS" != ".*" ]]; then
    problem+="Không thấy heartbeat của Integration khớp \"$INTEGRATIONS\" trong /metrics. "
  fi
fi

# --- Gửi Telegram ---------------------------------------------------------------------------------------------------
# Mọi tham số (kể cả token và nội dung) đi qua file cấu hình curl đọc từ stdin (-K -): không nằm trên dòng lệnh
# (không lộ trong `ps`) và giữ nguyên byte UTF-8.
cfg_quote() {
  local s=${1//\\/\\\\}
  s=${s//\"/\\\"}
  s=${s//$'\n'/\\n}
  printf '"%s"' "$s"
}
send() {
  {
    printf 'url = %s\n' "$(cfg_quote "$TELEGRAM_API_BASE/bot$TELEGRAM_BOT_TOKEN/sendMessage")"
    printf 'data-urlencode = %s\n' "$(cfg_quote "chat_id=$TELEGRAM_CHAT_ID")"
    if [[ -n "$TELEGRAM_THREAD_ID" ]]; then
      printf 'data-urlencode = %s\n' "$(cfg_quote "message_thread_id=$TELEGRAM_THREAD_ID")"
    fi
    printf 'data-urlencode = %s\n' "$(cfg_quote "text=$1")"
  } | curl -fsS --max-time 15 -o /dev/null -K -
}

fmt_time() { date -d "@$1" '+%H:%M %d/%m' 2>/dev/null || date -r "$1" '+%H:%M %d/%m'; }

# --- Trạng thái ---------------------------------------------------------------------------------------------------
if [[ -n "$problem" ]]; then
  fails=$((fails + 1))
  ((since == 0)) && since=$now
  echo "LỖI ($fails/$FAIL_THRESHOLD): $problem"
  if ((fails >= FAIL_THRESHOLD)) && { ((alerting == 0)) || ((now - last_notify >= REPEAT_SECONDS)); }; then
    prefix="🔴 $NAME không hoạt động"
    ((alerting == 1)) && prefix="🔴 $NAME vẫn chưa hoạt động"
    if send "$prefix (từ $(fmt_time "$since"))
$problem
Báo từ dead man's switch ngoài cluster ($(hostname))."; then
      alerting=1
      last_notify=$now
      echo "đã gửi Telegram"
    else
      echo "gửi Telegram lỗi, thử lại lần chạy sau" >&2
    fi
  fi
else
  if ((alerting == 1)); then
    if send "✅ $NAME đã hoạt động lại (lỗi từ $(fmt_time "$since") tới $(fmt_time "$now")).
Báo từ dead man's switch ngoài cluster ($(hostname))."; then
      echo "đã gửi Telegram: hoạt động lại"
      alerting=0
    else
      echo "gửi Telegram lỗi, thử lại lần chạy sau" >&2
    fi
  fi
  ((alerting == 0)) && fails=0 since=0
  echo "OK"
fi

printf '%s %s %s %s\n' "$fails" "$alerting" "$last_notify" "$since" >"$STATE_FILE.tmp"
mv "$STATE_FILE.tmp" "$STATE_FILE"
