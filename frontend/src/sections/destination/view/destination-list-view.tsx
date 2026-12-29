'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Switch from '@mui/material/Switch';
import Tooltip from '@mui/material/Tooltip';
import Checkbox from '@mui/material/Checkbox';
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
import type { DestinationInput } from 'src/api/alerting';
import {
  errorMessage,
  saveDestination,
  testDestination,
  useDestinations,
  deleteDestination,
  retryDestinationFailed,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Severity, Destination, EmailTemplate, DestinationKind } from 'src/types/alerting';

import { templateValid } from '../email-templates';
import { webhookBodyError } from '../webhook-template';
import { EmailTemplateFields } from '../email-template-fields';
import { WebhookTemplateFields } from '../webhook-template-fields';

// ----------------------------------------------------------------------

type FormState = {
  name: string;
  kind: DestinationKind;
  chatId: string;
  messageThreadId: string;
  enabled: boolean;
  stormThreshold: string;
  stormWindowMinutes: string;
  minSeverity: Severity;
  /** Email: mỗi dòng hoặc cách nhau dấu phẩy một địa chỉ. */
  recipients: string;
  /** Email: mẫu thư riêng; `null` = mẫu mặc định. */
  template: EmailTemplate | null;
  /** Webhook: body JSON tự soạn; `null` = body mặc định. */
  webhookBody: string | null;
  /** Webhook: URL (hiện lại khi sửa). MS Teams: URL flow, rỗng = giữ nguyên khi sửa. */
  url: string;
  /** Webhook: chuỗi mới = đặt secret; rỗng = giữ nguyên (khi sửa). */
  secret: string;
  clearSecret: boolean;
};

const MIN_SEVERITY: Record<Severity, string> = {
  info: 'Tất cả',
  warning: 'Warning trở lên',
  critical: 'Chỉ Critical',
};

const KIND_LABEL: Record<DestinationKind, string> = {
  telegram: 'Telegram',
  email: 'Email',
  webhook: 'Webhook',
  msteams: 'MS Teams',
};

const KIND_ICON: Record<DestinationKind, string> = {
  telegram: 'ic:baseline-telegram',
  email: 'solar:letter-bold',
  webhook: 'solar:link-round-bold',
  msteams: 'mdi:microsoft-teams',
};

const EMPTY: FormState = {
  name: '',
  kind: 'telegram',
  chatId: '',
  messageThreadId: '',
  enabled: true,
  stormThreshold: '10',
  stormWindowMinutes: '5',
  minSeverity: 'info',
  recipients: '',
  template: null,
  webhookBody: null,
  url: '',
  secret: '',
  clearSecret: false,
};

/** Khớp giới hạn của backend. */
const MAX_RECIPIENTS = 10;
const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const URL_PATTERN = /^https?:\/\/\S+$/;

const isInteger = (value: string) => /^-?\d+$/.test(value.trim());

const inRange = (value: string, min: number, max: number) =>
  /^\d+$/.test(value.trim()) && Number(value) >= min && Number(value) <= max;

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

/** Cột "Nơi nhận": Telegram hiện chat / topic; loại khác chỉ Admin thấy cấu hình. */
function targetOf(row: Destination) {
  switch (row.kind) {
    case 'telegram':
      return `${row.chatId}${row.messageThreadId !== null ? ` · topic ${row.messageThreadId}` : ''}`;
    case 'email':
      return row.config ? (row.config.to ?? []).join(', ') : '—';
    case 'webhook':
      return row.config ? hostOf(row.config.url) : '—';
    default:
      return row.hasSecret ? 'flow Workflows (URL ẩn)' : 'chưa có URL';
  }
}

