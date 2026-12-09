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
            title: 'Danh sách cảnh báo',
            path: paths.dashboard.alerts.root,
            icon: icon('solar:bell-bing-bold-duotone'),
          },
        ],
      },
      {
        subheader: 'Cấu hình',
        items: [
          {
            title: 'Nguồn Alertmanager',
            path: paths.dashboard.sources,
            icon: icon('solar:server-square-bold-duotone'),
          },
        ],
      },
    ],
    []
  );
}
