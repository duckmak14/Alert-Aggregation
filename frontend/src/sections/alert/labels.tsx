import Label from 'src/components/label';

import type { Severity, Heartbeat, GroupStatus, SilenceMatcher } from 'src/types/alerting';

/** Matcher kiểu Alertmanager: `name="v"`, `name!="v"`, `name=~"re"`, `name!~"re"`. */
export function formatMatcher(m: SilenceMatcher) {
  const op = m.isRegex ? (m.isEqual ? '=~' : '!~') : m.isEqual ? '=' : '!=';
  return `${m.name}${op}"${m.value}"`;
}

// ----------------------------------------------------------------------

export const STATUS_TEXT: Record<GroupStatus, string> = {
  firing: 'Firing',
  acknowledged: 'Acknowledged',
  snoozed: 'Snoozed',
  resolved: 'Resolved',
};

const STATUS_COLOR = {
  firing: 'error',
  acknowledged: 'warning',
  snoozed: 'info',
  resolved: 'success',
} as const;

const SEVERITY_COLOR = { critical: 'error', warning: 'warning', info: 'info' } as const;

const HEARTBEAT = {
  live: { color: 'success', text: 'Heartbeat OK' },
  lost: { color: 'error', text: 'Mất heartbeat' },
  unknown: { color: 'default', text: 'Chưa có heartbeat' },
  off: { color: 'default', text: 'Không theo dõi' },
} as const;

export function StatusLabel({ status }: { status: GroupStatus }) {
  return (
    <Label variant="soft" color={STATUS_COLOR[status]}>
      {STATUS_TEXT[status]}
    </Label>
  );
}

export function SeverityLabel({ severity }: { severity: Severity | string }) {
  const color = SEVERITY_COLOR[severity as Severity] ?? 'default';
  return (
    <Label variant="outlined" color={color}>
      {severity}
    </Label>
  );
}

export function HeartbeatLabel({ heartbeat }: { heartbeat: Heartbeat }) {
  const { color, text } = HEARTBEAT[heartbeat];
  return (
    <Label variant="soft" color={color}>
      {text}
    </Label>
  );
}

/** Mô tả một dòng Timeline. */
export function describeTimeline(kind: string, detail: Record<string, unknown>): string {
  const text = describeEvent(kind, detail);
  return detail.via === 'telegram' ? `${text} (qua Telegram)` : text;
}

/** "Escalation bước 2/3 (lượt 1/2): báo An — lịch Ops". */
function describeEscalation(detail: Record<string, unknown>): string {
  let head = `Escalation bước ${detail.step}/${detail.steps}`;
  if (Number(detail.rounds) > 1) head += ` (lượt ${detail.round}/${detail.rounds})`;
  const schedule = detail.scheduleName ? ` — lịch ${detail.scheduleName}` : '';
  if (detail.reason === 'no_oncall' || !detail.userName) return `${head}: không có ai đang trực${schedule}`;
  if (detail.reason === 'disabled') return `${head}: ${detail.userName} đã bị khoá, không báo được${schedule}`;
  const dm = detail.telegramUserId ? ' (mention + tin riêng)' : ' (chưa liên kết Telegram, chỉ nhắc tên)';
  return `${head}: báo ${detail.userName}${dm}${schedule}`;
}

function describeEvent(kind: string, detail: Record<string, unknown>): string {
  const alertname = typeof detail.alertname === 'string' ? detail.alertname : '';
  const reason: Record<string, string> = {
    alertmanager: 'Alertmanager báo resolved',
    all_resolved: 'Alertmanager báo cả nhóm đã resolved',
    gone: 'không còn trong snapshot',
    heartbeat: 'Heartbeat đã có lại',
  };
  switch (kind) {
    case 'created':
      return detail.afterManualResolveOf
        ? `Tạo nhóm (route ${detail.route}): ${alertname} vẫn firing sau khi #${detail.afterManualResolveOf} được resolve tay`
        : `Tạo nhóm (route ${detail.route}) với ${alertname}`;
    case 'alert_added':
      return `Thêm alert ${alertname}`;
    case 'alert_resolved':
      return `Alert ${alertname} resolved: ${reason[String(detail.reason)] ?? detail.reason}`;
    case 'reopened':
      return `Mở lại vì ${alertname} firing lại`;
    case 'resolved':
      return detail.by === 'user' ? 'Resolve tay' : 'Hệ thống resolve: không còn alert firing';
    case 'severity_raised':
      return `Mức độ tăng ${detail.from} → ${detail.to}`;
    case 'acknowledged':
      return 'Acknowledge';
    case 'taken_over':
      return 'Nhận thay (takeover)';
    case 'unacknowledged':
      return 'Bỏ acknowledge';
    case 'snoozed':
      return detail.until ? `Snooze tới ${new Date(String(detail.until)).toLocaleString('vi-VN')}` : 'Snooze không hạn';
    case 'unsnoozed':
      return 'Bỏ snooze';
    case 'snooze_ended':
      return 'Hết snooze, alert vẫn firing';
    case 'ack_timeout':
      return `Quá ${detail.minutes} phút sau khi ack chưa xong, nhóm firing lại`;
    case 'reminder':
      return `Nhắc lại lần ${detail.count}/${detail.max}: nhóm vẫn firing, chưa ai nhận`;
    case 'escalation':
      return describeEscalation(detail);
    case 'escalation_exhausted':
      return `Escalation ${detail.policy} đã báo hết các bước, nhóm vẫn chưa ai nhận`;
    case 'silenced': {
      const count = Array.isArray(detail.silences) ? detail.silences.length : 0;
      const until = detail.until ? new Date(String(detail.until)).toLocaleString('vi-VN') : '?';
      return `Silence trên Alertmanager (${count}) tới ${until}${detail.comment ? `: ${detail.comment}` : ''}`;
    }
    case 'unsilenced':
      return 'Gỡ silence, nhóm firing lại';
    case 'silence_expired':
      return 'Silence bị gỡ trên Alertmanager, nhóm firing lại';
    case 'unresolved':
      return 'Mở lại nhóm đã resolve tay';
    case 'incident_attached':
      return `Gắn vào INC-${detail.incidentNumber}${detail.incidentTitle ? `: ${detail.incidentTitle}` : ''}`;
    case 'incident_detached':
      return detail.movedTo
        ? `Chuyển từ INC-${detail.incidentNumber} sang INC-${detail.movedTo}`
        : `Gỡ khỏi INC-${detail.incidentNumber}`;
    case 'note':
      return String(detail.text ?? '');
    default:
      return kind;
  }
}
