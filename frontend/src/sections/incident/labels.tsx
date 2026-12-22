import { fDateTime } from 'src/utils/format-time';

import Label from 'src/components/label';

import type { IncidentStatus, IncidentSeverity, PostmortemStatus } from 'src/types/alerting';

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

export function PostmortemStatusLabel({ status }: { status: 'none' | PostmortemStatus }) {
  if (status === 'none') return null;
  return (
    <Label
      variant="soft"
      color={status === 'published' ? 'success' : 'default'}
      sx={{ textTransform: 'none' }}
    >
      {status === 'published' ? 'Đã công bố' : 'Nháp'}
    </Label>
  );
}

/** SEV1 / SEV2 đã xử lý mà postmortem chưa công bố (khớp backend). */
export function missingPostmortem(i: {
  severity: IncidentSeverity;
  status: IncidentStatus;
  postmortemStatus: 'none' | PostmortemStatus;
}) {
  return (
    i.status === 'resolved' &&
    (i.severity === 'sev1' || i.severity === 'sev2') &&
    i.postmortemStatus !== 'published'
  );
}

/** "45 giây", "3 phút", "1 giờ 5 phút", "2 ngày 3 giờ" (khớp bản Markdown của backend). */
export function durationText(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || Number.isNaN(seconds)) return '—';
  const s = Math.max(0, Math.round(seconds));
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return h > 0 ? `${d} ngày ${h} giờ` : `${d} ngày`;
  if (h > 0) return m > 0 ? `${h} giờ ${m} phút` : `${h} giờ`;
  if (m > 0) return `${m} phút`;
  return `${s} giây`;
}

/** Giây giữa hai mốc ISO; thiếu mốc → `null`. */
export function secondsBetween(from: string | null, to: string | null): number | null {
  if (!from || !to) return null;
  return (new Date(to).getTime() - new Date(from).getTime()) / 1000;
}

const SECTION_FIELD: Record<string, string> = {
  summary: 'tóm tắt',
  impact: 'ảnh hưởng',
  rootCause: 'nguyên nhân',
  whatWentWell: 'điều làm tốt',
  whatWentWrong: 'điều chưa tốt',
};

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
    case 'postmortem_created':
      return 'Bắt đầu viết postmortem';
    case 'postmortem_updated': {
      const fields = Array.isArray(detail.fields)
        ? detail.fields.map((f) => SECTION_FIELD[String(f)] ?? String(f))
        : [];
      return fields.length ? `Sửa postmortem: ${fields.join(', ')}` : 'Sửa postmortem';
    }
    case 'postmortem_published':
      return 'Công bố postmortem';
    case 'postmortem_unpublished':
      return 'Đưa postmortem về nháp';
    case 'started_at_changed':
      return `Sửa thời điểm bắt đầu sự cố: ${fDateTime(detail.to as string)}`;
    case 'action_added':
      return detail.ownerName
        ? `Thêm việc cần làm: ${detail.title} (${detail.ownerName})`
        : `Thêm việc cần làm: ${detail.title}`;
    case 'action_done':
      return `Xong việc: ${detail.title}`;
    case 'action_reopened':
      return `Mở lại việc: ${detail.title}`;
    case 'action_removed':
      return `Xoá việc cần làm: ${detail.title}`;
    default:
      return kind;
  }
}
