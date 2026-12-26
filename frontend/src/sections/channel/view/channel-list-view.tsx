'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Switch from '@mui/material/Switch';
import Tooltip from '@mui/material/Tooltip';
import MenuItem from '@mui/material/MenuItem';
import Checkbox from '@mui/material/Checkbox';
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
  useChannels,
  saveChannel,
  testChannel,
  errorMessage,
  deleteChannel,
  retryChannelFailed,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Channel, Severity, ChannelKind } from 'src/types/alerting';

// ----------------------------------------------------------------------

type FormState = {
  name: string;
  kind: ChannelKind;
  /** Email: mỗi dòng hoặc cách nhau dấu phẩy một địa chỉ. */
  recipients: string;
  url: string;
  /** Chuỗi mới = đặt secret; rỗng = giữ nguyên (khi sửa). */
  secret: string;
  clearSecret: boolean;
  minSeverity: Severity;
  enabled: boolean;
};

const MIN_SEVERITY: Record<Severity, string> = {
  info: 'Tất cả',
  warning: 'Warning trở lên',
  critical: 'Chỉ Critical',
};

const KIND_LABEL: Record<ChannelKind, string> = {
  email: 'Email',
  webhook: 'Webhook',
};

const EMPTY: FormState = {
  name: '',
  kind: 'email',
  recipients: '',
  url: '',
  secret: '',
  clearSecret: false,
  minSeverity: 'info',
  enabled: true,
};

/** Khớp giới hạn của backend. */
const MAX_RECIPIENTS = 10;
const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

