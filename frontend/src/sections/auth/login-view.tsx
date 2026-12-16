'use client';

import { z } from 'zod';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';

import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import TextField from '@mui/material/TextField';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import InputAdornment from '@mui/material/InputAdornment';

import { useBoolean } from 'src/hooks/use-boolean';

import { GuestGuard } from 'src/auth/guard';
import { useAuthContext } from 'src/auth/hooks';
import AuthClassicLayout from 'src/layouts/auth/classic';

import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import FormProvider, { RHFTextField } from 'src/components/hook-form';

// ----------------------------------------------------------------------

export const LoginSchema = z.object({
  email: z.string().min(1, 'Nhập email').pipe(z.email('Email không hợp lệ')),
  password: z.string().min(1, 'Nhập mật khẩu'),
});

type LoginValues = z.infer<typeof LoginSchema>;

/** Bước nhập lớp thứ hai: mã 6 số từ app hoặc một mã khôi phục. */
type SecondStep = 'totp' | 'recovery' | null;

export function LoginView() {
  const { login } = useAuthContext();
  const password = useBoolean();
  const [errorMsg, setErrorMsg] = useState('');
  const [second, setSecond] = useState<SecondStep>(null);
  const [code, setCode] = useState('');
  const { enqueueSnackbar } = useSnackbar();

  const methods = useForm<LoginValues>({
    resolver: zodResolver(LoginSchema),
    defaultValues: { email: '', password: '' },
  });

  const {
    handleSubmit,
    formState: { isSubmitting },
  } = methods;

  const onSubmit = handleSubmit(async (data) => {
    try {
      setErrorMsg('');
      const factor =
        second === 'totp' ? { totpCode: code } : second === 'recovery' ? { recoveryCode: code } : undefined;
      const user = await login(data.email, data.password, factor);
      if (second === 'recovery') {
        enqueueSnackbar(`Đã dùng một mã khôi phục, còn ${user.recoveryCodesLeft ?? 0} mã.`, { variant: 'warning' });
      }
      // GuestGuard chuyển sang trang returnTo / Tổng quan khi đã đăng nhập.
    } catch (error: any) {
      if (error?.code === 'totp_required') {
        setSecond('totp');
        setCode('');
        return;
      }
      setErrorMsg(typeof error === 'string' ? error : error?.message || 'Đăng nhập thất bại');
    }
  });

  return (
    <GuestGuard>
      <AuthClassicLayout title="Tập trung mọi cảnh báo về một nơi">
        <Stack spacing={2} sx={{ mb: 5 }}>
          <Typography variant="h4">Đăng nhập Alert Aggregation</Typography>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>
            Cảnh báo từ Alertmanager của VM và OpenShift.
          </Typography>
        </Stack>

        <FormProvider methods={methods} onSubmit={onSubmit}>
          <Stack spacing={2.5}>
            {!!errorMsg && <Alert severity="error">{errorMsg}</Alert>}

            <RHFTextField name="email" label="Email" />

            <RHFTextField
              name="password"
              label="Mật khẩu"
              type={password.value ? 'text' : 'password'}
              slotProps={{
                input: {
                  endAdornment: (
                    <InputAdornment position="end">
                      <IconButton onClick={password.onToggle} edge="end">
                        <Iconify icon={password.value ? 'solar:eye-bold' : 'solar:eye-closed-bold'} />
                      </IconButton>
                    </InputAdornment>
                  ),
                },
              }}
            />

            {second && (
              <Stack spacing={1}>
                <TextField
                  autoFocus
                  label={second === 'totp' ? 'Mã xác thực (6 số)' : 'Mã khôi phục'}
                  placeholder={second === 'totp' ? '123456' : 'xxxxx-xxxxx'}
                  value={code}
                  onChange={(e) => setCode(e.target.value)}
                  helperText={
                    second === 'totp'
                      ? 'Mở app Authenticator trên điện thoại và nhập mã của Alert Aggregation.'
                      : 'Mỗi mã khôi phục chỉ dùng được một lần.'
                  }
                  slotProps={{
                    htmlInput: second === 'totp' ? { inputMode: 'numeric', autoComplete: 'one-time-code' } : {},
                  }}
                />
                <Button
                  size="small"
                  sx={{ alignSelf: 'flex-start' }}
                  onClick={() => {
                    setSecond(second === 'totp' ? 'recovery' : 'totp');
                    setCode('');
                  }}
                >
                  {second === 'totp' ? 'Mất điện thoại? Dùng mã khôi phục' : 'Dùng mã từ app Authenticator'}
                </Button>
              </Stack>
            )}

            <Button
              fullWidth
              color="inherit"
              size="large"
              type="submit"
              disabled={!!second && !code.trim()}
              variant="contained"
              loading={isSubmitting}
            >
              Đăng nhập
            </Button>
          </Stack>
        </FormProvider>
      </AuthClassicLayout>
    </GuestGuard>
  );
}
