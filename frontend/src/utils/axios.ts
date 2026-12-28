import axios, { AxiosRequestConfig } from 'axios';

import { HOST_API } from 'src/config-global';

// ----------------------------------------------------------------------

const axiosInstance = axios.create({ baseURL: HOST_API });

axiosInstance.interceptors.response.use(
  (res) => res,
  (error) => {
    // Token hết hạn / bị thu hồi giữa phiên → về trang đăng nhập.
    if (
      typeof window !== 'undefined' &&
      error?.response?.status === 401 &&
      sessionStorage.getItem('accessToken') &&
      !window.location.pathname.startsWith('/auth/')
    ) {
      sessionStorage.removeItem('accessToken');
      delete axiosInstance.defaults.headers.common.Authorization;
      window.location.href = '/auth/login';
    }
    return Promise.reject(error?.response?.data ?? error?.message ?? 'Something went wrong');
  }
);

export default axiosInstance;

// ----------------------------------------------------------------------

export const fetcher = async (args: string | [string, AxiosRequestConfig]) => {
  const [url, config] = Array.isArray(args) ? args : [args];
  const res = await axiosInstance.get(url, { ...config });
  return res.data;
};

// ----------------------------------------------------------------------

export const endpoints = {
  auth: {
    me: '/api/auth/me',
    telegramLink: '/api/me/telegram-link',
    password: '/api/me/password',
    login: '/api/auth/login',
  },
  totp: {
    setup: '/api/me/totp/setup',
    enable: '/api/me/totp/enable',
    disable: '/api/me/totp/disable',
    recoveryCodes: '/api/me/totp/recovery-codes',
  },
  tokens: {
    list: '/api/me/tokens',
    revoke: (id: string) => `/api/me/tokens/${id}`,
  },
  alertGroups: {
    list: '/api/alert-groups',
    summary: '/api/alert-groups/summary',
    details: (id: string) => `/api/alert-groups/${id}`,
    command: (id: string, command: string) => `/api/alert-groups/${id}/${command}`,
    silence: (id: string) => `/api/alert-groups/${id}/silence`,
    unsilence: (id: string) => `/api/alert-groups/${id}/unsilence`,
  },
  incidents: {
    list: '/api/incidents',
    details: (id: string) => `/api/incidents/${id}`,
    updates: (id: string) => `/api/incidents/${id}/updates`,
    notes: (id: string) => `/api/incidents/${id}/notes`,
    groups: (id: string) => `/api/incidents/${id}/groups`,
    group: (id: string, groupId: string) => `/api/incidents/${id}/groups/${groupId}`,
    responders: (id: string) => `/api/incidents/${id}/responders`,
    responder: (id: string, userId: string) => `/api/incidents/${id}/responders/${userId}`,
    join: (id: string) => `/api/incidents/${id}/join`,
    stats: '/api/incidents/stats',
    postmortem: (id: string) => `/api/incidents/${id}/postmortem`,
    postmortemMarkdown: (id: string) => `/api/incidents/${id}/postmortem.md`,
    postmortemCommand: (id: string, command: 'publish' | 'unpublish') => `/api/incidents/${id}/postmortem/${command}`,
    postmortemActions: (id: string) => `/api/incidents/${id}/postmortem/actions`,
  },
  postmortemActions: {
    list: '/api/postmortem-actions',
    details: (id: string) => `/api/postmortem-actions/${id}`,
  },
  silences: {
    list: '/api/silences',
    details: (integrationId: string, silenceId: string) => `/api/silences/${integrationId}/${silenceId}`,
  },
  integrations: {
    list: '/api/integrations',
    details: (id: string) => `/api/integrations/${id}`,
    rotateToken: (id: string) => `/api/integrations/${id}/rotate-token`,
    testAlertmanager: (id: string) => `/api/integrations/${id}/test-alertmanager`,
  },
  routes: {
    list: '/api/routes',
    test: '/api/routes/test',
    details: (id: string) => `/api/routes/${id}`,
  },
  snapshots: {
    list: '/api/snapshots',
    details: (id: number) => `/api/snapshots/${id}`,
    replay: (id: number) => `/api/snapshots/${id}/replay`,
  },
  auditLog: '/api/audit-log',
  users: {
    list: '/api/users',
    options: '/api/users/options',
    details: (id: string) => `/api/users/${id}`,
    resetPassword: (id: string) => `/api/users/${id}/reset-password`,
    resetTotp: (id: string) => `/api/users/${id}/reset-totp`,
  },
  oncall: {
    schedules: '/api/oncall/schedules',
    schedule: (id: string) => `/api/oncall/schedules/${id}`,
    shifts: (id: string) => `/api/oncall/schedules/${id}/shifts`,
    overrides: (id: string) => `/api/oncall/schedules/${id}/overrides`,
    override: (id: string) => `/api/oncall/overrides/${id}`,
    policies: '/api/escalation-policies',
    policy: (id: string) => `/api/escalation-policies/${id}`,
  },
  destinations: {
    list: '/api/destinations',
    details: (id: string) => `/api/destinations/${id}`,
    test: (id: string) => `/api/destinations/${id}/test`,
  },
  channels: {
    list: '/api/channels',
    details: (id: string) => `/api/channels/${id}`,
    test: (id: string) => `/api/channels/${id}/test`,
    retryFailed: (id: string) => `/api/channels/${id}/retry-failed`,
    deliveries: (groupId: string) => `/api/alert-groups/${groupId}/deliveries`,
  },
};
