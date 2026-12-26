import useSWR from 'swr';

import axios, { fetcher, endpoints } from 'src/utils/axios';

import type {
  Page,
  Route,
  Channel,
  Summary,
  Silence,
  ApiToken,
  Snapshot,
  Incident,
  Severity,
  TotpSetup,
  UserAdmin,
  UserOption,
  AlertGroup,
  AuditEntry,
  Postmortem,
  Destination,
  Integration,
  OncallShifts,
  GroupCommand,
  RecoveryCodes,
  ApiTokenScope,
  IncidentStatus,
  OncallSchedule,
  OncallOverride,
  ChannelDelivery,
  IncidentDetails,
  CreatedApiToken,
  RouteTestResult,
  PostmortemAction,
  IncidentSeverity,
  EscalationPolicy,
  TelegramLinkCode,
  AlertGroupDetails,
  IncidentMonthStats,
  PostmortemSections,
  AlertmanagerStatus,
  WithTemporaryPassword,
} from 'src/types/alerting';

// ----------------------------------------------------------------------
// Giai đoạn 1 chưa có SSE: tự làm mới định kỳ.

const REFRESH = { refreshInterval: 15000, keepPreviousData: true };

function withQuery(url: string, params: Record<string, string | number | undefined | null>) {
  const query = new URLSearchParams();
  Object.entries(params).forEach(([key, value]) => {
    if (value !== undefined && value !== null && value !== '') query.set(key, String(value));
  });
  const qs = query.toString();
  return qs ? `${url}?${qs}` : url;
}

export type GroupFilters = {
  status?: string;
  severity?: string;
  q?: string;
  integrationId?: string;
  page?: number;
  pageSize?: number;
};

export function useAlertGroups(filters: GroupFilters) {
  const { data, isLoading, error, mutate } = useSWR<Page<AlertGroup>>(
    withQuery(endpoints.alertGroups.list, filters),
    fetcher,
    REFRESH
  );
  return { groups: data?.items ?? [], total: data?.total ?? 0, isLoading, error, mutate };
}

export function useAlertGroup(id: string) {
  const { data, isLoading, error, mutate } = useSWR<AlertGroupDetails>(
    endpoints.alertGroups.details(id),
    fetcher,
    REFRESH
  );
  return { group: data, isLoading, error, mutate };
}

export async function runGroupCommand(id: string, command: GroupCommand, body?: object) {
  const res = await axios.post<AlertGroupDetails>(endpoints.alertGroups.command(id, command), body ?? {});
  return res.data;
}

export function useSummary() {
  const { data, isLoading, error } = useSWR<Summary>(endpoints.alertGroups.summary, fetcher, REFRESH);
  return { summary: data, isLoading, error };
}

// ----------------------------------------------------------------------

export function useIntegrations() {
  const { data, isLoading, mutate } = useSWR<Integration[]>(endpoints.integrations.list, fetcher, REFRESH);
  return { integrations: data ?? [], isLoading, mutate };
}

export type IntegrationInput = {
  name: string;
  kind: string;
  cluster?: string;
  environment?: string;
  description?: string;
  staticLabels?: Record<string, string>;
  enabled?: boolean;
  /** Chuỗi rỗng = bỏ cấu hình. */
  alertmanagerUrl?: string;
  alertmanagerAuth?: 'none' | 'bearer';
  alertmanagerTokenKey?: string;
};

export async function createIntegration(input: IntegrationInput) {
  const res = await axios.post<{ integration: Integration; token: string }>(endpoints.integrations.list, input);
  return res.data;
}

export async function updateIntegration(id: string, input: Partial<IntegrationInput>) {
  const res = await axios.patch<Integration>(endpoints.integrations.details(id), input);
  return res.data;
}

export async function rotateIntegrationToken(id: string) {
  const res = await axios.post<{ integration: Integration; token: string }>(endpoints.integrations.rotateToken(id));
  return res.data;
}

export async function deleteIntegration(id: string) {
  await axios.delete(endpoints.integrations.details(id));
}

