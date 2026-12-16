'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Divider from '@mui/material/Divider';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { useCopyToClipboard } from 'src/hooks/use-copy-to-clipboard';

import { fToNow, fDateTime } from 'src/utils/format-time';

import { useApiTokens, errorMessage, createApiToken, revokeApiToken } from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';

import type { ApiToken, ApiTokenScope, CreatedApiToken } from 'src/types/alerting';

// ----------------------------------------------------------------------

const EXPIRY_DAYS = [30, 90, 365];

const SCOPE_LABEL: Record<ApiTokenScope, string> = {
  read: 'Chỉ đọc',
  write: 'Đọc và ghi',
};

/** Hết hạn theo giờ máy người xem: chỉ để gắn nhãn, server mới quyết định token còn dùng được không. */
const isExpired = (iso: string) => new Date(iso).getTime() <= Date.now();

type Props = {
  open: boolean;
  onClose: VoidFunction;
};

/** Personal Access Token của chính mình: gọi API từ script bằng `Authorization: Bearer pat_…`. */
export default function ApiTokenDialog({ open, onClose }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const { copy } = useCopyToClipboard();
  const { tokens, isLoading, error, mutate } = useApiTokens(open);
  const [name, setName] = useState('');
  const [scope, setScope] = useState<ApiTokenScope>('read');
  const [days, setDays] = useState(90);
  const [created, setCreated] = useState<CreatedApiToken | null>(null);
  const [revoking, setRevoking] = useState<ApiToken | null>(null);
  const [busy, setBusy] = useState(false);

  const close = () => {
    setCreated(null);
    setName('');
    onClose();
  };

  const create = async () => {
    setBusy(true);
    try {
      const token = await createApiToken({ name: name.trim(), scope, expiresInDays: days });
      setCreated(token);
      setName('');
      await mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(false);
    }
  };

  const revoke = async () => {
    if (!revoking) return;
    setBusy(true);
    try {
      await revokeApiToken(revoking.id);
      if (created?.id === revoking.id) setCreated(null);
      await mutate();
      enqueueSnackbar(`Đã thu hồi token ${revoking.name}.`);
      setRevoking(null);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Dialog open={open} onClose={close} fullWidth maxWidth="sm">
        <DialogTitle>Token API</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5}>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>
              Dùng cho script gọi API thay cho mật khẩu: <code>Authorization: Bearer pat_…</code>. Token có quyền
              như tài khoản của bạn; token Chỉ đọc chỉ được gọi GET. Token không dùng được để đổi mật khẩu, quản
              lý người dùng hay tạo token khác.
            </Typography>

            {created && (
              <Alert severity="warning">
                Token <b>{created.name}</b> chỉ hiện một lần. Chép ngay, đóng hộp thoại là không xem lại được.
                <Stack direction="row" spacing={1} sx={{ mt: 1, alignItems: 'center' }}>
                  <Typography
                    component="div"
                    variant="body2"
                    sx={{ fontFamily: 'monospace', wordBreak: 'break-all', userSelect: 'all', flex: 1 }}
                  >
                    {created.token}
                  </Typography>
                  <IconButton
                    aria-label="Chép token"
                    onClick={async () => {
                      if (await copy(created.token)) enqueueSnackbar('Đã chép token');
                    }}
                  >
                    <Iconify icon="solar:copy-bold" />
                  </IconButton>
                </Stack>
              </Alert>
            )}

            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
              <TextField
                label="Tên token"
                placeholder="ví dụ: script-ack"
                size="small"
                value={name}
                onChange={(e) => setName(e.target.value)}
                slotProps={{ htmlInput: { maxLength: 100 } }}
                sx={{ flex: 1 }}
              />
              <TextField
                select
                label="Quyền"
                size="small"
                value={scope}
                onChange={(e) => setScope(e.target.value as ApiTokenScope)}
                sx={{ minWidth: 140 }}
              >
                {(Object.keys(SCOPE_LABEL) as ApiTokenScope[]).map((s) => (
                  <MenuItem key={s} value={s}>
                    {SCOPE_LABEL[s]}
                  </MenuItem>
                ))}
              </TextField>
              <TextField
                select
                label="Hạn"
                size="small"
                value={days}
                onChange={(e) => setDays(Number(e.target.value))}
                sx={{ minWidth: 110 }}
              >
                {EXPIRY_DAYS.map((d) => (
                  <MenuItem key={d} value={d}>
                    {d} ngày
                  </MenuItem>
                ))}
              </TextField>
              <Button variant="contained" onClick={create} disabled={busy || !name.trim()}>
                Tạo
              </Button>
            </Stack>

            <Divider />

            {error && <Alert severity="error">{errorMessage(error)}</Alert>}
            {!error && !isLoading && !tokens.length && (
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                Chưa có token nào.
              </Typography>
            )}
            {tokens.map((t) => {
              const expired = isExpired(t.expiresAt);
              return (
                <Stack key={t.id} direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
                  <Box sx={{ flex: 1, minWidth: 0 }}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                      <Typography variant="subtitle2" noWrap>
                        {t.name}
                      </Typography>
                      <Label color={t.scope === 'write' ? 'warning' : 'default'}>{SCOPE_LABEL[t.scope]}</Label>
                      {expired && <Label color="error">hết hạn</Label>}
                    </Stack>
                    <Typography variant="caption" component="div" sx={{ color: 'text.secondary' }}>
                      <Box component="span" sx={{ fontFamily: 'monospace' }}>
                        {t.prefix}…
                      </Box>
                      {' · '}
                      hạn {fDateTime(t.expiresAt)}
                      {' · '}
                      {t.lastUsedAt ? `dùng ${fToNow(t.lastUsedAt)}` : 'chưa dùng'}
                    </Typography>
                  </Box>
                  <Button size="small" color="error" onClick={() => setRevoking(t)} disabled={busy}>
                    Thu hồi
                  </Button>
                </Stack>
              );
            })}
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button onClick={close}>Đóng</Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={!!revoking}
        onClose={() => setRevoking(null)}
        cancelText="Huỷ"
        title={`Thu hồi token ${revoking?.name ?? ''}?`}
        content="Script đang dùng token này sẽ bị từ chối ngay. Không hoàn tác được."
        action={
          <Button variant="contained" color="error" onClick={revoke} disabled={busy}>
            Thu hồi
          </Button>
        }
      />
    </>
  );
}
