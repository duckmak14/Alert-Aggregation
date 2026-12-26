// ----------------------------------------------------------------------

const ROOTS = {
  AUTH: '/auth',
  DASHBOARD: '/dashboard',
};

// ----------------------------------------------------------------------

export const paths = {
  page403: '/error/403',
  page404: '/error/404',
  page500: '/error/500',
  // AUTH
  auth: {
    login: `${ROOTS.AUTH}/login`,
  },
  // DASHBOARD
  dashboard: {
    root: ROOTS.DASHBOARD,
    alerts: {
      root: `${ROOTS.DASHBOARD}/alerts`,
      details: (id: string) => `${ROOTS.DASHBOARD}/alerts/${id}`,
    },
    incidents: {
      root: `${ROOTS.DASHBOARD}/incidents`,
      details: (id: string) => `${ROOTS.DASHBOARD}/incidents/${id}`,
      postmortem: (id: string) => `${ROOTS.DASHBOARD}/incidents/${id}/postmortem`,
      stats: `${ROOTS.DASHBOARD}/incidents/stats`,
    },
    integrations: `${ROOTS.DASHBOARD}/integrations`,
    routes: `${ROOTS.DASHBOARD}/routes`,
    snapshots: `${ROOTS.DASHBOARD}/snapshots`,
    destinations: `${ROOTS.DASHBOARD}/destinations`,
    channels: `${ROOTS.DASHBOARD}/channels`,
    users: `${ROOTS.DASHBOARD}/users`,
    audit: `${ROOTS.DASHBOARD}/audit`,
    oncall: `${ROOTS.DASHBOARD}/oncall`,
    silences: `${ROOTS.DASHBOARD}/silences`,
  },
};
