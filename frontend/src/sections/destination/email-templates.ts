import type { PreviewEvent, EmailTemplate } from 'src/types/alerting';

// Biến (dùng chung cho email và webhook) và mẫu có sẵn của email. Danh sách biến khớp `VARS` trong backend/src/channels/template.rs.

export const TEMPLATE_VARIABLES: { name: string; label: string; hint?: string }[] = [
  {
    name: 'label.system',
    label: 'Label theo tên',
    hint: '{{label.system}} — đổi "system" thành tên label của bạn (kể cả Static label của Integration)',
  },
  { name: 'number', label: 'Số nhóm' },
  { name: 'title', label: 'Tên cảnh báo' },
  { name: 'event', label: 'Sự kiện (mở / tăng mức / đã xử lý)' },
  { name: 'severity', label: 'Mức độ' },
  { name: 'status', label: 'Trạng thái' },
  { name: 'summary', label: 'Mô tả của alert đầu tiên' },
  { name: 'alerts', label: 'Danh sách alert (tối đa 20)' },
  { name: 'firing_count', label: 'Số alert đang firing' },
  { name: 'integrations', label: 'Nguồn (Integration)' },
  { name: 'clusters', label: 'Cluster' },
  { name: 'namespaces', label: 'Namespace' },
  { name: 'started_at', label: 'Bắt đầu lúc' },
  { name: 'resolved_at', label: 'Xử lý xong lúc' },
  { name: 'duration', label: 'Kéo dài' },
  { name: 'owner', label: 'Người nhận xử lý' },
  { name: 'route', label: 'Route' },
  { name: 'event_code', label: 'Mã sự kiện', hint: '{{event_code}}: opened / severity_raised / resolved' },
  { name: 'status_code', label: 'Mã trạng thái', hint: '{{status_code}}: firing / acknowledged / snoozed / resolved' },
  { name: 'url', label: 'Link tới nhóm' },
];

export const PREVIEW_EVENTS: Record<PreviewEvent, string> = {
  opened: 'Mở',
  severity_raised: 'Tăng mức',
  resolved: 'Đã xử lý',
};

export type PresetKey = 'custom';

/** `custom` là chữ khởi đầu của "Tự soạn", gần giống thư mặc định. */
export const EMAIL_PRESETS: Record<PresetKey, EmailTemplate> = {
  custom: {
    subject: '[{{severity}}] #{{number}} {{title}} - {{event}}',
    body: `Nhóm cảnh báo #{{number}}: {{title}}
Sự kiện: {{event}}
Mức: {{severity}}
Trạng thái: {{status}}
Route: {{route}}
Người nhận xử lý: {{owner}}
Alert đang firing: {{firing_count}}
Xem: {{url}}`,
  },
};

/** Mẫu đang dùng: không có mẫu riêng là `default`, có thì là `custom` (Tự soạn). */
export function presetOf(template: EmailTemplate | null): PresetKey | 'default' {
  return template ? 'custom' : 'default';
}

/** Có chữ do người dùng tự sửa (về Mặc định sẽ mất). */
export function isEdited(template: EmailTemplate | null) {
  return (
    !!template &&
    (template.subject !== EMAIL_PRESETS.custom.subject || template.body !== EMAIL_PRESETS.custom.body)
  );
}

/** Chèn `{{name}}` vào `text`, thay đoạn đang chọn. Trả chữ mới và vị trí con trỏ. */
export function insertVariable(text: string, name: string, start: number, end: number) {
  const token = `{{${name}}}`;
  return { text: text.slice(0, start) + token + text.slice(end), caret: start + token.length };
}

export const templateValid = (template: EmailTemplate | null) =>
  !template || (!!template.subject.trim() && !!template.body.trim());