export async function testAlertmanager(id: string) {
  const res = await axios.post<AlertmanagerStatus>(endpoints.integrations.testAlertmanager(id));
  return res.data;
}

// ----------------------------------------------------------------------
// Silence trên Alertmanager (L2).

export function useSilences(params: { integrationId?: string; state?: 'active' | 'expired' | 'all' }) {
  const { data, isLoading, mutate } = useSWR<Silence[]>(
    withQuery(endpoints.silences.list, params),
    fetcher,
    REFRESH
  );
  return { silences: data ?? [], isLoading, mutate };
}

export type SilenceInput = {
  minutes?: number;
  until?: string;
  comment?: string;
};

export async function silenceGroup(id: string, input: SilenceInput) {
  await axios.post(endpoints.alertGroups.silence(id), input);
}

export async function unsilenceGroup(id: string) {
  await axios.post(endpoints.alertGroups.unsilence(id));
}

export async function expireSilence(integrationId: string, silenceId: string) {
  await axios.delete(endpoints.silences.details(integrationId, silenceId));
}

// ----------------------------------------------------------------------
// Incident (L3)

export function useIncidents(params: {
  status?: 'open' | 'resolved' | 'all';
  severity?: string;
  /** `missing`: SEV1 / SEV2 đã xử lý chưa có postmortem công bố. */
  postmortem?: 'missing';
  page?: number;
  pageSize?: number;
}) {
  const { data, isLoading, error, mutate } = useSWR<Page<Incident>>(
    withQuery(endpoints.incidents.list, params),
    fetcher,
    REFRESH
  );
  return { incidents: data?.items ?? [], total: data?.total ?? 0, isLoading, error, mutate };
}

export function useIncident(id: string) {
  const { data, isLoading, error, mutate } = useSWR<IncidentDetails>(endpoints.incidents.details(id), fetcher, REFRESH);
  return { incident: data, isLoading, error, mutate };
}

export type IncidentInput = {
  title: string;
  severity: IncidentSeverity;
  summary: string;
  status: IncidentStatus;
  commanderId: string;
  /** `null` = không gửi Telegram. */
  destinationId: string | null;
  alertGroupIds: string[];
};

export async function createIncident(input: Partial<Omit<IncidentInput, 'status'>>) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.list, input);
  return res.data;
}

export async function updateIncident(id: string, input: Partial<Omit<IncidentInput, 'alertGroupIds'>>) {
  const res = await axios.patch<IncidentDetails>(endpoints.incidents.details(id), input);
  return res.data;
}

/** Cập nhật tình hình (gửi Telegram); kèm `status` thì đổi trạng thái luôn. */
export async function postIncidentUpdate(id: string, text: string, status?: IncidentStatus) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.updates(id), { text, status });
  return res.data;
}

/** Ghi chú nội bộ, không gửi Telegram. */
export async function addIncidentNote(id: string, text: string) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.notes(id), { text });
  return res.data;
}

export async function attachIncidentGroups(id: string, alertGroupIds: string[]) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.groups(id), { alertGroupIds });
  return res.data;
}

export async function detachIncidentGroup(id: string, groupId: string) {
  const res = await axios.delete<IncidentDetails>(endpoints.incidents.group(id, groupId));
  return res.data;
}

export async function deleteIncident(id: string) {
  await axios.delete(endpoints.incidents.details(id));
}

/** Thêm người hỗ trợ: theo người (`userId`) hoặc người đang trực của lịch (`scheduleId`). */
export async function addIncidentResponder(id: string, target: { userId: string } | { scheduleId: string }) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.responders(id), target);
  return res.data;
}

export async function removeIncidentResponder(id: string, userId: string) {
  const res = await axios.delete<IncidentDetails>(endpoints.incidents.responder(id, userId));
  return res.data;
}

export async function joinIncident(id: string) {
  const res = await axios.post<IncidentDetails>(endpoints.incidents.join(id));
  return res.data;
}

// ----------------------------------------------------------------------
// Sau sự cố (L3 giai đoạn 3)

