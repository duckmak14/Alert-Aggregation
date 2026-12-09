'use client';

import Card from '@mui/material/Card';
import Container from '@mui/material/Container';

import { paths } from 'src/routes/paths';

import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

// ----------------------------------------------------------------------
// Khung trang quản lý nguồn: mỗi Alertmanager (cluster OpenShift, cụm VM) một dòng, kèm token webhook riêng.
// ----------------------------------------------------------------------

export function SourceListView() {
  const settings = useSettingsContext();

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Nguồn Alertmanager"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Nguồn Alertmanager' }]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card>
        <EmptyContent
          title="Chưa có nguồn nào"
          description="Thêm Alertmanager để nhận cảnh báo qua webhook."
          sx={{ py: 10 }}
        />
      </Card>
    </Container>
  );
}
