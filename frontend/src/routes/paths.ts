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
    sources: `${ROOTS.DASHBOARD}/sources`,
  },
};