/** Postmortem của Incident; `null` khi chưa có (API trả 404). */
export function usePostmortem(id: string) {
  const { data, isLoading, error, mutate } = useSWR<Postmortem | null>(
    endpoints.incidents.postmortem(id),
    async (url: string) => {
      try {
        return await fetcher(url);
      } catch (e) {
        if ((e as { status?: number })?.status === 404) return null;
        throw e;
      }
    },
    REFRESH
  );
  return { postmortem: data, isLoading, error, mutate };
}

/** Tạo / sửa postmortem; chỉ gửi các ô cần đổi. `startedAt`: thời điểm sự cố bắt đầu (ISO). */
export async function savePostmortem(id: string, input: Partial<PostmortemSections> & { startedAt?: string }) {
  const res = await axios.put<Postmortem>(endpoints.incidents.postmortem(id), input);
  return res.data;
}

export async function setPostmortemPublished(id: string, published: boolean) {
  const res = await axios.post<Postmortem>(endpoints.incidents.postmortemCommand(id, published ? 'publish' : 'unpublish'));
  return res.data;
}

/** Tải file `INC-N-postmortem.md`. */
export async function downloadPostmortemMarkdown(id: string, number: number) {
  const res = await axios.get<Blob>(endpoints.incidents.postmortemMarkdown(id), { responseType: 'blob' });
  const url = URL.createObjectURL(res.data);
  const a = document.createElement('a');
  a.href = url;
  a.download = `INC-${number}-postmortem.md`;
  a.click();
  URL.revokeObjectURL(url);
}

export type PostmortemActionInput = { title: string; ownerId: string | null; dueDate: string | null };

export async function addPostmortemAction(id: string, input: PostmortemActionInput) {
  const res = await axios.post<Postmortem>(endpoints.incidents.postmortemActions(id), input);
  return res.data;
}

export async function updatePostmortemAction(actionId: string, input: Partial<PostmortemActionInput> & { done?: boolean }) {
  const res = await axios.patch<PostmortemAction>(endpoints.postmortemActions.details(actionId), input);
  return res.data;
}

export async function deletePostmortemAction(actionId: string) {
  await axios.delete(endpoints.postmortemActions.details(actionId));
}

export function usePostmortemActions(params: { owner?: 'me' | 'all'; status?: 'open' | 'overdue' | 'done' | 'all' }) {
  const { data, isLoading, mutate } = useSWR<PostmortemAction[]>(
    withQuery(endpoints.postmortemActions.list, params),
    fetcher,
    REFRESH
  );
  return { actions: data ?? [], isLoading, mutate };
}

export function useIncidentStats(months: number) {
  const { data, isLoading } = useSWR<IncidentMonthStats[]>(
    withQuery(endpoints.incidents.stats, { months }),
    fetcher,
    REFRESH
  );
  return { stats: data ?? [], isLoading };
}

// ----------------------------------------------------------------------

export function useRoutes() {
  const { data, isLoading, mutate } = useSWR<Route[]>(endpoints.routes.list, fetcher, REFRESH);
  return { routes: data ?? [], isLoading, mutate };
}

export type RouteInput = {
  name: string;
  position: number;
  matchers: string[];
  groupBy: string[];
  reopenWindowMinutes: number;
  enabled: boolean;
  /** `[]` = không gửi Telegram. Tối đa 5, theo thứ tự. */
  destinationIds: string[];
  /** `[]` = không gửi qua Email / Webhook. Tối đa 10. */
  channelIds: string[];
  /** `null` = tắt. */
  ackTimeoutMinutes: number | null;
  /** `null` = tắt. */
  reminderMinutes: number | null;
  /** `null` = không gắn lịch trực. */
  oncallScheduleId: string | null;
  /** `null` = không escalation. */
  escalationPolicyId: string | null;
};

export async function saveRoute(id: string | null, input: Partial<RouteInput>) {
  const res = id
    ? await axios.patch<Route>(endpoints.routes.details(id), input)
    : await axios.post<Route>(endpoints.routes.list, input);
  return res.data;
}

