'use client';

import { useEffect } from 'react';

import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';

import { paths } from 'src/routes/paths';
import { useRouter, usePathname } from 'src/routes/hooks';

import { SplashScreen } from 'src/components/loading-screen';

import { ChangePasswordForm } from 'src/sections/auth/change-password-form';

import { useAuthContext } from '../hooks';

// ----------------------------------------------------------------------

type Props = {
  children: React.ReactNode;
};

export default function AuthGuard({ children }: Props) {
  const router = useRouter();
  const pathname = usePathname();
  const { loading, authenticated, user, logout } = useAuthContext();

  useEffect(() => {
    if (!loading && !authenticated) {
      const returnTo = new URLSearchParams({ returnTo: pathname }).toString();
      router.replace(`${paths.auth.login}?${returnTo}`);
    }
  }, [loading, authenticated, pathname, router]);

  if (loading || !authenticated) {
    return <SplashScreen />;
  }

  // Mật khẩu tạm (Admin vừa tạo / đặt lại): backend chặn mọi API khác tới khi đổi xong.
  if (user?.mustChangePassword) {
    return (
      <Box sx={{ minHeight: '100vh', display: 'flex', alignItems: 'center', justifyContent: 'center', p: 2 }}>
        <Card sx={{ p: { xs: 2.5, md: 4 }, width: 1, maxWidth: 440 }}>
          <Typography variant="h5" sx={{ mb: 1 }}>
            Đổi mật khẩu tạm
          </Typography>
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 3 }}>
            {user.email} đang dùng mật khẩu tạm do Admin cấp. Đặt mật khẩu mới để tiếp tục.
          </Typography>
          <ChangePasswordForm onDone={() => {}} submitText="Đặt mật khẩu mới" />
          <Button fullWidth color="inherit" sx={{ mt: 2 }} onClick={() => logout()}>
            Đăng xuất
          </Button>
        </Card>
      </Box>
    );
  }

  return <>{children}</>;
}
