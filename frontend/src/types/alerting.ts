// Kiểu dữ liệu trả về từ alert-api (xem design/L1.md).

export type GroupStatus = 'firing' | 'acknowledged' | 'snoozed' | 'resolved';
export type Severity = 'critical' | 'warning' | 'info';
export type Heartbeat = 'live' | 'lost' | 'unknown';

export type Page<T> = { items: T[]; total: number };

export type AlertGroup = {
  id: string;
  number: number;
  title: string;
  status: GroupStatus;
  severity: Severity;
  routeId: string | null;
  routeName: string | null;
  groupKey: Record<string, string>;
  ownerId: string | null;
  ownerName: string | null;
  snoozedUntil: string | null;
  resolvedBy: 'system' | 'user' | null;
  reopenCount: number;
  firingCount: number;
  alertCount: number;
  integrations: string[];
  createdAt: string;
  updatedAt: string;
  resolvedAt: string | null;
  lastAlertAt: string;
};

export type Alert = {
  id: string;
  integrationId: string;
  integrationName: string;
  fingerprint: string;
  alertname: string;
  severity: string | null;
  namespace: string | null;
  instance: string | null;
  status: 'firing' | 'resolved';
  resolvedReason: 'alertmanager' | 'all_resolved' | 'gone' | 'heartbeat' | null;
  labels: Record<string, string>;
  annotations: Record<string, string>;
  generatorUrl: string | null;
  startsAt: string;
  endsAt: string | null;
  lastSeenAt: string;
  moved: boolean;
};

export type TimelineEntry = {
  id: number;
  at: string;
  kind: string;
  loud: boolean;
  actorId: string | null;
  actorName: string | null;
  detail: Record<string, unknown>;
};

/** Tin Telegram của nhóm (L1 giai đoạn 2). */
export type GroupMessage = {
  destinationId: string | null;
  destinationName: string | null;
  /** `storm`: nhóm nằm trong tin tóm tắt bão, không có tin gốc riêng. */
  state: 'sent' | 'pending' | 'failed' | 'blocked' | 'storm';
  lastError: string | null;
  sentAt: string | null;
  nextAttemptAt: string;
};

export type AlertGroupDetails = AlertGroup & {
  alerts: Alert[];
  timeline: TimelineEntry[];
  messages: GroupMessage[];
  /** Nhóm nằm trong bão cảnh báo: gửi trong tin tóm tắt, không có tin gốc riêng. */
  stormId: number | null;
  /** Người đang trực theo lịch của Route; chỉ có khi nhóm chưa resolve và Route gắn lịch. */
  oncall: GroupOncall | null;
};

export type GroupOncall = {
  scheduleId: string;
  scheduleName: string;
  /** `null`: lịch chưa tới ngày bắt đầu. */
  userId: string | null;
  userName: string | null;
  telegramLinked: boolean;
};

export type Summary = {
  totals: {
    open: number;
    firing: number;
    acknowledged: number;
    snoozed: number;
    critical: number;
    resolved24h: number;
  };
  byIntegration: {
    id: string;
    name: string;
    kind: string;
    heartbeat: Heartbeat;
    lastReceivedAt: string | null;
    firingAlerts: number;
  }[];
  bySeverity: { name: Severity; count: number }[];
  topAlertnames: { name: string; count: number }[];
};

export type Integration = {
  id: string;
  name: string;
  kind: 'openshift' | 'vm' | 'other';
  cluster: string | null;
  environment: string | null;
  description: string | null;
  staticLabels: Record<string, string>;
  enabled: boolean;
  lastReceivedAt: string | null;
  lastHeartbeatAt: string | null;
  heartbeat: Heartbeat;
  createdAt: string;
  firingAlerts: number;
};

export type Route = {
  id: string;
  name: string;
  position: number;
  matchers: string[];
  groupBy: string[];
  reopenWindowMinutes: number;
  isDefault: boolean;
  enabled: boolean;
  createdAt: string;
  updatedAt: string;
  openGroups: number;
  destinationId: string | null;
  /** `null` = tắt. */
  ackTimeoutMinutes: number | null;
  /** `null` = tắt. */
  reminderMinutes: number | null;
  /** Lịch trực của Route; `null` = không gắn. */
  oncallScheduleId: string | null;
};

/** Mã liên kết Telegram, trả đúng một lần. */
export type TelegramLinkCode = {
  code: string;
  expiresAt: string;
  botUsername: string | null;
};

