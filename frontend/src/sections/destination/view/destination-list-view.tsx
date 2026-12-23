'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Switch from '@mui/material/Switch';
import Tooltip from '@mui/material/Tooltip';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import { DataGrid, GridColDef } from '@mui/x-data-grid';
import FormControlLabel from '@mui/material/FormControlLabel';

import { paths } from 'src/routes/paths';

import { fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import {
  errorMessage,
  saveDestination,
  testDestination,
  useDestinations,
  deleteDestination,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Severity, Destination } from 'src/types/alerting';

// ----------------------------------------------------------------------

type FormState = {
  name: string;
  chatId: string;
  messageThreadId: string;
  enabled: boolean;
  stormThreshold: string;
  stormWindowMinutes: string;
  minSeverity: Severity;
};

const MIN_SEVERITY: Record<Severity, string> = {
  info: 'Tất cả',
  warning: 'Warning trở lên',
  critical: 'Chỉ Critical',
};

const EMPTY: FormState = {
  name: '',
  chatId: '',
  messageThreadId: '',
  enabled: true,
  stormThreshold: '10',
  stormWindowMinutes: '5',
  minSeverity: 'info',
};

const isInteger = (value: string) => /^-?\d+$/.test(value.trim());

const inRange = (value: string, min: number, max: number) =>
  /^\d+$/.test(value.trim()) && Number(value) >= min && Number(value) <= max;

export function DestinationListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { destinations, isLoading, mutate } = useDestinations();

  const [editing, setEditing] = useState<Destination | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Destination | null>(null);

  const openForm = (row: Destination | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : {
            name: row.name,
            chatId: String(row.chatId),
            messageThreadId: row.messageThreadId === null ? '' : String(row.messageThreadId),
            enabled: row.enabled,
            stormThreshold: String(row.stormThreshold),
            stormWindowMinutes: String(row.stormWindowMinutes),
            minSeverity: row.minSeverity,
          }
    );
  };

  const formValid =
    !!form.name.trim() &&
    isInteger(form.chatId) &&
    (form.messageThreadId.trim() === '' || isInteger(form.messageThreadId)) &&
    inRange(form.stormThreshold, 0, 1000) &&
    inRange(form.stormWindowMinutes, 1, 60);

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      const saved = await saveDestination(editing === 'new' ? null : editing.id, {
        name: form.name.trim(),
        chatId: Number(form.chatId),
        messageThreadId: form.messageThreadId.trim() === '' ? null : Number(form.messageThreadId),
        enabled: form.enabled,
        stormThreshold: Number(form.stormThreshold),
        stormWindowMinutes: Number(form.stormWindowMinutes),
        minSeverity: form.minSeverity,
      });
      if (saved.attachedGroups) {
        enqueueSnackbar(`Đã gửi bù tin cho ${saved.attachedGroups} nhóm đang mở.`);
      }
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const sendTest = async (row: Destination) => {
    setTesting(row.id);
    try {
      await testDestination(row.id);
      enqueueSnackbar(`Đã gửi tin thử tới ${row.name}.`);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setTesting(null);
    }
  };

  const columns: GridColDef<Destination>[] = [
    {
      field: 'name',
      headerName: 'Destination',
      width: 220,
      renderCell: ({ row }) => (
        <Stack direction="row" useFlexGap spacing={0.5} sx={{
          alignItems: "center",
          flexWrap: "wrap"
        }}>
          <span>{row.name}</span>
          {!row.enabled && <Label>tắt</Label>}
          {row.minSeverity !== 'info' && (
            <Tooltip title="Nhóm có mức thấp hơn không có tin ở Destination này">
              <Label color={row.minSeverity === 'critical' ? 'error' : 'warning'}>{MIN_SEVERITY[row.minSeverity]}</Label>
            </Tooltip>
          )}
          {row.activeStorm && (
            <Tooltip title={`Từ ${fDateTime(row.activeStorm.startedAt, 'dd/MM HH:mm')} · ${row.activeStorm.groupCount} nhóm trong tin tóm tắt`}>
              <Label color="warning">Đang bão</Label>
            </Tooltip>
          )}
        </Stack>
      ),
    },
    {
      field: 'chatId',
      headerName: 'Chat / topic',
      width: 170,
      renderCell: ({ row }) => (
        <Typography variant="body2" sx={{ fontFamily: 'monospace' }}>
          {row.chatId}
          {row.messageThreadId !== null && ` · topic ${row.messageThreadId}`}
        </Typography>
      ),
    },
    {
      field: 'routes',
      headerName: 'Route dùng',
      flex: 1,
      minWidth: 150,
      renderCell: ({ row }) => (row.routes.length ? row.routes.join(', ') : '—'),
    },
    {
      field: 'stormThreshold',
      headerName: 'Ngưỡng bão',
      width: 130,
      renderCell: ({ row }) =>
        row.stormThreshold > 0 ? `${row.stormThreshold} nhóm / ${row.stormWindowMinutes} phút` : 'tắt',
    },
    {
      field: 'blockedMessages',
      headerName: 'Tin bị chặn',
      width: 100,
      renderCell: ({ row }) =>
        row.blockedMessages > 0 ? <Label color="error">{row.blockedMessages}</Label> : '0',
    },
    {
      field: 'actions',
      headerName: '',
      width: 150,
      sortable: false,
      renderCell: ({ row }) =>
        isAdmin && (
          <Stack direction="row">
            <Tooltip title="Gửi tin thử">
              <span>
                <IconButton disabled={testing === row.id} onClick={() => sendTest(row)}>
                  <Iconify icon="solar:plain-2-bold" />
                </IconButton>
              </span>
            </Tooltip>
            <IconButton onClick={() => openForm(row)}>
              <Iconify icon="solar:pen-bold" />
            </IconButton>
            <IconButton color="error" onClick={() => setRemoving(row)}>
              <Iconify icon="solar:trash-bin-trash-bold" />
            </IconButton>
          </Stack>
        ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Destinations"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Destinations' }]}
        action={
          isAdmin && (
            <Button variant="contained" startIcon={<Iconify icon="mingcute:add-line" />} onClick={() => openForm('new')}>
              Thêm Destination
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
        Chat Telegram nhận tin của Alert Group. Gán Destination cho Route ở màn Routes; mỗi nhóm có một tin gốc được sửa
        theo trạng thái, kèm reply cho sự kiện quan trọng. Tin đã gửi luôn ở chat cũ dù sau đó đổi Destination.
      </Typography>

      <Card>
        <DataGrid
          autoHeight
          rows={destinations}
          columns={columns}
          loading={isLoading}
          getRowHeight={() => 'auto'}
          disableRowSelectionOnClick
          disableColumnMenu
          hideFooter
          sx={{ border: 0, '& .MuiDataGrid-cell': { py: 1 } }}
        />
      </Card>

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{editing === 'new' ? 'Thêm Destination' : 'Sửa Destination'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <TextField label="Tên" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
            <TextField
              label="Chat ID"
              value={form.chatId}
              onChange={(e) => setForm({ ...form, chatId: e.target.value })}
              error={!!form.chatId && !isInteger(form.chatId)}
              helperText="ID của group / channel, thường có dạng -100xxxxxxxxxx. Bot phải là thành viên của chat."
              slotProps={{
                input: { sx: { fontFamily: 'monospace' } }
              }}
            />
            <TextField
              label="Topic ID (tuỳ chọn)"
              value={form.messageThreadId}
              onChange={(e) => setForm({ ...form, messageThreadId: e.target.value })}
              error={!!form.messageThreadId && !isInteger(form.messageThreadId)}
              helperText="message_thread_id của topic trong supergroup bật Topics. Để trống nếu gửi vào chat chung."
              slotProps={{
                input: { sx: { fontFamily: 'monospace' } }
              }}
            />
            <FormControlLabel
              control={<Switch checked={form.enabled} onChange={(e) => setForm({ ...form, enabled: e.target.checked })} />}
              label="Bật (tắt: nhóm mới không gửi tới đây, tin đã có vẫn được cập nhật)"
            />
            <TextField
              select
              label="Mức gửi tối thiểu"
              value={form.minSeverity}
              onChange={(e) => setForm({ ...form, minSeverity: e.target.value as Severity })}
              helperText="Nhóm thấp hơn mức này không có tin ở đây (vẫn có trên web, Escalation vẫn chạy). Nhóm tăng mức sau đó sẽ có tin; tin đã gửi được cập nhật tới khi xử lý xong."
            >
              {(Object.keys(MIN_SEVERITY) as Severity[]).map((level) => (
                <MenuItem key={level} value={level}>
                  {MIN_SEVERITY[level]}
                </MenuItem>
              ))}
            </TextField>
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
              <TextField
                fullWidth
                label="Ngưỡng bão (nhóm)"
                value={form.stormThreshold}
                onChange={(e) => setForm({ ...form, stormThreshold: e.target.value })}
                error={!inRange(form.stormThreshold, 0, 1000)}
                helperText="0 = tắt. Đạt ngưỡng thì nhóm mới tiếp theo gộp vào một tin tóm tắt bão."
              />
              <TextField
                fullWidth
                label="Trong (phút)"
                value={form.stormWindowMinutes}
                onChange={(e) => setForm({ ...form, stormWindowMinutes: e.target.value })}
                error={!inRange(form.stormWindowMinutes, 1, 60)}
                helperText="Cửa sổ đếm nhóm mới, 1–60 phút."
              />
            </Stack>
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button color="inherit" variant="outlined" onClick={() => setEditing(null)}>
            Huỷ
          </Button>
          <Button variant="contained" loading={saving} disabled={!formValid} onClick={save}>
            Lưu
          </Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        cancelText="Huỷ"
        title={`Xoá Destination ${removing?.name}?`}
        content="Tin đã gửi vẫn ở lại trong chat nhưng sẽ không được cập nhật nữa."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removing;
              setRemoving(null);
              if (!target) return;
              try {
                await deleteDestination(target.id);
                mutate();
              } catch (e) {
                enqueueSnackbar(errorMessage(e), { variant: 'error' });
              }
            }}
          >
            Xoá
          </Button>
        }
      />
    </Container>
  );
}
