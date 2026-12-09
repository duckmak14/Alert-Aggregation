'use client';

import Card from '@mui/material/Card';
import Grid from '@mui/material/Grid2';
import Stack from '@mui/material/Stack';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';

import Iconify from 'src/components/iconify';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';

// ----------------------------------------------------------------------
// Khung trang Tổng quan. Số liệu sẽ lấy từ GET /api/alerts/summary khi có backend.
// ----------------------------------------------------------------------

const STATS = [
  { title: 'Đang firing', icon: 'solar:danger-triangle-bold-duotone', color: 'error.main' },
  { title: 'Critical', icon: 'solar:fire-bold-duotone', color: 'error.dark' },
  { title: 'Warning', icon: 'solar:bell-bing-bold-duotone', color: 'warning.main' },
  { title: 'Resolved 24h', icon: 'solar:check-circle-bold-duotone', color: 'success.main' },
];

export function OverviewView() {
  const settings = useSettingsContext();

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <Typography variant="h4" sx={{ mb: 5 }}>
        Tổng quan cảnh báo
      </Typography>

      <Grid container spacing={3}>
        {STATS.map((stat) => (
          <Grid key={stat.title} size={{ xs: 12, sm: 6, md: 3 }}>
            <Card sx={{ p: 3 }}>
              <Stack direction="row" alignItems="center" justifyContent="space-between">
                <Stack spacing={1}>
                  <Typography variant="subtitle2" sx={{ color: 'text.secondary' }}>
                    {stat.title}
                  </Typography>
                  <Typography variant="h3">—</Typography>
                </Stack>
                <Iconify icon={stat.icon} width={48} sx={{ color: stat.color }} />
              </Stack>
            </Card>
          </Grid>
        ))}

        <Grid size={12}>
          <Card>
            <EmptyContent
              title="Chưa có dữ liệu"
              description="Biểu đồ theo thời gian, theo cluster / namespace sẽ hiện ở đây khi backend nhận được cảnh báo."
              sx={{ py: 10 }}
            />
          </Card>
        </Grid>
      </Grid>
    </Container>
  );
}