const parseRecipients = (text: string) =>
  text
    .split(/[\n,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);

const recipientsValid = (list: string[]) =>
  list.length >= 1 && list.length <= MAX_RECIPIENTS && list.every((a) => EMAIL_PATTERN.test(a));

/** Chỉ hiện máy chủ của URL để không lộ đường dẫn (có thể chứa token) trên bảng. */
const hostOf = (url?: string) => {
  try {
    return url ? new URL(url).host : '—';
  } catch {
    return '—';
  }
};

export function ChannelListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { channels, isLoading, mutate } = useChannels();

  const [editing, setEditing] = useState<Channel | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Channel | null>(null);

  const openForm = (row: Channel | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : {
            name: row.name,
            kind: row.kind,
            recipients: (row.config.to ?? []).join('\n'),
            url: row.config.url ?? '',
            secret: '',
            clearSecret: false,
            minSeverity: row.minSeverity,
            enabled: row.enabled,
          }
    );
  };

  const list = parseRecipients(form.recipients);
  const formValid =
    !!form.name.trim() &&
    (form.kind === 'email' ? recipientsValid(list) : /^https?:\/\/\S+$/.test(form.url.trim()));

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      const isNew = editing === 'new';
      const config = form.kind === 'email' ? { to: list } : { url: form.url.trim() };
      // Secret: chỉ gửi khi có thay đổi (khi sửa webhook). `undefined` = giữ nguyên.
      let secret: string | null | undefined;
      if (form.kind === 'webhook') {
        if (form.clearSecret) secret = null;
        else if (form.secret.trim()) secret = form.secret.trim();
      }
      await saveChannel(isNew ? null : editing.id, {
        name: form.name.trim(),
        kind: form.kind,
        config,
        ...(secret !== undefined ? { secret } : {}),
        minSeverity: form.minSeverity,
        enabled: form.enabled,
      });
      enqueueSnackbar(isNew ? 'Đã thêm kênh.' : 'Đã lưu kênh.');
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const sendTest = async (row: Channel) => {
    setBusy(row.id);
    try {
      await testChannel(row.id);
      enqueueSnackbar(`Đã gửi tin thử tới ${row.name}.`);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
      mutate();
    }
  };

  const retry = async (row: Channel) => {
    setBusy(row.id);
    try {
      const res = await retryChannelFailed(row.id);
      enqueueSnackbar(`Đã đưa ${res.requeued} việc lỗi về hàng đợi gửi lại.`);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
      mutate();
    }
  };

  const columns: GridColDef<Channel>[] = [
    {
      field: 'name',
      headerName: 'Kênh',
      width: 220,
      renderCell: ({ row }) => (
        <Stack
          direction="row"
          useFlexGap
          spacing={0.5}
          sx={{ alignItems: 'center', flexWrap: 'wrap' }}
        >
          <span>{row.name}</span>
          {!row.enabled && <Label>tắt</Label>}
          {row.minSeverity !== 'info' && (
            <Tooltip title="Nhóm có mức thấp hơn không được gửi qua kênh này">
              <Label color={row.minSeverity === 'critical' ? 'error' : 'warning'}>
                {MIN_SEVERITY[row.minSeverity]}
              </Label>
            </Tooltip>
          )}
        </Stack>
      ),
    },
    {
      field: 'kind',
      headerName: 'Loại',
      width: 110,
      renderCell: ({ row }) => (
        <Stack direction="row" spacing={0.5} sx={{ alignItems: 'center' }}>
          <span>{KIND_LABEL[row.kind]}</span>
          {row.hasSecret && (
            <Tooltip title="Có secret: mỗi lần gửi được ký HMAC-SHA256">
              <Label color="info">ký</Label>
            </Tooltip>
          )}
        </Stack>
      ),
    },
    {
      field: 'target',
      headerName: 'Đích',
      flex: 1,
      minWidth: 180,
      sortable: false,
      renderCell: ({ row }) =>
        row.kind === 'email' ? (row.config.to ?? []).join(', ') : hostOf(row.config.url),
    },
    {
      field: 'routes',
      headerName: 'Route dùng',
      width: 160,
      sortable: false,
      renderCell: ({ row }) => (row.routes.length ? row.routes.join(', ') : '—'),
    },
    {
      field: 'failedDeliveries',
      headerName: 'Lỗi gửi',
      width: 200,
      renderCell: ({ row }) =>
        row.failedDeliveries > 0 ? (
          <Tooltip title={row.lastError ?? ''}>
            <Label color="error">{row.failedDeliveries} việc lỗi</Label>
          </Tooltip>
        ) : (
          '0'
        ),
    },
    {
      field: 'actions',
      headerName: '',
      width: 170,
      sortable: false,
      renderCell: ({ row }) =>
        isAdmin && (
          <Stack direction="row">
            <Tooltip title="Gửi tin thử">
              <span>
                <IconButton disabled={busy === row.id} onClick={() => sendTest(row)}>
                  <Iconify icon="solar:plain-2-bold" />
                </IconButton>
              </span>
            </Tooltip>
            {row.failedDeliveries > 0 && (
              <Tooltip title="Gửi lại các việc lỗi">
                <span>
                  <IconButton disabled={busy === row.id} onClick={() => retry(row)}>
                    <Iconify icon="solar:restart-bold" />
                  </IconButton>
                </span>
              </Tooltip>
            )}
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

  const isNew = editing === 'new';

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Kênh gửi"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Kênh gửi' }]}
        action={
          isAdmin && (
            <Button
              variant="contained"
              startIcon={<Iconify icon="mingcute:add-line" />}
              onClick={() => openForm('new')}
            >
              Thêm kênh
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
        Gửi cảnh báo ra ngoài qua email hoặc webhook khi nhóm mở, tăng mức hoặc được xử lý xong. Gắn
        kênh vào Route ở màn Routes. Thông báo chỉ một chiều: không ack / snooze qua kênh này.
      </Typography>

      <Card>
        <DataGrid
          autoHeight
          rows={channels}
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
        <DialogTitle>{isNew ? 'Thêm kênh' : 'Sửa kênh'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <TextField
              label="Tên"
              value={form.name}
              onChange={(e) => setForm({ ...form, name: e.target.value })}
            />
            <TextField
              select
              label="Loại"
              value={form.kind}
              disabled={!isNew}
              onChange={(e) => setForm({ ...form, kind: e.target.value as ChannelKind })}
              helperText={isNew ? undefined : 'Không đổi loại kênh; tạo kênh mới nếu cần.'}
            >
              <MenuItem value="email">Email (SMTP)</MenuItem>
              <MenuItem value="webhook">Webhook (HTTP POST JSON)</MenuItem>
            </TextField>

            {form.kind === 'email' ? (
              <TextField
                label="Người nhận"
                multiline
                minRows={2}
                value={form.recipients}
                onChange={(e) => setForm({ ...form, recipients: e.target.value })}
                error={!!form.recipients.trim() && !recipientsValid(list)}
                helperText={`Mỗi dòng hoặc cách nhau dấu phẩy, tối đa ${MAX_RECIPIENTS} địa chỉ. Một thư gửi tới tất cả.`}
              />
            ) : (
              <>
                <TextField
                  label="URL"
                  value={form.url}
                  onChange={(e) => setForm({ ...form, url: e.target.value })}
                  error={!!form.url.trim() && !/^https?:\/\/\S+$/.test(form.url.trim())}
                  helperText="Nhận POST với JSON. Nên dùng https://."
                  slotProps={{ input: { sx: { fontFamily: 'monospace' } } }}
                />
                <TextField
                  label="Secret (ký HMAC, tuỳ chọn)"
                  type="password"
                  value={form.secret}
                  onChange={(e) => setForm({ ...form, secret: e.target.value })}
                  disabled={form.clearSecret}
                  helperText={
                    editing !== 'new' && editing?.hasSecret
                      ? 'Đang có secret. Để trống = giữ nguyên. Hệ thống không hiện lại secret.'
                      : 'Có thì mỗi lần gửi kèm X-AA-Signature = sha256 HMAC của timestamp.body. Tối thiểu 8 ký tự.'
                  }
                />
                {editing !== 'new' && editing?.hasSecret && (
                  <FormControlLabel
                    control={
                      <Checkbox
                        checked={form.clearSecret}
                        onChange={(e) =>
                          setForm({ ...form, clearSecret: e.target.checked, secret: '' })
                        }
                      />
                    }
                    label="Xoá secret hiện có"
                  />
                )}
              </>
            )}

            <TextField
              select
              label="Mức gửi tối thiểu"
              value={form.minSeverity}
              onChange={(e) => setForm({ ...form, minSeverity: e.target.value as Severity })}
              helperText="Nhóm thấp hơn mức này không được gửi qua kênh. Nhóm tăng mức sau đó vẫn được gửi."
            >
              {(Object.keys(MIN_SEVERITY) as Severity[]).map((level) => (
                <MenuItem key={level} value={level}>
                  {MIN_SEVERITY[level]}
                </MenuItem>
              ))}
            </TextField>
            <FormControlLabel
              control={
                <Switch
                  checked={form.enabled}
                  onChange={(e) => setForm({ ...form, enabled: e.target.checked })}
                />
              }
              label="Bật (tắt: việc đang chờ được bỏ qua, nhóm mới không gửi qua kênh)"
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
        title={`Xoá kênh ${removing?.name}?`}
        content="Các việc gửi đang chờ tới kênh này sẽ bị xoá. Kênh đang được Route dùng thì không xoá được."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removing;
              setRemoving(null);
              if (!target) return;
              try {
                await deleteChannel(target.id);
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
