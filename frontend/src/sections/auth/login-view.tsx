'use client';

import { z } from 'zod';
import { useState } from 'react';
import { useForm } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';

import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import InputAdornment from '@mui/material/InputAdornment';

import { useBoolean } from 'src/hooks/use-boolean';

import { GuestGuard } from 'src/auth/guard';
import { useAuthContext } from 'src/auth/hooks';
import AuthClassicLayout from 'src/layouts/auth/classic';

import Iconify from 'src/components/iconify';
import FormProvider, { RHFTextField } from 'src/components/hook-form';

// ----------------------------------------------------------------------

export const LoginSchema = z.object({
  email: z.string().min(1, 'Nhập email').pipe(z.email('Email không hợp lệ')),
  password: z.string().min(1, 'Nhập mật khẩu'),
});

type LoginValues = z.infer<typeof LoginSchema>;

export function LoginView() {
  const { login } = useAuthContext();
  const password = useBoolean();
  const [errorMsg, setErrorMsg] = useState('');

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
      await login(data.email, data.password);
      // GuestGuard chuyển sang trang returnTo / Tổng quan khi đã đăng nhập.
    } catch (error: any) {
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

            <Button
              fullWidth
              color="inherit"
              size="large"
              type="submit"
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
