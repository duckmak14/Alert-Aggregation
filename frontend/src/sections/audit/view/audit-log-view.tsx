'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Alert from '@mui/material/Alert';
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
import { useUsers, useAuditLog } from 'src/api/alerting';

import Label from 'src/components/label';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { AuditEntry } from 'src/types/alerting';

import {
  AUDIT_SOURCES,
  auditActionLabel,
  formatAuditValue,
  AUDIT_TARGET_TYPES,
  summarizeAuditChanges,
} from '../labels';

// ----------------------------------------------------------------------

/** "2026-12-15" (giờ máy) → ISO đầu ngày; `endOfDay` → đầu ngày hôm sau (lọc `to` là mốc không gồm). */
function dayToIso(day: string, endOfDay = false) {
  if (!day) return undefined;
  const d = new Date(`${day}T00:00:00`);
  if (endOfDay) d.setDate(d.getDate() + 1);
  return d.toISOString();
}

export function AuditLogView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');

  const [actorId, setActorId] = useState('');
  const [targetType, setTargetType] = useState('');
  const [fromDay, setFromDay] = useState('');
  const [toDay, setToDay] = useState('');
  const [pagination, setPagination] = useState<GridPaginationModel>({ page: 0, pageSize: 50 });
  const [viewing, setViewing] = useState<AuditEntry | null>(null);

  const { users } = useUsers(isAdmin);
  const { entries, total, isLoading } = useAuditLog(
    {
      actorId,
      targetType,
      from: dayToIso(fromDay),
      to: dayToIso(toDay, true),
      page: pagination.page + 1,
      pageSize: pagination.pageSize,
    },
    isAdmin
  );
  const resetPage = () => setPagination((p) => ({ ...p, page: 0 }));

  const columns: GridColDef<AuditEntry>[] = [
    { field: 'at', headerName: 'Thời gian', width: 140, renderCell: ({ row }) => fDateTime(row.at) },
    {
      field: 'actorLabel',
      headerName: 'Người làm',
      width: 190,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 0.5 }}>
          <Typography variant="body2">{row.actorLabel || '—'}</Typography>
          {AUDIT_SOURCES[row.source] && (
            <Typography variant="caption" sx={{ color: 'text.secondary' }}>
              {AUDIT_SOURCES[row.source]}
            </Typography>
          )}
        </Stack>
      ),
    },
    {
      field: 'action',
      headerName: 'Hành động',
      width: 170,
      renderCell: ({ row }) =>
        row.action === 'auth.login_failed' ? (
          <Label color="error">{auditActionLabel(row.action)}</Label>
        ) : (
          auditActionLabel(row.action)
        ),
    },
    {
      field: 'targetLabel',
      headerName: 'Đối tượng',
      width: 180,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 0.5 }}>
          <Typography variant="body2">{row.targetLabel ?? '—'}</Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            {AUDIT_TARGET_TYPES[row.targetType] ?? row.targetType}
          </Typography>
        </Stack>
      ),
    },
    {
      field: 'changes',
      headerName: 'Thay đổi',
      flex: 1,
      minWidth: 220,
      sortable: false,
      renderCell: ({ row }) => (
        <Typography variant="body2" sx={{ color: 'text.secondary', wordBreak: 'break-word' }}>
          {summarizeAuditChanges(row.action, row.changes)}
        </Typography>
      ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Nhật ký"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Nhật ký' }]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      {!isAdmin ? (
        <Alert severity="info">Chỉ Admin xem nhật ký.</Alert>
      ) : (
        <>
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
            Ai đổi cấu hình, tài khoản, và các lần đăng nhập (giữ 365 ngày). Thao tác trên Alert Group (ack, snooze,
            resolve) xem ở timeline của từng nhóm. Không ghi token, mật khẩu.
          </Typography>

          <Card>
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2} sx={{ p: 2.5 }}>
              <TextField
                select
                label="Người làm"
                value={actorId}
                onChange={(e) => {
                  setActorId(e.target.value);
                  resetPage();
                }}
                sx={{ minWidth: 220 }}
              >
                <MenuItem value="">Tất cả</MenuItem>
                {users.map((u) => (
                  <MenuItem key={u.id} value={u.id}>
                    {u.email}
                  </MenuItem>
                ))}
              </TextField>
              <TextField
                select
                label="Loại đối tượng"
                value={targetType}
                onChange={(e) => {
                  setTargetType(e.target.value);
                  resetPage();
                }}
                sx={{ minWidth: 180 }}
              >
                <MenuItem value="">Tất cả</MenuItem>
                {Object.entries(AUDIT_TARGET_TYPES).map(([value, text]) => (
                  <MenuItem key={value} value={value}>
                    {text}
                  </MenuItem>
                ))}
              </TextField>
              <TextField
                type="date"
                label="Từ ngày"
                value={fromDay}
                onChange={(e) => {
                  setFromDay(e.target.value);
                  resetPage();
                }}
                slotProps={{ inputLabel: { shrink: true } }}
              />
              <TextField
                type="date"
                label="Đến ngày"
                value={toDay}
                onChange={(e) => {
                  setToDay(e.target.value);
                  resetPage();
                }}
                slotProps={{ inputLabel: { shrink: true } }}
              />
            </Stack>

            <DataGrid
              autoHeight
              rows={entries}
              columns={columns}
              rowCount={total}
              loading={isLoading}
              paginationMode="server"
              paginationModel={pagination}
              onPaginationModelChange={setPagination}
              pageSizeOptions={[25, 50, 100]}
              getRowHeight={() => 'auto'}
              onRowClick={({ row }) => setViewing(row)}
              disableRowSelectionOnClick
              disableColumnMenu
              sx={{ border: 0, '& .MuiDataGrid-row': { cursor: 'pointer' }, '& .MuiDataGrid-cell': { py: 1 } }}
              slots={{ noRowsOverlay: () => <EmptyContent title="Chưa có nhật ký" /> }}
            />
          </Card>
        </>
      )}

      <Dialog open={!!viewing} onClose={() => setViewing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{viewing && auditActionLabel(viewing.action)}</DialogTitle>
        <DialogContent>
          {viewing && (
            <Stack spacing={1.5}>
              <Typography variant="body2">
                {fDateTime(viewing.at)} · {viewing.actorLabel || '—'}
                {AUDIT_SOURCES[viewing.source] && ` (${AUDIT_SOURCES[viewing.source]})`}
              </Typography>
              <Typography variant="body2">
                {AUDIT_TARGET_TYPES[viewing.targetType] ?? viewing.targetType}: <b>{viewing.targetLabel ?? '—'}</b>
              </Typography>
              {Object.entries(viewing.changes).map(([key, change]) => (
                <Stack key={key} sx={{ p: 1.5, borderRadius: 1, bgcolor: 'background.neutral' }}>
                  <Typography variant="subtitle2">{key}</Typography>
                  {viewing.action === 'auth.login_failed' ? (
                    <Typography variant="body2">{summarizeAuditChanges(viewing.action, viewing.changes)}</Typography>
                  ) : (
                    <Typography variant="body2" component="div" sx={{ fontFamily: 'monospace', wordBreak: 'break-all' }}>
                      {'from' in change && <div>trước: {formatAuditValue(change.from, 2000)}</div>}
                      {'to' in change && <div>sau: {formatAuditValue(change.to, 2000)}</div>}
                    </Typography>
                  )}
                </Stack>
              ))}
            </Stack>
          )}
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
