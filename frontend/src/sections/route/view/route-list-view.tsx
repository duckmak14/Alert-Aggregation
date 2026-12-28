'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Chip from '@mui/material/Chip';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Switch from '@mui/material/Switch';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import IconButton from '@mui/material/IconButton';
import CardHeader from '@mui/material/CardHeader';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import Autocomplete from '@mui/material/Autocomplete';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import { DataGrid, GridColDef } from '@mui/x-data-grid';
import FormControlLabel from '@mui/material/FormControlLabel';

import { paths } from 'src/routes/paths';

import { CONFIG } from 'src/config-global';
import { useAuthContext } from 'src/auth/hooks';
import {
  saveRoute,
  testRoute,
  useRoutes,
  deleteRoute,
  useChannels,
  errorMessage,
  parseLabelLines,
  useDestinations,
  useOncallSchedules,
  useEscalationPolicies,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Route, Channel, Destination, RouteTestResult } from 'src/types/alerting';

// ----------------------------------------------------------------------

type FormState = {
  name: string;
  position: string;
  matchers: string;
  groupBy: string;
  reopenWindowMinutes: string;
  enabled: boolean;
  /** '' = không gửi Telegram. */
  destinationIds: string[];
  /** [] = không gửi qua Email / Webhook. */
  channelIds: string[];
  /** '' = tắt. */
  ackTimeoutMinutes: string;
  /** '' = tắt. */
  reminderMinutes: string;
  /** '' = không gắn lịch trực. */
  oncallScheduleId: string;
  /** '' = không escalation. */
  escalationPolicyId: string;
};

/** '' (tắt) ⇄ null. */
const optionalMinutes = (value: string) => (value.trim() === '' ? null : Number(value));

/** Khớp giới hạn của backend. */
const MAX_DESTINATIONS = 5;
const MAX_CHANNELS = 10;

const EMPTY: FormState = {
  name: '',
  position: '100',
  matchers: '',
  groupBy: 'alertname',
  reopenWindowMinutes: '60',
  enabled: true,
  destinationIds: [],
  channelIds: [],
  ackTimeoutMinutes: '',
  reminderMinutes: '',
  oncallScheduleId: '',
  escalationPolicyId: '',
};

const chips = (values: string[], empty: string) =>
  values.length ? (
    <Stack
      direction="row"
      spacing={0.5}
      useFlexGap
      sx={{
        flexWrap: "wrap",
        py: 1
      }}>
      {values.map((v) => (
        <Chip key={v} size="small" label={v} />
      ))}
    </Stack>
  ) : (
    <Typography variant="body2" sx={{ color: 'text.disabled' }}>
      {empty}
    </Typography>
  );

