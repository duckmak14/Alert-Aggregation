import { useMemo } from 'react';

import { paths } from 'src/routes/paths';

import Iconify from 'src/components/iconify';

// ----------------------------------------------------------------------

const icon = (name: string) => <Iconify icon={name} width={24} />;

export function useNavData() {
  return useMemo(
    () => [
      {
        subheader: 'Cảnh báo',
        items: [
          {
            title: 'Tổng quan',
            path: paths.dashboard.root,
            icon: icon('solar:chart-square-bold-duotone'),
          },
          {
            title: 'Alert Group',
            path: paths.dashboard.alerts.root,
            icon: icon('solar:bell-bing-bold-duotone'),
          },
        ],
      },
      {
        subheader: 'Cấu hình',
        items: [
          {
            title: 'Integrations',
            path: paths.dashboard.integrations,
            icon: icon('solar:server-square-bold-duotone'),
          },
          {
            title: 'Routes',
            path: paths.dashboard.routes,
            icon: icon('solar:routing-2-bold-duotone'),
          },
          {
            title: 'Destinations',
            path: paths.dashboard.destinations,
            icon: icon('solar:plain-2-bold-duotone'),
          },
          {
            title: 'Snapshots',
            path: paths.dashboard.snapshots,
            icon: icon('solar:inbox-in-bold-duotone'),
          },
        ],
      },
    ],
    []
  );
}
