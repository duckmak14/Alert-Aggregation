'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { useCopyToClipboard } from 'src/hooks/use-copy-to-clipboard';

import { useAuthContext } from 'src/auth/hooks';
import { setupTotp, enableTotp, disableTotp, errorMessage, regenerateRecoveryCodes } from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';

import type { TotpSetup } from 'src/types/alerting';

// ----------------------------------------------------------------------

type Props = {
  open: boolean;
  onClose: VoidFunction;
};

/** Màn đang hiện trong hộp thoại. */
type Step = 'status' | 'setup' | 'codes' | 'disable' | 'regenerate';

/** Xác thực 2 lớp của chính mình: bật bằng app Authenticator, mã khôi phục, tắt. */
export default function TotpDialog({ open, onClose }: Props) {
  const { user, refreshUser } = useAuthContext();
  const { enqueueSnackbar } = useSnackbar();
  const { copy } = useCopyToClipboard();
  const [step, setStep] = useState<Step>('status');
  const [setup, setSetup] = useState<TotpSetup | null>(null);
  const [codes, setCodes] = useState<string[]>([]);
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);

  const enabled = !!user?.totpEnabled;

  const reset = (next: Step = 'status') => {
    setStep(next);
    setCode('');
    setPassword('');
  };

  const close = () => {
    reset();
    setSetup(null);
    setCodes([]);
    onClose();
  };

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    try {
      await action();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(false);
    }
  };

  const start = () =>
    run(async () => {
      setSetup(await setupTotp());
      reset('setup');
    });

  const confirm = () =>
    run(async () => {
      setCodes(await enableTotp(code.trim()));
      setSetup(null);
      reset('codes');
      await refreshUser();
      enqueueSnackbar('Đã bật xác thực 2 lớp.');
    });

  const regenerate = () =>
    run(async () => {
      setCodes(await regenerateRecoveryCodes(code.trim()));
      reset('codes');
      await refreshUser();
    });

  const disable = () =>
    run(async () => {
      await disableTotp(password, code.trim());
      reset();
      await refreshUser();
      enqueueSnackbar('Đã tắt xác thực 2 lớp.');
    });

  const download = () => {
    const text = `Mã khôi phục Alert Aggregation (${user?.email ?? ''}) — mỗi mã dùng một lần\n\n${codes.join('\n')}\n`;
    const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = 'alert-aggregation-recovery-codes.txt';
    a.click();
    URL.revokeObjectURL(url);
  };

  const codeField = (label: string, recoveryAllowed = false) => (
    <TextField
      autoFocus
      size="small"
      label={label}
      value={code}
      onChange={(e) => setCode(e.target.value)}
      helperText={recoveryAllowed ? 'Mã 6 số từ app, hoặc một mã khôi phục.' : 'Mã 6 số từ app Authenticator.'}
      slotProps={{ htmlInput: { autoComplete: 'one-time-code' } }}
    />
  );

  return (
    <Dialog open={open} onClose={close} fullWidth maxWidth="xs">
      <DialogTitle>Xác thực 2 lớp</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          {step === 'status' && (
            <>
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                Khi bật, đăng nhập cần thêm mã 6 số từ app Authenticator trên điện thoại (Google Authenticator,
                Microsoft Authenticator, 2FAS…). Token API không bị ảnh hưởng.
              </Typography>
              {enabled ? (
                <Alert severity="success">
                  Đã bật. Còn <b>{user?.recoveryCodesLeft ?? 0}</b> mã khôi phục chưa dùng.
                </Alert>
              ) : (
                <Alert severity="info">Chưa bật.</Alert>
              )}
            </>
          )}

          {step === 'setup' && setup && (
            <>
              <Typography variant="body2">
                1. Quét mã QR bằng app Authenticator (hoặc nhập khoá bên dưới).
              </Typography>
              <Box
                component="img"
                alt="Mã QR thiết lập xác thực 2 lớp"
                src={`data:image/svg+xml;utf8,${encodeURIComponent(setup.qrSvg)}`}
                sx={{ width: 200, height: 200, alignSelf: 'center', bgcolor: 'common.white', borderRadius: 1 }}
              />
              <Typography
                variant="body2"
                sx={{ fontFamily: 'monospace', wordBreak: 'break-all', userSelect: 'all', textAlign: 'center' }}
              >
                {setup.secret.replace(/(.{4})/g, '$1 ').trim()}
              </Typography>
              <Typography variant="body2">2. Nhập mã 6 số app đang hiện để xác nhận (trong 10 phút).</Typography>
              {codeField('Mã xác thực')}
            </>
          )}

          {step === 'codes' && (
            <>
              <Alert severity="warning">
                Lưu các mã khôi phục này ở nơi an toàn. Mỗi mã dùng được một lần khi mất điện thoại. Đóng hộp
                thoại là không xem lại được.
              </Alert>
              <Box
                sx={{
                  display: 'grid',
                  gridTemplateColumns: 'repeat(2, 1fr)',
                  gap: 1,
                  p: 1.5,
                  borderRadius: 1,
                  bgcolor: 'background.neutral',
                  fontFamily: 'monospace',
                  userSelect: 'all',
                }}
              >
                {codes.map((c) => (
                  <Typography key={c} variant="body2" sx={{ fontFamily: 'monospace' }}>
                    {c}
                  </Typography>
                ))}
              </Box>
              <Stack direction="row" spacing={1}>
                <Button
                  size="small"
                  variant="outlined"
                  onClick={async () => {
                    if (await copy(codes.join('\n'))) enqueueSnackbar('Đã chép mã khôi phục');
                  }}
                >
                  Chép
                </Button>
                <Button size="small" variant="outlined" onClick={download}>
                  Tải về .txt
                </Button>
              </Stack>
            </>
          )}

          {step === 'regenerate' && (
            <>
              <Typography variant="body2">Mã khôi phục cũ sẽ hết hiệu lực ngay.</Typography>
              {codeField('Mã xác thực')}
            </>
          )}

          {step === 'disable' && (
            <>
              <Typography variant="body2">Sau khi tắt, đăng nhập chỉ cần email và mật khẩu.</Typography>
              <TextField
                size="small"
                type="password"
                label="Mật khẩu hiện tại"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                slotProps={{ htmlInput: { autoComplete: 'current-password' } }}
              />
              {codeField('Mã xác thực', true)}
            </>
          )}
        </Stack>
      </DialogContent>
      <DialogActions>
        {step === 'status' && !enabled && (
          <Button variant="contained" onClick={start} disabled={busy}>
            Bật
          </Button>
        )}
        {step === 'status' && enabled && (
          <>
            <Button color="error" onClick={() => reset('disable')} disabled={busy}>
              Tắt
            </Button>
            <Button onClick={() => reset('regenerate')} disabled={busy}>
              Tạo lại mã khôi phục
            </Button>
          </>
        )}
        {step === 'setup' && (
          <Button variant="contained" onClick={confirm} disabled={busy || !code.trim()}>
            Xác nhận
          </Button>
        )}
        {step === 'regenerate' && (
          <Button variant="contained" onClick={regenerate} disabled={busy || !code.trim()}>
            Tạo lại
          </Button>
        )}
        {step === 'disable' && (
          <Button variant="contained" color="error" onClick={disable} disabled={busy || !code.trim() || !password}>
            Tắt xác thực 2 lớp
          </Button>
        )}
        {(step === 'setup' || step === 'regenerate' || step === 'disable') && (
          <Button onClick={() => reset()} disabled={busy}>
            Huỷ
          </Button>
        )}
        <Button onClick={close}>{step === 'codes' ? 'Đã lưu, đóng' : 'Đóng'}</Button>
      </DialogActions>
    </Dialog>
  );
}