export async function deleteRoute(id: string) {
  await axios.delete(endpoints.routes.details(id));
}

export async function testRoute(labels: Record<string, string>) {
  const res = await axios.post<RouteTestResult>(endpoints.routes.test, { labels });
  return res.data;
}

// ----------------------------------------------------------------------

export function useSnapshots(filters: { status?: string; integrationId?: string; page?: number; pageSize?: number }) {
  const { data, isLoading, mutate } = useSWR<Page<Snapshot>>(
    withQuery(endpoints.snapshots.list, filters),
    fetcher,
    REFRESH
  );
  return { snapshots: data?.items ?? [], total: data?.total ?? 0, isLoading, mutate };
}

export async function getSnapshotBody(id: number) {
  const res = await axios.get<Snapshot & { body: string }>(endpoints.snapshots.details(id));
  return res.data;
}

export async function replaySnapshot(id: number) {
  const res = await axios.post<Snapshot>(endpoints.snapshots.replay(id));
  return res.data;
}

// ----------------------------------------------------------------------

export function useDestinations() {
  const { data, isLoading, mutate } = useSWR<Destination[]>(endpoints.destinations.list, fetcher, REFRESH);
  return { destinations: data ?? [], isLoading, mutate };
}

export type DestinationInput = {
  name: string;
  chatId: number;
  messageThreadId: number | null;
  enabled: boolean;
  stormThreshold: number;
  stormWindowMinutes: number;
  minSeverity: Severity;
};

export async function saveDestination(id: string | null, input: Partial<DestinationInput>) {
  const res = id
    ? await axios.patch<Destination>(endpoints.destinations.details(id), input)
    : await axios.post<Destination>(endpoints.destinations.list, input);
  return res.data;
}

export async function deleteDestination(id: string) {
  await axios.delete(endpoints.destinations.details(id));
}

/** Gửi tin thử ngay; lỗi Telegram trả về qua `message`. */
export async function testDestination(id: string) {
  const res = await axios.post<{ messageId: number }>(endpoints.destinations.test(id));
  return res.data;
}

// ----------------------------------------------------------------------
// Kênh gửi ra ngoài: Email / Webhook.
// ----------------------------------------------------------------------

export function useChannels() {
  const { data, isLoading, mutate } = useSWR<Channel[]>(endpoints.channels.list, fetcher, REFRESH);
  return { channels: data ?? [], isLoading, mutate };
}

export type ChannelInput = {
  name: string;
  kind: 'email' | 'webhook';
  /** email: `{ to: [...] }`; webhook: `{ url }`. */
  config: { to?: string[]; url?: string };
  /** `undefined` = giữ; `null` = xoá; chuỗi = đặt mới (chỉ webhook). */
  secret?: string | null;
  minSeverity: Severity;
  enabled: boolean;
};

export async function saveChannel(id: string | null, input: Partial<ChannelInput>) {
  const res = id
    ? await axios.patch<Channel>(endpoints.channels.details(id), input)
    : await axios.post<Channel>(endpoints.channels.list, input);
  return res.data;
}

export async function deleteChannel(id: string) {
  await axios.delete(endpoints.channels.details(id));
}

/** Gửi tin thử ngay; lỗi gửi trả về qua `message`. */
export async function testChannel(id: string) {
  const res = await axios.post<{ ok: boolean }>(endpoints.channels.test(id));
  return res.data;
}

export async function retryChannelFailed(id: string) {
  const res = await axios.post<{ requeued: number }>(endpoints.channels.retryFailed(id));
  return res.data;
}

export function useGroupDeliveries(groupId: string) {
  const { data, isLoading, mutate } = useSWR<ChannelDelivery[]>(
    endpoints.channels.deliveries(groupId),
    fetcher,
    REFRESH
  );
  return { deliveries: data ?? [], isLoading, mutate };
}

// ----------------------------------------------------------------------
// Lịch trực (L2).

