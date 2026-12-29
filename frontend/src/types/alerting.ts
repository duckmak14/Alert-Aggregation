// Kiểu dữ liệu trả về từ alert-api (xem design/L1.md).

export type GroupStatus = 'firing' | 'acknowledged' | 'snoozed' | 'resolved';
export type Severity = 'critical' | 'warning' | 'info';
/** `off` = Integration tắt theo dõi heartbeat. */
export type Heartbeat = 'live' | 'lost' | 'unknown' | 'off';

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
  /** Incident (L3) nhóm đang thuộc; `null` = không thuộc Incident nào. */
  incident: IncidentRef | null;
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
  /** Tiến độ escalation; chỉ có khi nhóm đang Firing và Route gắn Escalation policy. */
  escalation: GroupEscalation | null;
  /** Silence còn hiệu lực do app tạo cho nhóm trên Alertmanager. */
  silences: Silence[];
  /** Incident đang mở có nhóm cùng `cluster` + `namespace` (gợi ý gắn). */
  suggestedIncident: { id: string; number: number; title: string } | null;
};

/** Matcher theo API v2 của Alertmanager. */
export type SilenceMatcher = {
  name: string;
  value: string;
  isRegex: boolean;
  isEqual: boolean;
};

/** Silence trên Alertmanager (do app tạo hoặc đồng bộ về). */
export type Silence = {
  integrationId: string;
  integrationName: string;
  silenceId: string;
  matchers: SilenceMatcher[];
  startsAt: string;
  endsAt: string;
  state: 'active' | 'pending' | 'expired';
  createdBy: string;
  comment: string;
  /** null = tạo ngoài app. */
  alertGroupId: string | null;
  alertGroupNumber: number | null;
  syncedAt: string;
};

export type AlertmanagerStatus = {
  version: string | null;
  cluster: string | null;
  uptime: string | null;
};

/** `step`, `round` đếm từ 1. `nextAt` null = đã báo hết các bước. */
export type GroupEscalation = {
  policyId: string;
  policyName: string;
  step: number;
  steps: number;
  round: number;
  rounds: number;
  nextAt: string | null;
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
  heartbeatMonitored: boolean;
  heartbeat: Heartbeat;
  createdAt: string;
  firingAlerts: number;
  /** Địa chỉ API Alertmanager để Silence; null = không có Silence. */
  alertmanagerUrl: string | null;
  alertmanagerAuth: 'none' | 'bearer';
  /** Token ở biến môi trường `Alertmanager__Tokens__<khoá>`. */
  alertmanagerTokenKey: string | null;
  alertmanagerTokenPresent: boolean;
  silenceSyncAt: string | null;
  silenceSyncError: string | null;
};

/** Loại Destination. Telegram có tin sống (sửa tin, nút bấm, tóm tắt bão, Incident); các loại khác gửi theo sự kiện. */
export type DestinationKind = 'telegram' | 'email' | 'webhook' | 'msteams';