/** Bước 1 bật TOTP: secret chỉ trả ở đây. */
export type TotpSetup = {
  secret: string;
  otpauthUri: string;
  /** QR dạng SVG, chèn thẳng. */
  qrSvg: string;
  expiresAt: string;
};

/** Mã khôi phục bản rõ, chỉ trả đúng một lần. */
export type RecoveryCodes = { recoveryCodes: string[] };

/** Personal Access Token của chính mình (`/api/me/tokens`). */
export type ApiTokenScope = 'read' | 'write';

export type ApiToken = {
  id: string;
  name: string;
  /** 12 ký tự đầu, ví dụ `pat_ab12cd34`. */
  prefix: string;
  scope: ApiTokenScope;
  createdAt: string;
  expiresAt: string;
  lastUsedAt: string | null;
};

/** Token vừa tạo: `token` là bản rõ, chỉ trả đúng một lần. */
export type CreatedApiToken = ApiToken & { token: string };

export type Destination = {
  id: string;
  name: string;
  chatId: number;
  messageThreadId: number | null;
  enabled: boolean;
  createdAt: string;
  updatedAt: string;
  routes: string[];
  blockedMessages: number;
  /** Ngưỡng bão: >= stormThreshold nhóm mới trong stormWindowMinutes phút → gộp vào một tin tóm tắt. 0 = tắt. */
  stormThreshold: number;
  stormWindowMinutes: number;
  activeStorm: { id: number; startedAt: string; groupCount: number } | null;
};

export type RouteTestResult = {
  routeId: string;
  routeName: string;
  groupKey: Record<string, string>;
  title: string;
  severity: Severity;
};

export type Snapshot = {
  id: number;
  integrationId: string;
  integrationName: string;
  receivedAt: string;
  groupKey: string | null;
  alertCount: number | null;
  status: 'pending' | 'processed' | 'failed';
  error: string | null;
  processedAt: string | null;
};

export type GroupCommand = 'ack' | 'unack' | 'snooze' | 'unsnooze' | 'resolve' | 'unresolve' | 'notes';

// Quản lý người dùng (Admin).
export type UserRole = 'Admin' | 'User';

export type UserAdmin = {
  id: string;
  email: string;
  displayName: string;
  roles: UserRole[];
  /** Khác null: tài khoản đã bị khoá. */
  disabledAt: string | null;
  mustChangePassword: boolean;
  telegramLinked: boolean;
  /** Đã bật xác thực 2 lớp (TOTP). */
  totpEnabled: boolean;
  lastLoginAt: string | null;
  createdAt: string;
};

/** Mật khẩu tạm chỉ trả đúng một lần (tạo tài khoản / đặt lại mật khẩu). */
export type WithTemporaryPassword = {
  user: UserAdmin;
  temporaryPassword: string;
};

// Audit log (Admin).
export type AuditChange = { from?: unknown; to?: unknown };

export type AuditEntry = {
  id: number;
  at: string;
  actorId: string | null;
  /** Email người làm, chép lúc ghi. */
  actorLabel: string;
  /** `api`: làm bằng Personal Access Token (`changes.tokenId`). */
  source: 'web' | 'telegram' | 'api';
  action: string;
  targetType: string;
  targetId: string | null;
  /** Tên đối tượng, chép lúc ghi. */
  targetLabel: string | null;
  changes: Record<string, AuditChange>;
};

// ----------------------------------------------------------------------
// Lịch trực (L2)

export type OncallMember = {
  userId: string;
  name: string;
  email: string;
  telegramLinked: boolean;
  /** Tài khoản đã bị khoá sau khi xếp vào lịch: vẫn nằm trong vòng xoay, Admin cần sửa. */
  disabled: boolean;
};

export type OncallSlot = {
  userId: string;
  name: string;
  start: string;
  end: string;
  /** Ca thay tạm phủ lên vòng xoay. */
  isOverride: boolean;
};

export type OncallSchedule = {
  id: string;
  name: string;
  shiftDays: number;
  /** "HH:MM", giờ Việt Nam. */
  handoffTime: string;
  /** "YYYY-MM-DD", giờ Việt Nam. */
  startDate: string;
  members: OncallMember[];
  current: OncallSlot | null;
  next: OncallSlot | null;
  /** Tên các Route gắn lịch này. */
  routes: string[];
  createdAt: string;
  updatedAt: string;
};

export type OncallOverride = {
  id: string;
  userId: string;
  userName: string;
  startsAt: string;
  endsAt: string;
  createdBy: string;
  createdByName: string;
  canDelete: boolean;
};

export type OncallShifts = {
  shifts: OncallSlot[];
  overrides: OncallOverride[];
};
