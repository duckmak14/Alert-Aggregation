import { useMemo } from 'react';

import { paths } from 'src/routes/paths';

import { CONFIG } from 'src/config-global';
import { useAuthContext } from 'src/auth/hooks';

import Iconify from 'src/components/iconify';

// ----------------------------------------------------------------------

const icon = (name: string) => <Iconify icon={name} width={24} />;

export function useNavData() {
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');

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
          {
            title: 'Incidents',
            path: paths.dashboard.incidents.root,
            icon: icon('solar:danger-triangle-bold-duotone'),
          },
          {
            title: CONFIG.showOncallSchedules ? 'Lịch trực' : 'Escalation',
            path: paths.dashboard.oncall,
            icon: icon('solar:calendar-bold-duotone'),
          },
          {
            title: 'Silences',
            path: paths.dashboard.silences,
            icon: icon('solar:bell-off-bold-duotone'),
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
            title: 'Kênh gửi',
            path: paths.dashboard.channels,
            icon: icon('solar:bell-bold-duotone'),
          },
          {
            title: 'Snapshots',
            path: paths.dashboard.snapshots,
            icon: icon('solar:inbox-in-bold-duotone'),
          },
          // Chỉ Admin quản lý tài khoản (backend cũng chặn API).
          ...(isAdmin
            ? [
                {
                  title: 'Người dùng',
                  path: paths.dashboard.users,
                  icon: icon('solar:users-group-rounded-bold-duotone'),
                },
                {
                  title: 'Nhật ký',
                  path: paths.dashboard.audit,
                  icon: icon('solar:history-bold-duotone'),
                },
              ]
            : []),
        ],
      },
    ],
    [isAdmin]
  );
}