/** Lần gửi theo sự kiện (Email / Webhook / MS Teams) của một nhóm. */
export type DestinationDelivery = {
  id: number;
  destinationId: string;
  destination: string;
  kind: DestinationKind;
  event: 'opened' | 'severity_raised' | 'resolved';
  status: 'pending' | 'sent' | 'failed' | 'skipped';
  attempts: number;
  lastError: string | null;
  createdAt: string;
  sentAt: string | null;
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
  /** Destination nhận tin, theo thứ tự (tối đa 5); đầu tiên = mặc định khi khai báo Incident từ web. */
  destinationIds: string[];
  /** Tên các Destination, cùng thứ tự. */
  destinations: string[];
  /** Chỉ có trong trả lời PATCH khi vừa thêm Destination: số nhóm đang mở được gửi bù tin gốc. */
  attachedGroups?: number;
  /** `null` = tắt. */
  ackTimeoutMinutes: number | null;
  /** `null` = tắt. */
  reminderMinutes: number | null;
  /** Lịch trực của Route; `null` = không gắn. */
  oncallScheduleId: string | null;
  /** Escalation policy của Route; có thì không chạy Reminder. `null` = không gắn. */
  escalationPolicyId: string | null;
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

/** Mẫu email: chữ thuần có biến `{{ten_bien}}`. */
export type EmailTemplate = { subject: string; body: string };

/** Body JSON tự soạn của webhook, lưu nguyên văn. */
export type WebhookTemplate = { body: string };

export type PreviewEvent = 'opened' | 'severity_raised' | 'resolved';

export type EmailPreview = { subject: string; text: string; html: string };

export type Destination = {
  id: string;
  name: string;
  kind: DestinationKind;
  /** Chỉ Telegram. */
  chatId: number | null;
  messageThreadId: number | null;
  /** Chỉ Admin nhận (người dùng thường: `null`). email: `{ to, template? }`; webhook: `{ url, template? }`; loại khác: `{}`. */
  config: { to?: string[]; template?: EmailTemplate | WebhookTemplate; url?: string } | null;
  /** Có secret đã lưu: HMAC (webhook) hoặc URL flow (msteams). Giá trị không bao giờ trả về. */
  hasSecret: boolean;
  enabled: boolean;
  createdAt: string;
  updatedAt: string;
  routes: string[];
  blockedMessages: number;
  /** Ngưỡng bão: >= stormThreshold nhóm mới trong stormWindowMinutes phút → gộp vào một tin tóm tắt. 0 = tắt. */
  stormThreshold: number;
  stormWindowMinutes: number;
  activeStorm: { id: number; startedAt: string; groupCount: number } | null;
  /** Nhóm có mức thấp hơn không được gửi tới Destination. `info` = gửi tất cả. */
  minSeverity: Severity;
  /** Loại gửi theo sự kiện: số lần gửi thất bại chưa gửi lại, và lỗi gần nhất. */
  failedDeliveries: number;
  lastError: string | null;
  /** Chỉ có trong trả lời PATCH khi vừa hạ minSeverity: số nhóm đang mở được gửi bù tin gốc. */
  attachedGroups?: number;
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

// ----------------------------------------------------------------------
// Escalation (L2)

/** Một bước: đúng một trong `scheduleId` (người đang trực của lịch) hoặc `userId`. */
export type EscalationStep = {
  scheduleId: string | null;
  scheduleName: string | null;
  userId: string | null;
  userName: string | null;
  /** Bước theo người cụ thể: đã liên kết Telegram chưa (bước theo lịch: luôn `false`). */
  telegramLinked: boolean;
  disabled: boolean;
  /** Chờ bao lâu sau bước này thì sang bước kế. */
  waitMinutes: number;
};

export type EscalationPolicy = {
  id: string;
  name: string;
  /** Số lượt lặp thêm sau khi chạy hết các bước (0–5). */
  repeat: number;
  steps: EscalationStep[];
  /** Tên các Route dùng policy này. */
  routes: string[];
  createdAt: string;
  updatedAt: string;
};

// ----------------------------------------------------------------------
// Incident (L3)

export type IncidentSeverity = 'sev1' | 'sev2' | 'sev3' | 'sev4';
export type IncidentStatus = 'investigating' | 'identified' | 'monitoring' | 'resolved';

/** Incident gắn trên Alert Group. */
export type IncidentRef = {
  id: string;
  number: number;
  title: string;
  status: IncidentStatus;
  severity: IncidentSeverity;
};

export type Incident = {
  id: string;
  number: number;
  title: string;
  severity: IncidentSeverity;
  status: IncidentStatus;
  /** Mô tả ảnh hưởng. */
  summary: string;
  commanderId: string | null;
  commanderName: string | null;
  /** Nơi gửi tin Telegram; `null` = không gửi. */
  destinationId: string | null;
  destinationName: string | null;
  declaredBy: string | null;
  declaredByName: string | null;
  declaredAt: string;
  /** Sự cố bắt đầu: nhóm gắn sớm nhất, sửa được trong postmortem. MTTA = declaredAt − startedAt. */
  startedAt: string;
  resolvedAt: string | null;
  updatedAt: string;
  postmortemStatus: 'none' | PostmortemStatus;
  groupCount: number;
  openGroupCount: number;
  firingGroupCount: number;
};

export type IncidentGroup = {
  id: string;
  number: number;
  title: string;
  status: GroupStatus;
  severity: Severity;
  firingCount: number;
  routeName: string | null;
  ownerName: string | null;
  lastAlertAt: string;
};

export type IncidentMessage = Omit<GroupMessage, 'state'> & {
  state: 'sent' | 'pending' | 'failed' | 'blocked';
};

/** Người hỗ trợ Incident (L3 giai đoạn 2). */
export type IncidentResponder = {
  userId: string;
  userName: string;
  telegramLinked: boolean;
  /** `user`: thêm theo người; `schedule`: người đang trực của lịch lúc thêm; `self`: tự tham gia. */
  via: 'user' | 'schedule' | 'self';
  scheduleName: string | null;
  addedByName: string | null;
  addedAt: string;
  joinedAt: string | null;
};

export type IncidentDetails = Incident & {
  groups: IncidentGroup[];
  responders: IncidentResponder[];
  /** Nhóm đang mở, chưa thuộc Incident mở, cùng `cluster` + `namespace` với một nhóm của Incident. */
  suggestedGroups: IncidentGroup[];
  timeline: TimelineEntry[];
  messages: IncidentMessage[];
};

// Sau sự cố (L3 giai đoạn 3)

export type PostmortemStatus = 'draft' | 'published';

/** Các ô văn bản của postmortem (Markdown thuần). */
export type PostmortemSections = {
  summary: string;
  impact: string;
  rootCause: string;
  whatWentWell: string;
  whatWentWrong: string;
};

export type PostmortemAction = {
  id: string;
  incidentId: string;
  incidentNumber: number;
  incidentTitle: string;
  title: string;
  ownerId: string | null;
  ownerName: string | null;
  /** `YYYY-MM-DD`. */
  dueDate: string | null;
  doneAt: string | null;
  /** Chưa xong và hạn trước hôm nay (giờ Việt Nam). */
  overdue: boolean;
  createdAt: string;
};

export type Postmortem = PostmortemSections & {
  incidentId: string;
  status: PostmortemStatus;
  createdByName: string | null;
  createdAt: string;
  updatedByName: string | null;
  updatedAt: string;
  publishedAt: string | null;
  actions: PostmortemAction[];
};

export type DurationStats = { avg: number | null; p50: number | null };

/** Thống kê một tháng (giờ Việt Nam, theo ngày khai báo). */
export type IncidentMonthStats = {
  /** `YYYY-MM`. */
  month: string;
  total: number;
  sev1: number;
  sev2: number;
  sev3: number;
  sev4: number;
  resolved: number;
  mttaSeconds: DurationStats;
  mttrSeconds: DurationStats;
  missingPostmortems: number;
};

/** Danh sách rút gọn người dùng đang hoạt động (mọi người đăng nhập xem được). */
export type UserOption = {
  id: string;
  name: string;
};
