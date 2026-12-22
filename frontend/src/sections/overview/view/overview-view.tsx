'use client';

import Card from '@mui/material/Card';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Divider from '@mui/material/Divider';
import Container from '@mui/material/Container';
import CardHeader from '@mui/material/CardHeader';
import Typography from '@mui/material/Typography';
import LinearProgress from '@mui/material/LinearProgress';

import { paths } from 'src/routes/paths';
import { RouterLink } from 'src/routes/components';

import { fToNow } from 'src/utils/format-time';

import { useSummary, useIncidents } from 'src/api/alerting';

import Iconify from 'src/components/iconify';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';

import { HeartbeatLabel } from 'src/sections/alert/labels';
import { IncidentStatusLabel, IncidentSeverityLabel } from 'src/sections/incident/labels';

// ----------------------------------------------------------------------

export function OverviewView() {
  const settings = useSettingsContext();
  const { summary, isLoading } = useSummary();
  const { incidents, total: openIncidents } = useIncidents({ status: 'open', pageSize: 5 });
  const totals = summary?.totals;

  const stats = [
    { title: 'Nhóm đang mở', value: totals?.open, icon: 'solar:bell-bing-bold-duotone', color: 'warning.main' },
    { title: 'Firing (chưa ai nhận)', value: totals?.firing, icon: 'solar:danger-triangle-bold-duotone', color: 'error.main' },
    { title: 'Critical đang mở', value: totals?.critical, icon: 'solar:fire-bold-duotone', color: 'error.dark' },
    { title: 'Resolved 24h', value: totals?.resolved24h, icon: 'solar:check-circle-bold-duotone', color: 'success.main' },
  ];
  const maxTop = Math.max(1, ...(summary?.topAlertnames.map((t) => t.count) ?? [1]));

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <Typography variant="h4" sx={{ mb: 5 }}>
        Tổng quan cảnh báo
      </Typography>

      {isLoading && <LinearProgress sx={{ mb: 3 }} />}

      <Grid container spacing={3}>
        {stats.map((stat) => (
          <Grid key={stat.title} size={{ xs: 12, sm: 6, md: 3 }}>
            <Card
              component={RouterLink}
              href={paths.dashboard.alerts.root}
              sx={{ p: 3, display: 'block', textDecoration: 'none', color: 'inherit' }}
            >
              <Stack
                direction="row"
                sx={{
                  alignItems: "center",
                  justifyContent: "space-between"
                }}>
                <Stack spacing={1}>
                  <Typography variant="subtitle2" sx={{ color: 'text.secondary' }}>
                    {stat.title}
                  </Typography>
                  <Typography variant="h3">{stat.value ?? '—'}</Typography>
                </Stack>
                <Iconify icon={stat.icon} width={48} sx={{ color: stat.color }} />
              </Stack>
            </Card>
          </Grid>
        ))}

        {openIncidents > 0 && (
          <Grid size={12}>
            <Card>
              <CardHeader
                title={`Incident đang mở (${openIncidents})`}
                avatar={<Iconify icon="solar:danger-triangle-bold-duotone" width={28} sx={{ color: 'error.main' }} />}
                action={
                  <Typography
                    component={RouterLink}
                    href={paths.dashboard.incidents.root}
                    variant="body2"
                    sx={{ color: 'text.secondary', textDecoration: 'none' }}
                  >
                    Xem tất cả
                  </Typography>
                }
              />
              <Stack divider={<Divider />} sx={{ mt: 2 }}>
                {incidents.map((i) => (
                  <Stack
                    key={i.id}
                    component={RouterLink}
                    href={paths.dashboard.incidents.details(i.id)}
                    direction="row"
                    spacing={1.5}
                    sx={{ alignItems: 'center', px: 3, py: 1.5, textDecoration: 'none', color: 'inherit' }}
                  >
                    <IncidentSeverityLabel severity={i.severity} />
                    <Stack sx={{ flexGrow: 1, minWidth: 0 }}>
                      <Typography variant="subtitle2" noWrap>
                        INC-{i.number} {i.title}
                      </Typography>
                      <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
                        Chỉ huy {i.commanderName ?? 'chưa có'} · {i.groupCount} nhóm
                        {i.firingGroupCount > 0 && `, ${i.firingGroupCount} firing`} · mở {fToNow(i.declaredAt)}
                      </Typography>
                    </Stack>
                    <IncidentStatusLabel status={i.status} />
                  </Stack>
                ))}
              </Stack>
            </Card>
          </Grid>
        )}

        <Grid size={{ xs: 12, md: 7 }}>
          <Card>
            <CardHeader title="Integrations" subheader="Heartbeat và số alert đang firing" />
            {summary?.byIntegration.length ? (
              <Stack divider={<Divider />} sx={{ mt: 2 }}>
                {summary.byIntegration.map((i) => (
                  <Stack
                    key={i.id}
                    direction="row"
                    spacing={2}
                    sx={{
                      alignItems: "center",
                      px: 3,
                      py: 1.5
                    }}>
                    <Stack sx={{ flexGrow: 1, minWidth: 0 }}>
                      <Typography variant="subtitle2" noWrap>
                        {i.name}
                      </Typography>
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        {i.lastReceivedAt ? `webhook ${fToNow(i.lastReceivedAt)}` : 'chưa nhận webhook'}
                      </Typography>
                    </Stack>
                    <HeartbeatLabel heartbeat={i.heartbeat} />
                    <Typography variant="h6" sx={{ width: 48, textAlign: 'right' }}>
                      {i.firingAlerts}
                    </Typography>
                  </Stack>
                ))}
              </Stack>
            ) : (
              <EmptyContent title="Chưa có Integration" sx={{ py: 6 }} />
            )}
          </Card>
        </Grid>

        <Grid size={{ xs: 12, md: 5 }}>
          <Card>
            <CardHeader title="Alert firing nhiều nhất" />
            {summary?.topAlertnames.length ? (
              <Stack spacing={2} sx={{ p: 3 }}>
                {summary.topAlertnames.map((t) => (
                  <Stack key={t.name} spacing={0.5}>
                    <Stack direction="row" sx={{
                      justifyContent: "space-between"
                    }}>
                      <Typography variant="body2" noWrap>
                        {t.name}
                      </Typography>
                      <Typography variant="subtitle2">{t.count}</Typography>
                    </Stack>
                    <LinearProgress variant="determinate" value={(t.count / maxTop) * 100} color="error" />
                  </Stack>
                ))}
              </Stack>
            ) : (
              <EmptyContent title="Không có alert nào firing" sx={{ py: 6 }} />
            )}
          </Card>
        </Grid>
      </Grid>
    </Container>
  );
}