export function useOncallSchedules() {
  const { data, isLoading, mutate } = useSWR<OncallSchedule[]>(endpoints.oncall.schedules, fetcher, REFRESH);
  return { schedules: data ?? [], isLoading, mutate };
}

export function useOncallShifts(id: string | null, days = 14) {
  const { data, isLoading, mutate } = useSWR<OncallShifts>(
    id ? withQuery(endpoints.oncall.shifts(id), { days }) : null,
    fetcher,
    REFRESH
  );
  return { shifts: data?.shifts ?? [], overrides: data?.overrides ?? [], isLoading, mutate };
}

export type OncallScheduleInput = {
  name: string;
  memberIds: string[];
  shiftDays: number;
  /** "HH:MM", giờ Việt Nam. */
  handoffTime: string;
  /** "YYYY-MM-DD", giờ Việt Nam. */
  startDate: string;
};

export async function saveOncallSchedule(id: string | null, input: Partial<OncallScheduleInput>) {
  const res = id
    ? await axios.patch<OncallSchedule>(endpoints.oncall.schedule(id), input)
    : await axios.post<OncallSchedule>(endpoints.oncall.schedules, input);
  return res.data;
}

export async function deleteOncallSchedule(id: string) {
  await axios.delete(endpoints.oncall.schedule(id));
}

export type OncallOverrideInput = {
  /** Bỏ trống: chính mình. Chỉ Admin chọn người khác. */
  userId?: string;
  startsAt: string;
  endsAt: string;
};

export async function createOncallOverride(scheduleId: string, input: OncallOverrideInput) {
  const res = await axios.post<OncallOverride>(endpoints.oncall.overrides(scheduleId), input);
  return res.data;
}

export async function deleteOncallOverride(id: string) {
  await axios.delete(endpoints.oncall.override(id));
}

// ----------------------------------------------------------------------
// Escalation policy (L2).

export function useEscalationPolicies() {
  const { data, isLoading, mutate } = useSWR<EscalationPolicy[]>(endpoints.oncall.policies, fetcher, REFRESH);
  return { policies: data ?? [], isLoading, mutate };
}

export type EscalationStepInput = {
  scheduleId?: string;
  userId?: string;
  waitMinutes: number;
};

export type EscalationPolicyInput = {
  name: string;
  repeat: number;
  steps: EscalationStepInput[];
};

export async function saveEscalationPolicy(id: string | null, input: Partial<EscalationPolicyInput>) {
  const res = id
    ? await axios.patch<EscalationPolicy>(endpoints.oncall.policy(id), input)
    : await axios.post<EscalationPolicy>(endpoints.oncall.policies, input);
  return res.data;
}

export async function deleteEscalationPolicy(id: string) {
  await axios.delete(endpoints.oncall.policy(id));
}

// ----------------------------------------------------------------------
// Liên kết Telegram của chính mình (nút thao tác dưới tin gốc).

export function useTelegramLinked() {
  const { data, isLoading, mutate } = useSWR<{ telegramLinked?: boolean }>(endpoints.auth.me, fetcher);
  return { linked: data?.telegramLinked ?? false, isLoading, mutate };
}

export async function createTelegramLink() {
  const res = await axios.post<TelegramLinkCode>(endpoints.auth.telegramLink);
  return res.data;
}

export async function deleteTelegramLink() {
  await axios.delete(endpoints.auth.telegramLink);
}

// ----------------------------------------------------------------------
// Personal Access Token của chính mình (gọi API từ script).

export type ApiTokenInput = { name: string; scope: ApiTokenScope; expiresInDays: number };

/** Chỉ tải khi `enabled` (hộp thoại đang mở). */
export function useApiTokens(enabled: boolean) {
  const { data, isLoading, error, mutate } = useSWR<ApiToken[]>(
    enabled ? endpoints.tokens.list : null,
    fetcher
  );
  return { tokens: data ?? [], isLoading, error, mutate };
}

export async function createApiToken(input: ApiTokenInput) {
  const res = await axios.post<CreatedApiToken>(endpoints.tokens.list, input);
  return res.data;
}

