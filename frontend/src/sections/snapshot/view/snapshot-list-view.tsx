'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import { DataGrid, GridColDef, GridPaginationModel } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';

import { fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import { errorMessage, useSnapshots, replaySnapshot, getSnapshotBody, useIntegrations } from 'src/api/alerting';

import Label from 'src/components/label';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Snapshot } from 'src/types/alerting';

// ----------------------------------------------------------------------

const STATUS_COLOR = { pending: 'info', processed: 'success', failed: 'error' } as const;

export function SnapshotListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { integrations } = useIntegrations();

  const [status, setStatus] = useState('');
  const [integrationId, setIntegrationId] = useState('');
  const [pagination, setPagination] = useState<GridPaginationModel>({ page: 0, pageSize: 50 });
  const { snapshots, total, isLoading, mutate } = useSnapshots({
    status,
    integrationId,
    page: pagination.page + 1,
    pageSize: pagination.pageSize,
  });
  const [viewing, setViewing] = useState<{ id: number; body: string } | null>(null);

  const view = async (id: number) => {
    try {
      const res = await getSnapshotBody(id);
      let body = res.body;
      try {
        body = JSON.stringify(JSON.parse(res.body), null, 2);
      } catch {
        // body hỏng: hiện nguyên văn
      }
      setViewing({ id, body });
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    }
  };

  const replay = async (id: number) => {
    try {
      await replaySnapshot(id);
      enqueueSnackbar(`Đã đưa snapshot ${id} vào hàng xử lý lại`);
      setTimeout(() => mutate(), 1500);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    }
  };

  const columns: GridColDef<Snapshot>[] = [
    { field: 'id', headerName: 'ID', width: 80 },
    {
      field: 'receivedAt',
      headerName: 'Nhận lúc',
      width: 170,
      renderCell: ({ value }) => fDateTime(value, 'dd/MM HH:mm:ss'),
    },
    { field: 'integrationName', headerName: 'Integration', width: 160 },
    {
      field: 'groupKey',
      headerName: 'groupKey',
      flex: 1,
      minWidth: 200,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 1, minWidth: 0 }}>
          <Typography variant="body2" noWrap sx={{ fontFamily: 'monospace' }}>
            {row.groupKey ?? '—'}
          </Typography>
          {row.error && (
            <Typography variant="caption" color="error" sx={{ wordBreak: 'break-word' }}>
              {row.error}
            </Typography>
          )}
        </Stack>
      ),
    },
    { field: 'alertCount', headerName: 'Alert', width: 70, type: 'number' },
    {
      field: 'status',
      headerName: 'Trạng thái',
      width: 110,
      renderCell: ({ row }) => <Label color={STATUS_COLOR[row.status]}>{row.status}</Label>,
    },
    {
      field: 'actions',
      headerName: '',
      width: 170,
      sortable: false,
      renderCell: ({ row }) => (
        <Stack direction="row" spacing={1}>
          <Button size="small" onClick={() => view(row.id)}>
            Xem
          </Button>
          {isAdmin && row.status !== 'pending' && (
            <Button size="small" color="warning" onClick={() => replay(row.id)}>
              Xử lý lại
            </Button>
          )}
        </Stack>
      ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Snapshots"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Snapshots' }]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
        Mỗi lần Alertmanager gọi webhook được lưu nguyên văn trước khi xử lý (giữ 14 ngày). Snapshot lỗi không chặn các
        snapshot sau và có thể xử lý lại.
      </Typography>

      <Card>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2} sx={{ p: 2.5 }}>
          <TextField select label="Trạng thái" value={status} onChange={(e) => setStatus(e.target.value)} sx={{ minWidth: 160 }}>
            <MenuItem value="">Tất cả</MenuItem>
            <MenuItem value="pending">pending</MenuItem>
            <MenuItem value="processed">processed</MenuItem>
            <MenuItem value="failed">failed</MenuItem>
          </TextField>
          <TextField
            select
            label="Integration"
            value={integrationId}
            onChange={(e) => setIntegrationId(e.target.value)}
            sx={{ minWidth: 200 }}
          >
            <MenuItem value="">Tất cả</MenuItem>
            {integrations.map((i) => (
              <MenuItem key={i.id} value={i.id}>
                {i.name}
              </MenuItem>
            ))}
          </TextField>
        </Stack>

        <DataGrid
          autoHeight
          rows={snapshots}
          columns={columns}
          rowCount={total}
          loading={isLoading}
          paginationMode="server"
          paginationModel={pagination}
          onPaginationModelChange={setPagination}
          pageSizeOptions={[25, 50, 100]}
          getRowHeight={() => 'auto'}
          disableRowSelectionOnClick
          disableColumnMenu
          sx={{ border: 0 }}
          slots={{ noRowsOverlay: () => <EmptyContent title="Chưa nhận snapshot nào" /> }}
        />
      </Card>

      <Dialog open={!!viewing} onClose={() => setViewing(null)} fullWidth maxWidth="md">
        <DialogTitle>Snapshot {viewing?.id}</DialogTitle>
        <DialogContent>
          <Typography
            component="pre"
            variant="caption"
            sx={{ fontFamily: 'monospace', whiteSpace: 'pre-wrap', wordBreak: 'break-all', m: 0 }}
          >
            {viewing?.body}
          </Typography>
        </DialogContent>
        <DialogActions>
          <Button variant="contained" onClick={() => setViewing(null)}>
            Đóng
          </Button>
        </DialogActions>
      </Dialog>
    </Container>
  );
}
