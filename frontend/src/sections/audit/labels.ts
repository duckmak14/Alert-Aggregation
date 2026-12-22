import type { AuditChange } from 'src/types/alerting';

// ----------------------------------------------------------------------
// Nhãn tiếng Việt cho Audit log. Hành động lạ (thêm sau này) hiện nguyên mã.

export const AUDIT_ACTIONS: Record<string, string> = {
  'integration.create': 'Tạo Integration',
  'integration.update': 'Sửa Integration',
  'integration.rotate_token': 'Đổi token Integration',
  'integration.delete': 'Xoá Integration',
  'route.create': 'Tạo Route',
  'route.update': 'Sửa Route',
  'route.delete': 'Xoá Route',
  'destination.create': 'Tạo Destination',
  'destination.update': 'Sửa Destination',
  'destination.delete': 'Xoá Destination',
  'destination.test': 'Gửi tin thử',
  'snapshot.replay': 'Xử lý lại Snapshot',
  'user.create': 'Tạo tài khoản',
  'user.update': 'Sửa tài khoản',
  'user.reset_password': 'Đặt lại mật khẩu',
  'auth.login': 'Đăng nhập',
  'auth.login_failed': 'Đăng nhập thất bại',
  'auth.change_password': 'Đổi mật khẩu',
  'telegram.link': 'Liên kết Telegram',
  'telegram.unlink': 'Gỡ liên kết Telegram',
  'totp.enable': 'Bật xác thực 2 lớp',
  'totp.disable': 'Tắt xác thực 2 lớp',
  'totp.recovery_regenerate': 'Tạo lại mã khôi phục',
  'user.reset_totp': 'Gỡ xác thực 2 lớp',
  'pat.create': 'Tạo Token API',
  'pat.revoke': 'Thu hồi Token API',
  'oncall_schedule.create': 'Tạo lịch trực',
  'oncall_schedule.update': 'Sửa lịch trực',
  'oncall_schedule.delete': 'Xoá lịch trực',
  'oncall_override.create': 'Thêm ca trực thay',
  'oncall_override.delete': 'Xoá ca trực thay',
  'escalation_policy.create': 'Tạo Escalation policy',
  'escalation_policy.update': 'Sửa Escalation policy',
  'escalation_policy.delete': 'Xoá Escalation policy',
  'silence.create': 'Tạo silence trên Alertmanager',
  'silence.expire': 'Gỡ silence trên Alertmanager',
  'incident.create': 'Khai báo Incident',
  'incident.update': 'Sửa Incident',
  'incident.attach': 'Gắn nhóm vào Incident',
  'incident.detach': 'Gỡ nhóm khỏi Incident',
  'incident.delete': 'Xoá Incident',
  'incident.responder_add': 'Thêm người hỗ trợ Incident',
  'incident.responder_remove': 'Gỡ người hỗ trợ Incident',
  'postmortem.create': 'Tạo postmortem',
  'postmortem.update': 'Sửa postmortem',
  'postmortem.publish': 'Công bố postmortem',
  'postmortem.unpublish': 'Đưa postmortem về nháp',
  'postmortem.action_add': 'Thêm việc sau sự cố',
  'postmortem.action_update': 'Sửa việc sau sự cố',
  'postmortem.action_remove': 'Xoá việc sau sự cố',
};

/** Nguồn khác `web`: ghi chú dưới tên người làm. */
export const AUDIT_SOURCES: Record<string, string> = {
  telegram: 'qua Telegram',
  api: 'qua Token API',
};

export const AUDIT_TARGET_TYPES: Record<string, string> = {
  integration: 'Integration',
  route: 'Route',
  destination: 'Destination',
  snapshot: 'Snapshot',
  user: 'Tài khoản',
  token: 'Token API',
  oncall_schedule: 'Lịch trực',
  escalation_policy: 'Escalation policy',
  silence: 'Silence',
  alert_group: 'Alert Group',
  incident: 'Incident',
};

const LOGIN_FAILED_REASONS: Record<string, string> = {
  unknown_email: 'email không tồn tại',
  wrong_password: 'sai mật khẩu',
  disabled: 'tài khoản bị khoá',
  wrong_totp: 'sai mã xác thực 2 lớp',
  totp_locked: 'tạm khoá do sai mã nhiều lần',
};

export const auditActionLabel = (action: string) => AUDIT_ACTIONS[action] ?? action;

/** Giá trị gọn trên một dòng: chuỗi giữ nguyên, null là "—", mảng / object dạng JSON, cắt bớt khi dài. */
export function formatAuditValue(value: unknown, max = 60): string {
  if (value === null || value === undefined || value === '') return '—';
  const text = typeof value === 'string' ? value : JSON.stringify(value);
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/** Tóm tắt `changes` cho một dòng bảng, ví dụ "name: a → b; enabled: true → false". */
export function summarizeAuditChanges(action: string, changes: Record<string, AuditChange>): string {
  if (action === 'auth.login_failed') {
    const reason = String(changes.reason ?? '');
    return LOGIN_FAILED_REASONS[reason] ?? reason;
  }
  const keys = Object.keys(changes);
  if (!keys.length) return '';
  return keys
    .map((key) => {
      const c = changes[key];
      if (!('from' in c)) return `${key}: ${formatAuditValue(c.to)}`;
      if (!('to' in c)) return `${key}: ${formatAuditValue(c.from)}`;
      return `${key}: ${formatAuditValue(c.from)} → ${formatAuditValue(c.to)}`;
    })
    .join('; ');
}
