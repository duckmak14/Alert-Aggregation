'use client';

import { useState } from 'react';

import Tab from '@mui/material/Tab';
import Card from '@mui/material/Card';
import Tabs from '@mui/material/Tabs';
import Stack from '@mui/material/Stack';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';
import InputAdornment from '@mui/material/InputAdornment';
import { DataGrid, GridColDef, GridPaginationModel } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';
import { useRouter } from 'src/routes/hooks';

import { useDebounce } from 'src/hooks/use-debounce';
import { useResponsive } from 'src/hooks/use-responsive';

import { fToNow } from 'src/utils/format-time';

import { useAlertGroups } from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { AlertGroup } from 'src/types/alerting';

import { StatusLabel, SeverityLabel } from '../labels';

// ----------------------------------------------------------------------

const TABS = [
  { value: 'open', label: 'Đang mở' },
  { value: 'firing', label: 'Firing' },
  { value: 'acknowledged', label: 'Acknowledged' },
  { value: 'snoozed', label: 'Snoozed' },
  { value: 'resolved', label: 'Resolved' },
  { value: 'all', label: 'Tất cả' },
];

const COLUMNS: GridColDef<AlertGroup>[] = [
  {
    field: 'number',
    headerName: '#',
    width: 70,
    renderCell: ({ value }) => `#${value}`,
  },
  {
    field: 'title',
    headerName: 'Alert Group',
    flex: 1,
    minWidth: 220,
    renderCell: ({ row }) => (
      <Stack sx={{ py: 1, lineHeight: 1.4, overflow: 'hidden' }}>
        <Typography variant="subtitle2" noWrap>
          {row.title}
        </Typography>
        {row.incident && row.incident.status !== 'resolved' && (
          <Label color="error" variant="soft" sx={{ alignSelf: 'flex-start', mb: 0.25 }}>
            INC-{row.incident.number} · {row.incident.severity.toUpperCase()}
          </Label>
        )}
        <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
          {[row.routeName, row.integrations.join(', ')].filter(Boolean).join(' · ')}
        </Typography>
      </Stack>
    ),
  },
  {
    field: 'status',
    headerName: 'Trạng thái',
    width: 130,
    renderCell: ({ row }) => <StatusLabel status={row.status} />,
  },
  {
    field: 'severity',
    headerName: 'Mức độ',
    width: 100,
    renderCell: ({ row }) => <SeverityLabel severity={row.severity} />,
  },
  {
    field: 'firingCount',
    headerName: 'Firing',
    width: 80,
    type: 'number',
    renderCell: ({ row }) => `${row.firingCount}/${row.alertCount}`,
  },
  { field: 'ownerName', headerName: 'Người nhận', width: 150 },
  {
    field: 'updatedAt',
    headerName: 'Cập nhật',
    width: 140,
    renderCell: ({ value }) => fToNow(value),
  },
];

export function AlertListView() {
  const settings = useSettingsContext();
  const router = useRouter();
  const mdUp = useResponsive('up', 'md');

  const [status, setStatus] = useState('open');
  const [severity, setSeverity] = useState('');
  const [search, setSearch] = useState('');
  const q = useDebounce(search, 400);
  const [pagination, setPagination] = useState<GridPaginationModel>({ page: 0, pageSize: 50 });

  const { groups, total, isLoading, error } = useAlertGroups({
    status,
    severity,
    q,
    page: pagination.page + 1,
    pageSize: pagination.pageSize,
  });

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Alert Group"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Alert Group' }]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card>
        <Tabs
          value={status}
          onChange={(_, value) => {
            setStatus(value);
            setPagination((p) => ({ ...p, page: 0 }));
          }}
          variant="scrollable"
          sx={{ px: 2.5, boxShadow: (theme) => `inset 0 -2px 0 0 ${theme.palette.divider}` }}
        >
          {TABS.map((tab) => (
            <Tab key={tab.value} value={tab.value} label={tab.label} />
          ))}
        </Tabs>

        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2} sx={{ p: 2.5 }}>
          <TextField
            fullWidth
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Tìm theo tiêu đề, #số, alertname, namespace, instance..."
            slotProps={{
              input: {
                startAdornment: (
                  <InputAdornment position="start">
                    <Iconify icon="eva:search-fill" sx={{ color: 'text.disabled' }} />
                  </InputAdornment>
                ),
              }
            }}
          />
          <TextField
            select
            label="Mức độ"
            value={severity}
            onChange={(e) => setSeverity(e.target.value)}
            sx={{ minWidth: 160 }}
          >
            <MenuItem value="">Tất cả</MenuItem>
            <MenuItem value="critical">critical</MenuItem>
            <MenuItem value="warning">warning</MenuItem>
            <MenuItem value="info">info</MenuItem>
          </TextField>
        </Stack>

        <DataGrid
          autoHeight
          rows={groups}
          columns={COLUMNS}
          rowCount={total}
          loading={isLoading}
          paginationMode="server"
          paginationModel={pagination}
          onPaginationModelChange={setPagination}
          pageSizeOptions={[25, 50, 100]}
          getRowHeight={() => 'auto'}
          disableRowSelectionOnClick
          disableColumnMenu
          columnVisibilityModel={{ ownerName: mdUp, updatedAt: mdUp, firingCount: mdUp }}
          onRowClick={({ row }) => router.push(paths.dashboard.alerts.details(row.id))}
          sx={{ border: 0, '& .MuiDataGrid-row': { cursor: 'pointer' } }}
          slots={{
            noRowsOverlay: () => (
              <EmptyContent
                title={error ? 'Không tải được dữ liệu' : 'Không có Alert Group nào'}
                description={error ? String(error?.message ?? '') : undefined}
              />
            ),
          }}
        />
      </Card>
    </Container>
  );
}
