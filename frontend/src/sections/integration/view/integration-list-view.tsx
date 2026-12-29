'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Alert from '@mui/material/Alert';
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
import FormHelperText from '@mui/material/FormHelperText';
import FormControlLabel from '@mui/material/FormControlLabel';
import { DataGrid, GridColDef } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';

import { useCopyToClipboard } from 'src/hooks/use-copy-to-clipboard';

import { fToNow } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import {
  errorMessage,
  toLabelLines,
  parseLabelLines,
  useIntegrations,
  IntegrationInput,
  testAlertmanager,
  updateIntegration,
  createIntegration,
  deleteIntegration,
  rotateIntegrationToken,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import { HeartbeatLabel } from 'src/sections/alert/labels';

import type { Integration } from 'src/types/alerting';

// ----------------------------------------------------------------------

const KINDS = [
  { value: 'openshift', label: 'OpenShift' },
  { value: 'vm', label: 'VM' },
  { value: 'other', label: 'Khác' },
];

type FormState = {
  name: string;
  kind: string;
  cluster: string;
  environment: string;
  description: string;
  labels: string;
  heartbeat: boolean;
  amUrl: string;
  amAuth: 'none' | 'bearer';
  amKey: string;
};

const EMPTY: FormState = {
  name: '',
  kind: 'openshift',
  cluster: '',
  environment: '',
  description: '',
  labels: '',
  heartbeat: true,
  amUrl: '',
  amAuth: 'none',
  amKey: '',
};

export function IntegrationListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { integrations, isLoading, mutate } = useIntegrations();

  const [editing, setEditing] = useState<Integration | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [token, setToken] = useState<{ name: string; token: string } | null>(null);
  const [confirm, setConfirm] = useState<{ kind: 'delete' | 'rotate'; row: Integration } | null>(null);

  const openForm = (row: Integration | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : {
            name: row.name,
            kind: row.kind,
            cluster: row.cluster ?? '',
            environment: row.environment ?? '',
            description: row.description ?? '',
            labels: toLabelLines(row.staticLabels),
            heartbeat: row.heartbeatMonitored,
            amUrl: row.alertmanagerUrl ?? '',
            amAuth: row.alertmanagerAuth,
            amKey: row.alertmanagerTokenKey ?? '',
          }
    );
  };

  const save = async () => {
    setSaving(true);
    const input: IntegrationInput = {
      name: form.name,
      kind: form.kind,
      cluster: form.cluster,
      environment: form.environment,
      description: form.description,
      staticLabels: parseLabelLines(form.labels),
      heartbeatMonitored: form.heartbeat,
      alertmanagerUrl: form.amUrl.trim(),
      alertmanagerAuth: form.amAuth,
      alertmanagerTokenKey: form.amAuth === 'bearer' ? form.amKey.trim() : '',
    };
    try {
      if (editing === 'new') {
        const created = await createIntegration(input);
        setToken({ name: created.integration.name, token: created.token });
      } else if (editing) {
        await updateIntegration(editing.id, input);
      }
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const act = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    }
  };

  const testConnection = async (row: Integration) => {
    try {
      const status = await testAlertmanager(row.id);
      enqueueSnackbar(
        `Kết nối được Alertmanager ${status.version ?? ''}${status.cluster ? ` (cluster ${status.cluster})` : ''}.`
      );
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    }
  };

  const columns: GridColDef<Integration>[] = [
    {
      field: 'name',
      headerName: 'Integration',
      flex: 1,
      minWidth: 200,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 1, lineHeight: 1.4 }}>
          <Typography variant="subtitle2">{row.name}</Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            {[KINDS.find((k) => k.value === row.kind)?.label, row.cluster, row.environment].filter(Boolean).join(' · ')}
          </Typography>
        </Stack>
      ),
    },
    {
      field: 'staticLabels',
      headerName: 'Static labels',
      width: 200,
      renderCell: ({ row }) => toLabelLines(row.staticLabels).replaceAll('\n', ', '),
    },
    {
      field: 'heartbeat',
      headerName: 'Heartbeat',
      width: 160,
      renderCell: ({ row }) => <HeartbeatLabel heartbeat={row.heartbeat} />,
    },
    {
      field: 'lastReceivedAt',
      headerName: 'Webhook gần nhất',
      width: 150,
      renderCell: ({ value }) => (value ? fToNow(value) : '—'),
    },
    { field: 'firingAlerts', headerName: 'Firing', width: 80, type: 'number' },
    {
      field: 'alertmanagerUrl',
      headerName: 'Silence',
      width: 170,
      sortable: false,
      renderCell: ({ row }) => {
        if (!row.alertmanagerUrl) return '—';
        if (row.silenceSyncError) {
          return (
            <Tooltip title={row.silenceSyncError}>
              <span>
                <Label color="error">Đồng bộ lỗi</Label>
              </span>
            </Tooltip>
          );
        }
        if (row.alertmanagerAuth === 'bearer' && !row.alertmanagerTokenPresent) {
          return <Label color="warning">Thiếu token</Label>;
        }
        return row.silenceSyncAt ? `đồng bộ ${fToNow(row.silenceSyncAt)}` : 'chưa đồng bộ';
      },
    },
    {
      field: 'enabled',
      headerName: 'Bật',
      width: 70,
      renderCell: ({ row }) => (
        <Switch
          size="small"
          checked={row.enabled}
          disabled={!isAdmin}
          onChange={(e) => act(() => updateIntegration(row.id, { enabled: e.target.checked }))}
        />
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
            {row.alertmanagerUrl && (
              <Tooltip title="Thử kết nối Alertmanager">
                <IconButton onClick={() => testConnection(row)}>
                  <Iconify icon="solar:plug-circle-bold" />
                </IconButton>
              </Tooltip>
            )}
            <Tooltip title="Sửa">
              <IconButton onClick={() => openForm(row)}>
                <Iconify icon="solar:pen-bold" />
              </IconButton>
            </Tooltip>
            <Tooltip title="Đổi token">
              <IconButton onClick={() => setConfirm({ kind: 'rotate', row })}>
                <Iconify icon="solar:key-bold" />
              </IconButton>
            </Tooltip>
            <Tooltip title="Xoá">
              <IconButton color="error" onClick={() => setConfirm({ kind: 'delete', row })}>
                <Iconify icon="solar:trash-bin-trash-bold" />
              </IconButton>
            </Tooltip>
          </Stack>
        ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Integrations"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Integrations' }]}
        action={
          isAdmin && (
            <Button variant="contained" startIcon={<Iconify icon="mingcute:add-line" />} onClick={() => openForm('new')}>
              Thêm Integration
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card>
        <DataGrid
          autoHeight
          rows={integrations}
          columns={columns}
          loading={isLoading}
          getRowHeight={() => 'auto'}
          disableRowSelectionOnClick
          disableColumnMenu
          hideFooter={integrations.length <= 100}
          sx={{ border: 0 }}
          slots={{
            noRowsOverlay: () => (
              <EmptyContent title="Chưa có Integration" description="Mỗi cụm Alertmanager là một Integration có token riêng." />
            ),
          }}
        />
      </Card>

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{editing === 'new' ? 'Thêm Integration' : 'Sửa Integration'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <TextField label="Tên" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} autoFocus />
            <Stack direction="row" spacing={2}>
              <TextField
                select
                label="Loại"
                value={form.kind}
                onChange={(e) => setForm({ ...form, kind: e.target.value })}
                sx={{ minWidth: 150 }}
              >
                {KINDS.map((k) => (
                  <MenuItem key={k.value} value={k.value}>
                    {k.label}
                  </MenuItem>
                ))}
              </TextField>
              <TextField fullWidth label="Cluster" value={form.cluster} onChange={(e) => setForm({ ...form, cluster: e.target.value })} />
              <TextField
                fullWidth
                label="Môi trường"
                value={form.environment}
                onChange={(e) => setForm({ ...form, environment: e.target.value })}
              />
            </Stack>
            <TextField
              label="Static labels"
              helperText="Mỗi dòng một label dạng key=value, gắn thêm vào mọi alert của Integration (không ghi đè label sẵn có). Vd: cluster=ocp-prod"
              multiline
              minRows={2}
              value={form.labels}
              onChange={(e) => setForm({ ...form, labels: e.target.value })}
            />
            <TextField
              label="Mô tả"
              value={form.description}
              onChange={(e) => setForm({ ...form, description: e.target.value })}
            />
            <div>
              <FormControlLabel
                control={
                  <Switch checked={form.heartbeat} onChange={(e) => setForm({ ...form, heartbeat: e.target.checked })} />
                }
                label="Theo dõi heartbeat"
              />
              <FormHelperText>
                Báo HeartbeatLost khi nguồn ngừng gửi alert Watchdog quá 5 phút. Tắt nếu nguồn không gửi Watchdog hoặc đã có
                cách giám sát khác; alert vẫn nhận bình thường.
              </FormHelperText>
            </div>
            <TextField
              label="Alertmanager URL (Silence)"
              placeholder="http://172.16.66.99:9093"
              helperText="Địa chỉ API Alertmanager mà backend gọi được, để tạo / gỡ silence. Để trống = không dùng Silence."
              value={form.amUrl}
              onChange={(e) => setForm({ ...form, amUrl: e.target.value })}
            />
            {form.amUrl.trim() && (
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
                <TextField
                  select
                  label="Xác thực"
                  value={form.amAuth}
                  onChange={(e) => setForm({ ...form, amAuth: e.target.value as FormState['amAuth'] })}
                  sx={{ minWidth: 150 }}
                >
                  <MenuItem value="none">Không</MenuItem>
                  <MenuItem value="bearer">Bearer token</MenuItem>
                </TextField>
                {form.amAuth === 'bearer' && (
                  <TextField
                    fullWidth
                    label="Tên khoá token"
                    value={form.amKey}
                    onChange={(e) => setForm({ ...form, amKey: e.target.value })}
                    helperText={`Token đặt ở biến môi trường Alertmanager__Tokens__${form.amKey.trim() || '<khoá>'} của backend, không lưu trong DB.`}
                  />
                )}
              </Stack>
            )}
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button color="inherit" variant="outlined" onClick={() => setEditing(null)}>
            Huỷ
          </Button>
          <Button variant="contained" loading={saving} disabled={!form.name.trim()} onClick={save}>
            Lưu
          </Button>
        </DialogActions>
      </Dialog>

      <TokenDialog token={token} onClose={() => setToken(null)} />

      <ConfirmDialog
        open={!!confirm}
        onClose={() => setConfirm(null)}
        cancelText="Huỷ"
        title={confirm?.kind === 'delete' ? `Xoá ${confirm.row.name}?` : `Đổi token của ${confirm?.row.name}?`}
        content={
          confirm?.kind === 'delete'
            ? 'Xoá Integration kèm toàn bộ alert và snapshot của nó. Không hoàn tác được.'
            : 'Token cũ hết hiệu lực ngay; cần cập nhật cấu hình Alertmanager.'
        }
        action={
          <Button
            variant="contained"
            color="error"
            onClick={() => {
              const target = confirm;
              setConfirm(null);
              if (!target) return;
              if (target.kind === 'delete') act(() => deleteIntegration(target.row.id));
              else
                act(async () => {
                  const res = await rotateIntegrationToken(target.row.id);
                  setToken({ name: res.integration.name, token: res.token });
                });
            }}
          >
            {confirm?.kind === 'delete' ? 'Xoá' : 'Đổi token'}
          </Button>
        }
      />
    </Container>
  );
}

// ----------------------------------------------------------------------

function TokenDialog({ token, onClose }: { token: { name: string; token: string } | null; onClose: () => void }) {
  const { copy } = useCopyToClipboard();
  const { enqueueSnackbar } = useSnackbar();
  const origin = typeof window === 'undefined' ? '' : window.location.origin;
  const config = `receivers:
  - name: alert-aggregation
    webhook_configs:
      - url: ${origin}/api/webhook/alertmanager
        send_resolved: true
        http_config:
          authorization:
            credentials: ${token?.token ?? ''}`;

  return (
    <Dialog open={!!token} onClose={onClose} fullWidth maxWidth="sm">
      <DialogTitle>Token của {token?.name}</DialogTitle>
      <DialogContent>
        <Alert severity="warning" sx={{ mb: 2 }}>
          Token chỉ hiện một lần. Lưu lại ngay; mất thì phải đổi token mới.
        </Alert>
        <TextField
          fullWidth
          value={token?.token ?? ''}
          slotProps={{
            input: {
              readOnly: true,
              endAdornment: (
                <IconButton
                  onClick={() => {
                    copy(token?.token ?? '');
                    enqueueSnackbar('Đã chép token');
                  }}
                >
                  <Iconify icon="solar:copy-bold" />
                </IconButton>
              ),
            }
          }}
        />
        <Typography variant="subtitle2" sx={{ mt: 3, mb: 1 }}>
          Cấu hình Alertmanager
        </Typography>
        <TextField fullWidth multiline value={config} slotProps={{
          input: { readOnly: true, sx: { fontFamily: 'monospace', fontSize: 13 } }
        }} />
        <Typography variant="caption" component="div" sx={{ mt: 1, color: 'text.secondary' }}>
          Heartbeat: thêm một route trong Alertmanager gửi alert <b>Watchdog</b> tới receiver này (repeat_interval 1m).
        </Typography>
      </DialogContent>
      <DialogActions>
        <Button variant="contained" onClick={onClose}>
          Đã lưu token
        </Button>
      </DialogActions>
    </Dialog>
  );
}
