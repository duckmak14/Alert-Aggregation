/* eslint-disable perfectionist/sort-imports */
import 'src/global.css';

// i18n
import 'src/locales/i18n';

// ----------------------------------------------------------------------

import type { Metadata, Viewport } from 'next';

import { AppRouterCacheProvider } from '@mui/material-nextjs/v16-appRouter';

import ThemeProvider from 'src/theme';
import { LocalizationProvider } from 'src/locales';
import { interFont, dmSansFont, primaryFont, nunitoSansFont } from 'src/theme/typography';

import ProgressBar from 'src/components/progress-bar';
import { MotionLazy } from 'src/components/animate/motion-lazy';
import SnackbarProvider from 'src/components/snackbar/snackbar-provider';
import { SettingsDrawer, SettingsProvider } from 'src/components/settings';

import { AuthProvider } from 'src/auth/context/jwt';

// ----------------------------------------------------------------------

export const viewport: Viewport = {
  themeColor: '#00A76F',
  width: 'device-width',
  initialScale: 1,
};

export const metadata: Metadata = {
  title: { template: '%s | Alert Aggregation', default: 'Alert Aggregation' },
  description: 'Tập trung, tổng hợp và quản lý cảnh báo từ các Alertmanager (VM, OpenShift).',
  robots: { index: false, follow: false },
  // Không dùng favicon: icon rỗng để trình duyệt không tự tải /favicon.ico.
  icons: { icon: 'data:,' },
};

type Props = {
  children: React.ReactNode;
};

export default function RootLayout({ children }: Props) {
  return (
    <html
      lang="vi"
      className={`${primaryFont.className} ${interFont.variable} ${dmSansFont.variable} ${nunitoSansFont.variable}`}
      suppressHydrationWarning
    >
      <body>
        <AuthProvider>
          <LocalizationProvider>
            <SettingsProvider
              defaultSettings={{
                themeMode: 'light', // 'light' | 'dark'
                themeDirection: 'ltr', //  'rtl' | 'ltr'
                themeContrast: 'default', // 'default' | 'bold'
                themeLayout: 'vertical', // 'vertical' | 'horizontal' | 'mini'
                themeColorPresets: 'default', // 'default' | 'cyan' | 'purple' | 'blue' | 'orange' | 'red'
                themeStretch: false,
                themeFont: 'Public Sans',
                themeFontSize: 16,
              }}
            >
              <AppRouterCacheProvider options={{ key: 'css' }}>
                <ThemeProvider>
                  <MotionLazy>
                    <SnackbarProvider>
                      <SettingsDrawer />
                      <ProgressBar />
                      {children}
                    </SnackbarProvider>
                  </MotionLazy>
                </ThemeProvider>
              </AppRouterCacheProvider>
            </SettingsProvider>
          </LocalizationProvider>
        </AuthProvider>
      </body>
    </html>
  );
}
