import Label from 'src/components/label';

import type { IncidentStatus, IncidentSeverity } from 'src/types/alerting';

// ----------------------------------------------------------------------

export const INCIDENT_STATUSES: IncidentStatus[] = [
  'investigating',
  'identified',
  'monitoring',
  'resolved',
];
export const INCIDENT_SEVERITIES: IncidentSeverity[] = ['sev1', 'sev2', 'sev3', 'sev4'];

export const INCIDENT_STATUS_TEXT: Record<IncidentStatus, string> = {
  investigating: 'Đang điều tra',
  identified: 'Đã xác định nguyên nhân',
  monitoring: 'Đang theo dõi',
  resolved: 'Đã xử lý',
};

const STATUS_COLOR = {
  investigating: 'error',
  identified: 'warning',
  monitoring: 'info',
  resolved: 'success',
} as const;

const SEVERITY_COLOR = { sev1: 'error', sev2: 'warning', sev3: 'info', sev4: 'default' } as const;

export function IncidentStatusLabel({ status }: { status: IncidentStatus }) {
  return (
    <Label variant="soft" color={STATUS_COLOR[status] ?? 'default'} sx={{ textTransform: 'none' }}>
      {INCIDENT_STATUS_TEXT[status] ?? status}
    </Label>
  );
}

export function IncidentSeverityLabel({ severity }: { severity: IncidentSeverity }) {
  return (
    <Label variant="filled" color={SEVERITY_COLOR[severity] ?? 'default'}>
      {severity.toUpperCase()}
    </Label>
  );
}

/** Mức SEV gợi ý khi khai báo từ một nhóm (khớp backend): critical → SEV2, còn lại → SEV3. */
export function suggestedSeverity(groupSeverity: string): IncidentSeverity {
  return groupSeverity === 'critical' ? 'sev2' : 'sev3';
}

const statusText = (value: unknown) =>
  INCIDENT_STATUS_TEXT[value as IncidentStatus] ?? String(value);
const sev = (value: unknown) => String(value ?? '?').toUpperCase();

/** Mô tả một dòng timeline của Incident. */
export function describeIncidentEvent(kind: string, detail: Record<string, unknown>): string {
  const text = describe(kind, detail);
  return detail.via === 'telegram' ? `${text} (qua Telegram)` : text;
}

function describe(kind: string, detail: Record<string, unknown>): string {
  switch (kind) {
    case 'declared':
      return `Khai báo Incident, mức ${sev(detail.severity)}`;
    case 'status_changed':
      return `${statusText(detail.from)} → ${statusText(detail.to)}`;
    case 'severity_changed':
      return `Mức ${sev(detail.from)} → ${sev(detail.to)}`;
    case 'commander_changed':
      return detail.userName ? `Chỉ huy mới: ${detail.userName}` : 'Bỏ người chỉ huy';
    case 'title_changed':
      return `Đổi tiêu đề: ${detail.to}`;
    case 'summary_changed':
      return detail.to ? `Sửa mô tả ảnh hưởng: ${detail.to}` : 'Xoá mô tả ảnh hưởng';
    case 'destination_changed':
      return detail.toId ? 'Đổi nơi gửi Telegram' : 'Tắt gửi Telegram';
    case 'update':
      return detail.to ? `[${statusText(detail.to)}] ${detail.text}` : String(detail.text ?? '');
    case 'note':
      return String(detail.text ?? '');
    case 'group_attached':
      return `Gắn nhóm #${detail.number} ${detail.title ?? ''}`.trim();
    case 'group_detached':
      return detail.movedTo
        ? `Nhóm #${detail.number} chuyển sang INC-${detail.movedTo}`
        : `Gỡ nhóm #${detail.number}`;
    case 'responder_added':
      return detail.scheduleName
        ? `Mời hỗ trợ: ${detail.userName} (đang trực lịch ${detail.scheduleName})`
        : `Mời hỗ trợ: ${detail.userName}`;
    case 'responder_removed':
      return `Gỡ người hỗ trợ: ${detail.userName}`;
    case 'responder_joined':
      return `${detail.userName} tham gia hỗ trợ`;
    default:
      return kind;
  }
}