export function RouteListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { routes, isLoading, mutate } = useRoutes();
  const { destinations } = useDestinations();
  const { channels } = useChannels();
  const { schedules } = useOncallSchedules();
  const { policies } = useEscalationPolicies();

  const [editing, setEditing] = useState<Route | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState<Route | null>(null);

  const openForm = (row: Route | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : {
            name: row.name,
            position: String(row.position),
            matchers: row.matchers.join('\n'),
            groupBy: row.groupBy.join(', '),
            reopenWindowMinutes: String(row.reopenWindowMinutes),
            enabled: row.enabled,
            destinationIds: row.destinationIds,
            channelIds: row.channelIds,
            ackTimeoutMinutes: row.ackTimeoutMinutes === null ? '' : String(row.ackTimeoutMinutes),
            reminderMinutes: row.reminderMinutes === null ? '' : String(row.reminderMinutes),
            oncallScheduleId: row.oncallScheduleId ?? '',
            escalationPolicyId: row.escalationPolicyId ?? '',
          }
    );
  };

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      const saved = await saveRoute(editing === 'new' ? null : editing.id, {
        name: form.name,
        position: Number(form.position) || 0,
        matchers: form.matchers.split('\n').map((m) => m.trim()).filter(Boolean),
        groupBy: form.groupBy.split(',').map((l) => l.trim()).filter(Boolean),
        reopenWindowMinutes: Number(form.reopenWindowMinutes) || 0,
        enabled: form.enabled,
        destinationIds: form.destinationIds,
        channelIds: form.channelIds,
        ackTimeoutMinutes: optionalMinutes(form.ackTimeoutMinutes),
        reminderMinutes: optionalMinutes(form.reminderMinutes),
        oncallScheduleId: form.oncallScheduleId || null,
        escalationPolicyId: form.escalationPolicyId || null,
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

  const columns: GridColDef<Route>[] = [
    {
      field: 'position',
      headerName: 'Thứ tự',
      width: 80,
      renderCell: ({ row }) => (row.isDefault ? 'cuối' : row.position),
    },
    // Cột thao tác đứng đầu: bảng rộng hơn màn hình vẫn thấy nút sửa / xoá mà không cần cuộn ngang.
    {
      field: 'actions',
      headerName: '',
      width: 96,
      sortable: false,
      renderCell: ({ row }) =>
        isAdmin && (
          <Stack direction="row">
            <IconButton aria-label={`Sửa Route ${row.name}`} onClick={() => openForm(row)}>
              <Iconify icon="solar:pen-bold" />
            </IconButton>
            {!row.isDefault && (
              <IconButton aria-label={`Xoá Route ${row.name}`} color="error" onClick={() => setRemoving(row)}>
                <Iconify icon="solar:trash-bin-trash-bold" />
              </IconButton>
            )}
          </Stack>
        ),
    },
    {
      field: 'name',
      headerName: 'Route',
      width: 180,
      renderCell: ({ row }) => (
        <Stack direction="row" spacing={1} sx={{
          alignItems: "center"
        }}>
          <span>{row.name}</span>
          {row.isDefault && <Label color="info">mặc định</Label>}
          {!row.enabled && <Label>tắt</Label>}
        </Stack>
      ),
    },
    {
      field: 'matchers',
      headerName: 'Matchers',
      flex: 1,
      minWidth: 200,
      renderCell: ({ row }) => chips(row.matchers, 'mọi alert'),
    },
    {
      field: 'groupBy',
      headerName: 'Group key',
      width: 180,
      renderCell: ({ row }) => chips(row.groupBy, 'một nhóm duy nhất'),
    },
    { field: 'reopenWindowMinutes', headerName: 'Reopen (phút)', width: 110, type: 'number' },
    { field: 'openGroups', headerName: 'Nhóm mở', width: 90, type: 'number' },
    {
      field: 'destinations',
      headerName: 'Telegram',
      width: 160,
      renderCell: ({ row }) => (row.destinations.length ? row.destinations.join(', ') : '—'),
    },
    {
      field: 'channels',
      headerName: 'Email / Webhook',
      width: 170,
      renderCell: ({ row }) => (row.channels.length ? row.channels.join(', ') : '—'),
    },
    ...(CONFIG.showOncallSchedules
      ? [
          {
            field: 'oncallScheduleId',
            headerName: 'Lịch trực',
            width: 150,
            renderCell: ({ row }) => schedules.find((s) => s.id === row.oncallScheduleId)?.name ?? '—',
          } satisfies GridColDef<Route>,
        ]
      : []),
    {
      field: 'escalationPolicyId',
      headerName: 'Escalation',
      width: 150,
      renderCell: ({ row }) => policies.find((p) => p.id === row.escalationPolicyId)?.name ?? '—',
    },
  ];

  const isDefault = editing !== 'new' && !!editing?.isDefault;

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Routes"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Routes' }]}
        action={
          isAdmin && (
            <Button variant="contained" startIcon={<Iconify icon="mingcute:add-line" />} onClick={() => openForm('new')}>
              Thêm Route
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
        Route đầu tiên khớp (theo thứ tự) bắt alert; Route mặc định đứng cuối. Group key chia alert của Route thành các
        Alert Group. Sửa Route chỉ áp dụng cho alert mới firing.
      </Typography>

      <Grid container spacing={3}>
        <Grid size={12}>
          <Card>
            <DataGrid
              autoHeight
              rows={routes}
              columns={columns}
              loading={isLoading}
              getRowHeight={() => 'auto'}
              disableRowSelectionOnClick
              disableColumnMenu
              hideFooter
              sx={{ border: 0 }}
            />
          </Card>
        </Grid>
        <Grid size={{ xs: 12, md: 8, lg: 6 }}>
          <RouteTester />
        </Grid>
      </Grid>

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{editing === 'new' ? 'Thêm Route' : 'Sửa Route'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <Stack direction="row" spacing={2}>
              <TextField fullWidth label="Tên" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
              {!isDefault && (
                <TextField
                  label="Thứ tự"
                  type="number"
                  value={form.position}
                  onChange={(e) => setForm({ ...form, position: e.target.value })}
                  sx={{ width: 120 }}
                />
              )}
            </Stack>
            {!isDefault && (
              <TextField
                label="Matchers"
                multiline
                minRows={3}
                value={form.matchers}
                onChange={(e) => setForm({ ...form, matchers: e.target.value })}
                helperText={'Mỗi dòng một matcher kiểu Alertmanager, tất cả phải khớp. Vd: severity="critical", namespace=~"openshift-.*"'}
                slotProps={{
                  input: { sx: { fontFamily: 'monospace' } }
                }}
              />
            )}
            <TextField
              label="Group key"
              value={form.groupBy}
              onChange={(e) => setForm({ ...form, groupBy: e.target.value })}
              helperText="Các label ngăn cách dấu phẩy. Vd: alertname, cluster, namespace"
            />
            <TextField
              label="Reopen window (phút)"
              type="number"
              value={form.reopenWindowMinutes}
              onChange={(e) => setForm({ ...form, reopenWindowMinutes: e.target.value })}
              helperText="Alert cùng khoá firing lại trong khoảng này sau khi hệ thống resolve → mở lại nhóm cũ"
            />
            <Autocomplete
              multiple
              options={destinations}
              value={form.destinationIds
                .map((id) => destinations.find((d) => d.id === id))
                .filter((d): d is Destination => !!d)}
              onChange={(_, value) => setForm({ ...form, destinationIds: value.map((d) => d.id) })}
              getOptionLabel={(d) => (d.enabled ? d.name : `${d.name} (tắt)`)}
              getOptionDisabled={(d) =>
                form.destinationIds.length >= MAX_DESTINATIONS && !form.destinationIds.includes(d.id)
              }
              isOptionEqualToValue={(a, b) => a.id === b.id}
              renderValue={(value, getItemProps) =>
                value.map((d, i) => {
                  const { key, ...props } = getItemProps({ index: i });
                  return <Chip key={key} {...props} size="small" label={`${i + 1}. ${d.name}`} />;
                })
              }
              renderInput={(params) => (
                <TextField
                  {...params}
                  label="Gửi Telegram tới"
                  placeholder={form.destinationIds.length ? '' : 'Không gửi'}
                  helperText={`Tối đa ${MAX_DESTINATIONS} chat, mỗi chat có tin riêng. Thêm Destination thì nhóm đang mở được gửi bù tin; bỏ ra thì tin đã gửi ở đó vẫn được cập nhật tới khi xử lý xong. Destination đầu tiên là mặc định khi khai báo Incident.`}
                />
              )}
            />
            <Autocomplete
              multiple
              options={channels}
              value={form.channelIds
                .map((id) => channels.find((c) => c.id === id))
                .filter((c): c is Channel => !!c)}
              onChange={(_, value) => setForm({ ...form, channelIds: value.map((c) => c.id) })}
              getOptionLabel={(c) => (c.enabled ? `${c.name} (${c.kind === 'email' ? 'email' : 'webhook'})` : `${c.name} (tắt)`)}
              getOptionDisabled={(c) => form.channelIds.length >= MAX_CHANNELS && !form.channelIds.includes(c.id)}
              isOptionEqualToValue={(a, b) => a.id === b.id}
              renderInput={(params) => (
                <TextField
                  {...params}
                  label="Gửi email / webhook tới"
                  placeholder={form.channelIds.length ? '' : 'Không gửi'}
                  helperText={`Tối đa ${MAX_CHANNELS} kênh. Kênh gắn vào chỉ nhận cảnh báo mới từ lúc gắn; nhóm đang mở không được gửi bù.`}
                />
              )}
            />
            {CONFIG.showOncallSchedules && (
            <TextField
              select
              label="Lịch trực"
              value={form.oncallScheduleId}
              onChange={(e) => setForm({ ...form, oncallScheduleId: e.target.value })}
              helperText="Tin gốc của nhóm đang mở hiện người đang trực theo lịch này."
            >
              <MenuItem value="">Không gắn</MenuItem>
              {schedules.map((s) => (
                <MenuItem key={s.id} value={s.id}>
                  {s.name}
                </MenuItem>
              ))}
            </TextField>
            )}
            <TextField
              select
              label="Escalation policy"
              value={form.escalationPolicyId}
              onChange={(e) => setForm({ ...form, escalationPolicyId: e.target.value })}
              helperText={`Nhóm firing chưa ai nhận được báo lần lượt theo các bước của policy (quản lý ở màn ${CONFIG.showOncallSchedules ? 'Lịch trực' : 'Escalation'}).`}
            >
              <MenuItem value="">Không gắn</MenuItem>
              {policies.map((p) => (
                <MenuItem key={p.id} value={p.id}>
                  {p.name}
                </MenuItem>
              ))}
            </TextField>
            <TextField
              label="Ack timeout (phút)"
              type="number"
              value={form.ackTimeoutMinutes}
              onChange={(e) => setForm({ ...form, ackTimeoutMinutes: e.target.value })}
              helperText="Nhóm đã ack mà quá chừng này phút chưa xong thì firing lại và báo lại. Để trống là tắt."
            />
            <TextField
              label="Reminder (phút)"
              type="number"
              value={form.reminderMinutes}
              onChange={(e) => setForm({ ...form, reminderMinutes: e.target.value })}
              disabled={!!form.escalationPolicyId}
              helperText={
                form.escalationPolicyId
                  ? 'Escalation thay cho Reminder: Route có Escalation policy thì không nhắc lại.'
                  : 'Nhóm firing chưa ai ack thì nhắc lại mỗi chừng này phút, tối đa 3 lần. Để trống là tắt.'
              }
            />
            {!isDefault && (
              <FormControlLabel
                control={<Switch checked={form.enabled} onChange={(e) => setForm({ ...form, enabled: e.target.checked })} />}
                label="Bật"
              />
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

      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        cancelText="Huỷ"
        title={`Xoá Route ${removing?.name}?`}
        content="Các nhóm đang mở của Route vẫn giữ nguyên; alert mới sẽ đi theo Route khác."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removing;
              setRemoving(null);
              if (!target) return;
              try {
                await deleteRoute(target.id);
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

// ----------------------------------------------------------------------

function RouteTester() {
  const [labels, setLabels] = useState('alertname=KubePodCrashLooping\nseverity=critical\nnamespace=app');
  const [result, setResult] = useState<RouteTestResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const test = async () => {
    try {
      setResult(await testRoute(parseLabelLines(labels)));
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  return (
    <Card>
      <CardHeader title="Thử định tuyến" subheader="Nhập label của một alert (key=value mỗi dòng)" />
      <Stack spacing={2} sx={{ p: 2.5 }}>
        <TextField multiline minRows={4} value={labels} onChange={(e) => setLabels(e.target.value)} slotProps={{
          input: { sx: { fontFamily: 'monospace' } }
        }} />
        <Button variant="outlined" onClick={test} sx={{ alignSelf: 'flex-start' }}>
          Thử
        </Button>
        {error && <Typography color="error">{error}</Typography>}
        {result && (
          <Typography variant="body2">
            Route <b>{result.routeName}</b> → nhóm <b>{result.title}</b> ({result.severity})
            <br />
            Group key: <code>{JSON.stringify(result.groupKey)}</code>
          </Typography>
        )}
      </Stack>
    </Card>
  );
}