export function DestinationListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { destinations, isLoading, mutate } = useDestinations();

  const [editing, setEditing] = useState<Destination | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Destination | null>(null);

  const isNew = editing === 'new';
  const current = editing && editing !== 'new' ? editing : null;

  const openForm = (row: Destination | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : {
            ...EMPTY,
            name: row.name,
            kind: row.kind,
            chatId: row.chatId === null ? '' : String(row.chatId),
            messageThreadId: row.messageThreadId === null ? '' : String(row.messageThreadId),
            enabled: row.enabled,
            stormThreshold: String(row.stormThreshold),
            stormWindowMinutes: String(row.stormWindowMinutes),
            minSeverity: row.minSeverity,
            recipients: (row.config?.to ?? []).join('\n'),
            template: row.kind === 'email' ? ((row.config?.template as EmailTemplate | undefined) ?? null) : null,
            webhookBody: row.kind === 'webhook' ? (row.config?.template?.body ?? null) : null,
            url: row.kind === 'webhook' ? (row.config?.url ?? '') : '',
          }
    );
  };

  const list = parseRecipients(form.recipients);
  const url = form.url.trim();
  const kindValid = (() => {
    switch (form.kind) {
      case 'telegram':
        return (
          isInteger(form.chatId) &&
          (form.messageThreadId.trim() === '' || isInteger(form.messageThreadId)) &&
          inRange(form.stormThreshold, 0, 1000) &&
          inRange(form.stormWindowMinutes, 1, 60)
        );
      case 'email':
        return recipientsValid(list) && templateValid(form.template);
      case 'webhook':
        return URL_PATTERN.test(url) && !webhookBodyError(form.webhookBody);
      default:
        // MS Teams: khi sửa, để trống = giữ URL đã lưu.
        return URL_PATTERN.test(url) || (!isNew && url === '' && !!current?.hasSecret);
    }
  })();
  const formValid = !!form.name.trim() && kindValid;

  const buildInput = (): Partial<DestinationInput> => {
    const base: Partial<DestinationInput> = {
      name: form.name.trim(),
      enabled: form.enabled,
      minSeverity: form.minSeverity,
      ...(isNew ? { kind: form.kind } : {}),
    };
    switch (form.kind) {
      case 'telegram':
        return {
          ...base,
          chatId: Number(form.chatId),
          messageThreadId: form.messageThreadId.trim() === '' ? null : Number(form.messageThreadId),
          stormThreshold: Number(form.stormThreshold),
          stormWindowMinutes: Number(form.stormWindowMinutes),
        };
      case 'email':
        return { ...base, config: { to: list, template: form.template } };
      case 'webhook': {
        // Secret: chỉ gửi khi có thay đổi. `undefined` = giữ nguyên.
        let secret: string | null | undefined;
        if (form.clearSecret) secret = null;
        else if (form.secret.trim()) secret = form.secret.trim();
        const template = form.webhookBody === null ? null : { body: form.webhookBody };
        return { ...base, config: { url, template }, ...(secret !== undefined ? { secret } : {}) };
      }
      default:
        return { ...base, ...(url ? { config: { url } } : {}) };
    }
  };

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      const saved = await saveDestination(current ? current.id : null, buildInput());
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
    setBusy(row.id);
    try {
      await testDestination(row.id);
      enqueueSnackbar(`Đã gửi tin thử tới ${row.name}.`);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
      mutate();
    }
  };

  const retry = async (row: Destination) => {
    setBusy(row.id);
    try {
      const res = await retryDestinationFailed(row.id);
      enqueueSnackbar(`Đã đưa ${res.requeued} lần gửi lỗi về hàng đợi.`);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
      mutate();
    }
  };

  const columns: GridColDef<Destination>[] = [
    {
      field: 'name',
      headerName: 'Destination',
      width: 240,
      renderCell: ({ row }) => (
        <Stack direction="row" useFlexGap spacing={0.5} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <span>{row.name}</span>
          {!row.enabled && <Label>tắt</Label>}
          {row.minSeverity !== 'info' && (
            <Tooltip title="Nhóm có mức thấp hơn không được gửi tới Destination này">
              <Label color={row.minSeverity === 'critical' ? 'error' : 'warning'}>{MIN_SEVERITY[row.minSeverity]}</Label>
            </Tooltip>
          )}
          {row.activeStorm && (
            <Tooltip
              title={`Từ ${fDateTime(row.activeStorm.startedAt, 'dd/MM HH:mm')} · ${row.activeStorm.groupCount} nhóm trong tin tóm tắt`}
            >
              <Label color="warning">Đang bão</Label>
            </Tooltip>
          )}
        </Stack>
      ),
    },
    {
      field: 'kind',
      headerName: 'Loại',
      width: 140,
      renderCell: ({ row }) => (
        <Stack direction="row" spacing={0.75} sx={{ alignItems: 'center' }}>
          <Iconify icon={KIND_ICON[row.kind]} width={18} />
          <span>{KIND_LABEL[row.kind]}</span>
          {row.kind === 'webhook' && row.hasSecret && (
            <Tooltip title="Có secret: mỗi lần gửi được ký HMAC-SHA256">
              <Label color="info">ký</Label>
            </Tooltip>
          )}
        </Stack>
      ),
    },
    {
      field: 'target',
      headerName: 'Nơi nhận',
      width: 220,
      sortable: false,
      renderCell: ({ row }) => (
        <Typography variant="body2" sx={{ fontFamily: row.kind === 'telegram' ? 'monospace' : undefined }}>
          {targetOf(row)}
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
      renderCell: ({ row }) => {
        if (row.kind !== 'telegram') return '—';
        return row.stormThreshold > 0 ? `${row.stormThreshold} nhóm / ${row.stormWindowMinutes} phút` : 'tắt';
      },
    },
    {
      field: 'problems',
      headerName: 'Lỗi gửi',
      width: 130,
      sortable: false,
      renderCell: ({ row }) => {
        if (row.kind === 'telegram') {
          return row.blockedMessages > 0 ? <Label color="error">{row.blockedMessages} tin bị chặn</Label> : '0';
        }
        return row.failedDeliveries > 0 ? (
          <Tooltip title={row.lastError ?? ''}>
            <Label color="error">{row.failedDeliveries} lần lỗi</Label>
          </Tooltip>
        ) : (
          '0'
        );
      },
    },
    {
      field: 'actions',
      headerName: '',
      width: 180,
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
              <Tooltip title="Gửi lại các lần lỗi">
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

  const severityField = (
    <TextField
      select
      label="Mức gửi tối thiểu"
      value={form.minSeverity}
      onChange={(e) => setForm({ ...form, minSeverity: e.target.value as Severity })}
      helperText={
        form.kind === 'telegram'
          ? 'Nhóm thấp hơn mức này không có tin ở đây (vẫn có trên web, Escalation vẫn chạy). Nhóm tăng mức sau đó sẽ có tin; tin đã gửi được cập nhật tới khi xử lý xong.'
          : 'Nhóm thấp hơn mức này không được gửi tới đây. Nhóm tăng mức sau đó vẫn được gửi.'
      }
    >
      {(Object.keys(MIN_SEVERITY) as Severity[]).map((level) => (
        <MenuItem key={level} value={level}>
          {MIN_SEVERITY[level]}
        </MenuItem>
      ))}
    </TextField>
  );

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
        Nơi nhận tin của Alert Group; gán cho Route ở màn Routes. Telegram: mỗi nhóm có một tin gốc được sửa theo trạng
        thái, có nút xử lý, tóm tắt bão và tin Incident. Email, Webhook, MS Teams: gửi một tin khi nhóm mở, tăng mức
        hoặc được xử lý xong, chỉ một chiều.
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
        <DialogTitle>{isNew ? 'Thêm Destination' : 'Sửa Destination'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <TextField label="Tên" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
            <TextField
              select
              label="Loại"
              value={form.kind}
              disabled={!isNew}
              onChange={(e) => setForm({ ...form, kind: e.target.value as DestinationKind })}
              helperText={isNew ? undefined : 'Không đổi loại; tạo Destination mới nếu cần.'}
            >
              <MenuItem value="telegram">Telegram (chat / topic)</MenuItem>
              <MenuItem value="email">Email (SMTP)</MenuItem>
              <MenuItem value="webhook">Webhook (HTTP POST JSON)</MenuItem>
              <MenuItem value="msteams">MS Teams (Workflows)</MenuItem>
            </TextField>

            {form.kind === 'telegram' && (
              <>
                <TextField
                  label="Chat ID"
                  value={form.chatId}
                  onChange={(e) => setForm({ ...form, chatId: e.target.value })}
                  error={!!form.chatId && !isInteger(form.chatId)}
                  helperText="ID của group / channel, thường có dạng -100xxxxxxxxxx. Bot phải là thành viên của chat."
                  slotProps={{ input: { sx: { fontFamily: 'monospace' } } }}
                />
                <TextField
                  label="Topic ID (tuỳ chọn)"
                  value={form.messageThreadId}
                  onChange={(e) => setForm({ ...form, messageThreadId: e.target.value })}
                  error={!!form.messageThreadId && !isInteger(form.messageThreadId)}
                  helperText="message_thread_id của topic trong supergroup bật Topics. Để trống nếu gửi vào chat chung."
                  slotProps={{ input: { sx: { fontFamily: 'monospace' } } }}
                />
              </>
            )}

            {form.kind === 'email' && (
              <>
                <TextField
                  label="Người nhận"
                  multiline
                  minRows={2}
                  value={form.recipients}
                  onChange={(e) => setForm({ ...form, recipients: e.target.value })}
                  error={!!form.recipients.trim() && !recipientsValid(list)}
                  helperText={`Mỗi dòng hoặc cách nhau dấu phẩy, tối đa ${MAX_RECIPIENTS} địa chỉ. Một thư gửi tới tất cả. Backend cần cấu hình Smtp__*.`}
                />
                <EmailTemplateFields
                  value={form.template}
                  onChange={(template) => setForm({ ...form, template })}
                />
              </>
            )}

            {form.kind === 'webhook' && (
              <>
                <TextField
                  label="URL"
                  value={form.url}
                  onChange={(e) => setForm({ ...form, url: e.target.value })}
                  error={!!url && !URL_PATTERN.test(url)}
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
                    current?.hasSecret
                      ? 'Đang có secret. Để trống = giữ nguyên. Hệ thống không hiện lại secret.'
                      : 'Có thì mỗi lần gửi kèm X-AA-Signature = sha256 HMAC của timestamp.body. Tối thiểu 8 ký tự.'
                  }
                />
                {current?.hasSecret && (
                  <FormControlLabel
                    control={
                      <Checkbox
                        checked={form.clearSecret}
                        onChange={(e) => setForm({ ...form, clearSecret: e.target.checked, secret: '' })}
                      />
                    }
                    label="Xoá secret hiện có"
                  />
                )}
                <WebhookTemplateFields
                  value={form.webhookBody}
                  onChange={(webhookBody) => setForm({ ...form, webhookBody })}
                />
              </>
            )}

            {form.kind === 'msteams' && (
              <TextField
                label="URL flow Workflows"
                type="password"
                value={form.url}
                onChange={(e) => setForm({ ...form, url: e.target.value })}
                error={!!url && !URL_PATTERN.test(url)}
                helperText={
                  current?.hasSecret
                    ? 'Đang có URL. Để trống = giữ nguyên. URL được mã hoá, hệ thống không hiện lại.'
                    : 'Trong Teams: Workflows → "Post to a channel when a webhook request is received", chép URL HTTP POST vào đây. Ai có URL này là post được vào channel.'
                }
              />
            )}

            {severityField}

            {form.kind === 'telegram' && (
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
            )}

            <FormControlLabel
              control={<Switch checked={form.enabled} onChange={(e) => setForm({ ...form, enabled: e.target.checked })} />}
              label={
                form.kind === 'telegram'
                  ? 'Bật (tắt: nhóm mới không gửi tới đây, tin đã có vẫn được cập nhật)'
                  : 'Bật (tắt: lần gửi đang chờ được bỏ qua, nhóm mới không gửi tới đây)'
              }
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
        content="Đang được Route dùng thì không xoá được. Tin Telegram đã gửi vẫn ở lại trong chat nhưng không được cập nhật nữa; lần gửi Email / Webhook / Teams đang chờ bị xoá."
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
