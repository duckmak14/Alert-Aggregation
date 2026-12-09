'use client';

import Card from '@mui/material/Card';
import Container from '@mui/material/Container';
import { DataGrid, GridColDef } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';

import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

// ----------------------------------------------------------------------
// Khung bảng cảnh báo. Cột tạm theo payload webhook chuẩn của Alertmanager; chốt lại khi có format thật.
// ----------------------------------------------------------------------

const COLUMNS: GridColDef[] = [
  { field: 'status', headerName: 'Trạng thái', width: 120 },
  { field: 'severity', headerName: 'Mức độ', width: 110 },
  { field: 'alertname', headerName: 'Alert', flex: 1, minWidth: 200 },
  { field: 'source', headerName: 'Nguồn / Cluster', width: 180 },
  { field: 'target', headerName: 'Namespace / Instance', width: 200 },
  { field: 'startsAt', headerName: 'Bắt đầu', width: 170 },
];

export function AlertListView() {
  const settings = useSettingsContext();

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Danh sách cảnh báo"
        links={[
          { name: 'Tổng quan', href: paths.dashboard.root },
          { name: 'Danh sách cảnh báo' },
        ]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card sx={{ height: 600 }}>
        <DataGrid
          rows={[]}
          columns={COLUMNS}
          disableRowSelectionOnClick
          slots={{
            noRowsOverlay: () => <EmptyContent title="Chưa có cảnh báo" />,
          }}
        />
      </Card>
    </Container>
  );
}
