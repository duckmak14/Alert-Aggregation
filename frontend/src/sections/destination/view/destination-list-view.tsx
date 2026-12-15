'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Switch from '@mui/material/Switch';
import Tooltip from '@mui/material/Tooltip';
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

import type { Destination } from 'src/types/alerting';

// ----------------------------------------------------------------------

type FormState = {
  name: string;
  chatId: string;
  messageThreadId: string;
  enabled: boolean;
};

const EMPTY: FormState = { name: '', chatId: '', messageThreadId: '', enabled: true };

const isInteger = (value: string) => /^-?\d+$/.test(value.trim());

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
          }
    );
  };

  const formValid =
    !!form.name.trim() && isInteger(form.chatId) && (form.messageThreadId.trim() === '' || isInteger(form.messageThreadId));

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      await saveDestination(editing === 'new' ? null : editing.id, {
        name: form.name.trim(),
        chatId: Number(form.chatId),
        messageThreadId: form.messageThreadId.trim() === '' ? null : Number(form.messageThreadId),
        enabled: form.enabled,
      });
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
        <Stack direction="row" spacing={1} sx={{
          alignItems: "center"
        }}>
          <span>{row.name}</span>
          {!row.enabled && <Label>tắt</Label>}
        </Stack>
      ),
    },
    {
      field: 'chatId',
      headerName: 'Chat / topic',
      width: 220,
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
      minWidth: 200,
      renderCell: ({ row }) => (row.routes.length ? row.routes.join(', ') : '—'),
    },
    {
      field: 'blockedMessages',
      headerName: 'Tin bị chặn',
      width: 120,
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