export async function revokeApiToken(id: string) {
  await axios.delete(endpoints.tokens.revoke(id));
}

// ----------------------------------------------------------------------
// Quản lý người dùng (Admin).

export type AuditFilters = {
  actorId?: string;
  targetType?: string;
  targetId?: string;
  from?: string;
  to?: string;
  page?: number;
  pageSize?: number;
};

/** Audit log (Admin). `enabled = false`: không gọi API. */
export function useAuditLog(filters: AuditFilters, enabled: boolean) {
  const { data, isLoading } = useSWR<Page<AuditEntry>>(
    enabled ? withQuery(endpoints.auditLog, filters) : null,
    fetcher,
    REFRESH
  );
  return { entries: data?.items ?? [], total: data?.total ?? 0, isLoading };
}

/** Danh sách rút gọn người dùng đang hoạt động, cho mọi người đăng nhập (chọn Chỉ huy / người hỗ trợ). */
export function useUserOptions() {
  const { data, isLoading } = useSWR<UserOption[]>(endpoints.users.options, fetcher, REFRESH);
  return { users: data ?? [], isLoading };
}

/** `enabled = false` (không phải Admin): không gọi API, tránh 403. */
export function useUsers(enabled: boolean) {
  const { data, isLoading, mutate } = useSWR<UserAdmin[]>(enabled ? endpoints.users.list : null, fetcher, REFRESH);
  return { users: data ?? [], isLoading, mutate };
}

export type UserInput = {
  email: string;
  displayName: string;
  roles: string[];
  disabled: boolean;
};

/** Tạo tài khoản: trả mật khẩu tạm (một lần). */
export async function createUser(input: Pick<UserInput, 'email' | 'displayName' | 'roles'>) {
  const res = await axios.post<WithTemporaryPassword>(endpoints.users.list, input);
  return res.data;
}

export async function updateUser(id: string, input: Partial<Omit<UserInput, 'email'>>) {
  const res = await axios.patch<UserAdmin>(endpoints.users.details(id), input);
  return res.data;
}

/** Đặt lại mật khẩu: trả mật khẩu tạm mới (một lần). */
export async function resetUserPassword(id: string) {
  const res = await axios.post<WithTemporaryPassword>(endpoints.users.resetPassword(id));
  return res.data;
}

/** Gỡ xác thực 2 lớp của người khác (mất điện thoại lẫn mã khôi phục). */
export async function resetUserTotp(id: string) {
  const res = await axios.post<UserAdmin>(endpoints.users.resetTotp(id));
  return res.data;
}

// ----------------------------------------------------------------------
// Xác thực 2 lớp của chính mình.

export async function setupTotp() {
  const res = await axios.post<TotpSetup>(endpoints.totp.setup);
  return res.data;
}

export async function enableTotp(code: string) {
  const res = await axios.post<RecoveryCodes>(endpoints.totp.enable, { code });
  return res.data.recoveryCodes;
}

/** `code`: mã 6 số hoặc một mã khôi phục. */
export async function disableTotp(password: string, code: string) {
  await axios.post(endpoints.totp.disable, { password, code });
}

export async function regenerateRecoveryCodes(code: string) {
  const res = await axios.post<RecoveryCodes>(endpoints.totp.recoveryCodes, { code });
  return res.data.recoveryCodes;
}

// ----------------------------------------------------------------------

/** "k=v" mỗi dòng ⇄ object. */
export function parseLabelLines(text: string): Record<string, string> {
  const labels: Record<string, string> = {};
  text
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .forEach((line) => {
      const index = line.indexOf('=');
      if (index > 0) labels[line.slice(0, index).trim()] = line.slice(index + 1).trim().replace(/^"|"$/g, '');
    });
  return labels;
}

export function toLabelLines(labels: Record<string, string>) {
  return Object.entries(labels)
    .map(([k, v]) => `${k}=${v}`)
    .join('\n');
}

export function errorMessage(error: unknown) {
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object' && 'message' in error) return String((error as { message: unknown }).message);
  return 'Có lỗi xảy ra.';
}
