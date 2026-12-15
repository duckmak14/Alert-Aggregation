'use client';

import { useState } from 'react';

import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import {
  errorMessage,
  useTelegramLinked,
  createTelegramLink,
  deleteTelegramLink,
} from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';

import type { TelegramLinkCode } from 'src/types/alerting';

// ----------------------------------------------------------------------

type Props = {
  open: boolean;
  onClose: VoidFunction;
};

/** Liên kết tài khoản với Telegram để bấm nút Ack / Snooze / Resolve dưới tin cảnh báo. */
export default function TelegramLinkDialog({ open, onClose }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const { linked, mutate } = useTelegramLinked();
  const [code, setCode] = useState<TelegramLinkCode | null>(null);
  const [busy, setBusy] = useState(false);

  const close = () => {
    setCode(null);
    mutate();
    onClose();
  };

  const create = async () => {
    setBusy(true);
    try {
      setCode(await createTelegramLink());
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(false);
    }
  };

  const unlink = async () => {
    setBusy(true);
    try {
      await deleteTelegramLink();
      await mutate();
      enqueueSnackbar('Đã gỡ liên kết Telegram.');
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(false);
    }
  };

  const bot = code?.botUsername ? `@${code.botUsername}` : 'bot cảnh báo';

  return (
    <Dialog open={open} onClose={close} fullWidth maxWidth="xs">
      <DialogTitle>Liên kết Telegram</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <Typography variant="body2">
            Liên kết để bấm nút Ack / Snooze / Resolve ngay dưới tin cảnh báo trên Telegram. Thao tác được ghi tên
            tài khoản của bạn.
          </Typography>
          {linked && !code && <Alert severity="success">Tài khoản đã liên kết với Telegram.</Alert>}
          {code && (
            <Alert severity="info">
              Nhắn riêng cho {bot} trong vòng 10 phút:
              <Typography
                component="div"
                variant="h5"
                sx={{ fontFamily: 'monospace', my: 1, userSelect: 'all' }}
              >
                /link {code.code}
              </Typography>
              Mã chỉ hiện một lần và dùng được một lần.
            </Alert>
          )}
        </Stack>
      </DialogContent>
      <DialogActions>
        {linked && (
          <Button color="error" onClick={unlink} disabled={busy}>
            Gỡ liên kết
          </Button>
        )}
        <Button variant="contained" onClick={create} disabled={busy}>
          {linked ? 'Liên kết lại' : 'Tạo mã liên kết'}
        </Button>
        <Button onClick={close}>Đóng</Button>
      </DialogActions>
    </Dialog>
  );
}
