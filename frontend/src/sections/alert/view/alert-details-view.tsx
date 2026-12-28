'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Menu from '@mui/material/Menu';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import MenuItem from '@mui/material/MenuItem';
import Collapse from '@mui/material/Collapse';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import CardHeader from '@mui/material/CardHeader';
import Typography from '@mui/material/Typography';

import { paths } from 'src/routes/paths';
import { useRouter } from 'src/routes/hooks';
import { RouterLink } from 'src/routes/components';

import { fToNow, fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import {
  errorMessage,
  useAlertGroup,
  unsilenceGroup,
  runGroupCommand,
  useGroupDeliveries,
  attachIncidentGroups,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import { DeclareIncidentDialog, AttachToIncidentDialog } from 'src/sections/incident/incident-dialogs';
import { suggestedSeverity, IncidentStatusLabel, IncidentSeverityLabel } from 'src/sections/incident/labels';

import type { Alert, GroupCommand, GroupMessage, DestinationDelivery } from 'src/types/alerting';

import { SilenceDialog } from '../silence-dialog';
import { StatusLabel, SeverityLabel, formatMatcher, describeTimeline } from '../labels';

// ----------------------------------------------------------------------

const SNOOZE_PRESETS = [
  { label: '30 phút', minutes: 30 },
  { label: '1 giờ', minutes: 60 },
  { label: '4 giờ', minutes: 240 },
  { label: '1 ngày', minutes: 1440 },
  { label: 'Không hạn', minutes: null },
];

const REASON: Record<string, string> = {
  alertmanager: 'Alertmanager',
  all_resolved: 'cả nhóm resolved',
  gone: 'vắng khỏi snapshot',
  heartbeat: 'Heartbeat có lại',
};

const MESSAGE_STATE: Record<GroupMessage['state'], { text: string; color: 'success' | 'info' | 'warning' | 'error' }> = {
  sent: { text: 'đã gửi', color: 'success' },
  pending: { text: 'đang chờ gửi', color: 'info' },
  failed: { text: 'lỗi, đang thử lại', color: 'warning' },
  blocked: { text: 'bị chặn — Admin cần sửa Destination', color: 'error' },
  storm: { text: 'trong tin tóm tắt bão', color: 'warning' },
};

const DELIVERY_STATE: Record<
  DestinationDelivery['status'],
  { text: string; color: 'default' | 'success' | 'warning' | 'error' }
> = {
  pending: { text: 'đang chờ', color: 'warning' },
  sent: { text: 'đã gửi', color: 'success' },
  failed: { text: 'lỗi', color: 'error' },
  skipped: { text: 'bỏ qua (Destination tắt)', color: 'default' },
};

const DELIVERY_EVENT: Record<DestinationDelivery['event'], string> = {
  opened: 'mở',
  severity_raised: 'tăng mức',
  resolved: 'đã resolve',
};

export function AlertDetailsView({ id }: { id: string }) {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const { enqueueSnackbar } = useSnackbar();
  const { group, isLoading, error, mutate } = useAlertGroup(id);
  const { deliveries } = useGroupDeliveries(id);
  const [busy, setBusy] = useState<string | null>(null);
  const [snoozeAnchor, setSnoozeAnchor] = useState<HTMLElement | null>(null);
  const [note, setNote] = useState('');
  const [silenceOpen, setSilenceOpen] = useState(false);
  const [declareOpen, setDeclareOpen] = useState(false);
  const [attachOpen, setAttachOpen] = useState(false);
  const router = useRouter();

  const unsilence = async () => {
    setBusy('unsilence');
    try {
      await unsilenceGroup(id);
      await mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
    }
  };

  const attachSuggested = async (incidentId: string) => {
    setBusy('suggested');
    try {
      await attachIncidentGroups(incidentId, [id]);
      await mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
    }
  };

  const run = async (command: GroupCommand, body?: object) => {
    setBusy(command);
    try {
      const updated = await runGroupCommand(id, command, body);
      await mutate(updated, { revalidate: false });
      if (command === 'notes') setNote('');
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
    }
  };

  if (!group) {
    return (
      <Container maxWidth={settings.themeStretch ? false : 'xl'}>
        <EmptyContent
          filled
          title={isLoading ? 'Đang tải...' : 'Không tìm thấy Alert Group'}
          description={error ? errorMessage(error) : undefined}
          sx={{ py: 10 }}
        />
      </Container>
    );
  }

  const open = group.status !== 'resolved';
  const action = (command: GroupCommand, label: string, iconName: string, color: 'primary' | 'inherit' = 'inherit') => (
    <Button
      key={command}
      size="small"
      variant={color === 'primary' ? 'contained' : 'outlined'}
      color={color}
      loading={busy === command}
      disabled={!!busy && busy !== command}
      startIcon={<Iconify icon={iconName} />}
      onClick={() => run(command)}
    >
      {label}
    </Button>
  );

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading={`#${group.number} ${group.title}`}
        links={[
          { name: 'Tổng quan', href: paths.dashboard.root },
          { name: 'Alert Group', href: paths.dashboard.alerts.root },
          { name: `#${group.number}` },
        ]}
        sx={{ mb: 3 }}
      />

      <Card sx={{ p: 2.5, mb: 3 }}>
        <Stack direction={{ xs: 'column', md: 'row' }} spacing={2} sx={{
          justifyContent: "space-between"
        }}>
          <Stack spacing={1.5}>
            <Stack
              direction="row"
              spacing={1}
              useFlexGap
              sx={{
                alignItems: "center",
                flexWrap: "wrap"
              }}>
              <StatusLabel status={group.status} />
              <SeverityLabel severity={group.severity} />
              {group.reopenCount > 0 && <Label color="secondary">Mở lại {group.reopenCount} lần</Label>}
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                {group.firingCount}/{group.alertCount} alert firing
              </Typography>
            </Stack>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>
              Route <b>{group.routeName ?? '—'}</b> · tạo {fDateTime(group.createdAt)}
              {group.ownerName && (
                <>
                  {' '}
                  · người nhận <b>{group.ownerName}</b>
                </>
              )}
              {group.snoozedUntil && <> · snooze tới {fDateTime(group.snoozedUntil)}</>}
              {group.oncall && (
                <>
                  {' '}
                  · đang trực <b>{group.oncall.userName ?? 'chưa ai'}</b> (lịch {group.oncall.scheduleName}
                  {group.oncall.userName && !group.oncall.telegramLinked && ', chưa liên kết Telegram'})
                </>
              )}
              {group.escalation && (
                <>
                  {' '}
                  · escalation <b>{group.escalation.policyName}</b>:{' '}
                  {group.escalation.nextAt && group.escalation.step <= group.escalation.steps
                    ? `bước kế ${group.escalation.step}/${group.escalation.steps}${
                        group.escalation.rounds > 1
                          ? ` (lượt ${group.escalation.round}/${group.escalation.rounds})`
                          : ''
                      } lúc ${fDateTime(group.escalation.nextAt, 'dd/MM HH:mm')}`
                    : 'đã báo hết các bước'}
                </>
              )}
              {group.resolvedAt && (
                <>
                  {' '}
                  · resolved {fToNow(group.resolvedAt)} ({group.resolvedBy === 'user' ? 'tay' : 'hệ thống'})
                </>
              )}
            </Typography>
            {group.incident && (
              <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="body2">Thuộc</Typography>
                <Link
                  component={RouterLink}
                  href={paths.dashboard.incidents.details(group.incident.id)}
                  variant="subtitle2"
                >
                  INC-{group.incident.number} {group.incident.title}
                </Link>
                <IncidentSeverityLabel severity={group.incident.severity} />
                <IncidentStatusLabel status={group.incident.status} />
              </Stack>
            )}
            {group.suggestedIncident && (
              <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                  Có thể thuộc
                </Typography>
                <Link
                  component={RouterLink}
                  href={paths.dashboard.incidents.details(group.suggestedIncident.id)}
                  variant="subtitle2"
                >
                  INC-{group.suggestedIncident.number} {group.suggestedIncident.title}
                </Link>
                <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                  (cùng cluster và namespace)
                </Typography>
                <Button
                  size="small"
                  loading={busy === 'suggested'}
                  disabled={!!busy && busy !== 'suggested'}
                  onClick={() => group.suggestedIncident && attachSuggested(group.suggestedIncident.id)}
                >
                  Gắn
                </Button>
              </Stack>
            )}
            <Stack direction="row" spacing={0.5} useFlexGap sx={{
              flexWrap: "wrap"
            }}>
              {Object.entries(group.groupKey).map(([k, v]) => (
                <Chip key={k} size="small" label={`${k}=${v || '""'}`} />
              ))}
            </Stack>
          </Stack>

          <Stack
            direction="row"
            spacing={1}
            useFlexGap
            sx={{
              flexWrap: "wrap",
              alignItems: "flex-start"
            }}>
            {open && group.status !== 'acknowledged' && action('ack', 'Acknowledge', 'solar:hand-shake-bold', 'primary')}
            {group.status === 'acknowledged' && group.ownerId !== user?.id && action('ack', 'Nhận thay', 'solar:user-hand-up-bold')}
            {group.status === 'acknowledged' && action('unack', 'Bỏ ack', 'solar:undo-left-bold')}
            {open && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                disabled={!!busy}
                startIcon={<Iconify icon="solar:alarm-sleep-bold" />}
                onClick={(e) => setSnoozeAnchor(e.currentTarget)}
              >
                Snooze
              </Button>
            )}
            {open && group.firingCount > 0 && group.silences.length === 0 && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                disabled={!!busy}
                startIcon={<Iconify icon="solar:bell-off-bold" />}
                onClick={() => setSilenceOpen(true)}
              >
                Silence
              </Button>
            )}
            {group.silences.length > 0 && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                loading={busy === 'unsilence'}
                disabled={!!busy && busy !== 'unsilence'}
                startIcon={<Iconify icon="solar:bell-bold" />}
                onClick={unsilence}
              >
                Gỡ silence
              </Button>
            )}
            {group.status === 'snoozed' && group.silences.length === 0 && action('unsnooze', 'Bỏ snooze', 'solar:alarm-bold')}
            {open && action('resolve', 'Resolve', 'solar:check-circle-bold')}
            {!open && group.resolvedBy === 'user' && action('unresolve', 'Mở lại', 'solar:restart-bold')}
            {(!group.incident || group.incident.status === 'resolved') && (
              <Button
                size="small"
                variant="outlined"
                color="error"
                disabled={!!busy}
                startIcon={<Iconify icon="solar:danger-triangle-bold" />}
                onClick={() => setDeclareOpen(true)}
              >
                Khai báo Incident
              </Button>
            )}
            <Button
              size="small"
              variant="outlined"
              color="inherit"
              disabled={!!busy}
              startIcon={<Iconify icon="solar:link-bold" />}
              onClick={() => setAttachOpen(true)}
            >
              {group.incident ? 'Chuyển Incident…' : 'Gắn vào Incident…'}
            </Button>
          </Stack>
        </Stack>
      </Card>

      <Menu anchorEl={snoozeAnchor} open={!!snoozeAnchor} onClose={() => setSnoozeAnchor(null)}>
        {SNOOZE_PRESETS.map((preset) => (
          <MenuItem
            key={preset.label}
            onClick={() => {
              setSnoozeAnchor(null);
              run('snooze', preset.minutes ? { minutes: preset.minutes } : {});
            }}
          >
            {preset.label}
          </MenuItem>
        ))}
      </Menu>

      <SilenceDialog
        open={silenceOpen}
        groupId={id}
        groupKey={group.groupKey}
        onClose={() => setSilenceOpen(false)}
        onDone={() => mutate()}
      />

      <DeclareIncidentDialog
        open={declareOpen}
        group={{ id, number: group.number, title: group.title, suggested: suggestedSeverity(group.severity) }}
        onClose={() => setDeclareOpen(false)}
        onDone={(incident) => router.push(paths.dashboard.incidents.details(incident.id))}
      />

      <AttachToIncidentDialog
        open={attachOpen}
        groupId={id}
        groupNumber={group.number}
        currentIncidentId={group.incident?.id ?? null}
        onClose={() => setAttachOpen(false)}
        onDone={() => mutate()}
      />

      <Grid container spacing={3}>
        <Grid size={{ xs: 12, md: 7 }}>
          <Card>
            <CardHeader title={`Alert (${group.alerts.length})`} sx={{ mb: 1 }} />
            <Stack divider={<Divider />}>
              {group.alerts.map((alert) => (
                <AlertRow key={alert.id} alert={alert} />
              ))}
            </Stack>
          </Card>
        </Grid>

        <Grid size={{ xs: 12, md: 5 }}>
          {group.silences.length > 0 && (
            <Card sx={{ mb: 3 }}>
              <CardHeader title="Silence trên Alertmanager" />
              <Stack spacing={1.5} sx={{ p: 2.5 }}>
                {group.silences.map((s) => (
                  <Stack key={`${s.integrationId}-${s.silenceId}`} spacing={0.5}>
                    <Typography variant="subtitle2">{s.integrationName}</Typography>
                    <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                      Hết hạn {fDateTime(s.endsAt, 'dd/MM HH:mm')} · tạo bởi {s.createdBy || '—'}
                    </Typography>
                    <Stack direction="row" spacing={0.5} useFlexGap sx={{ flexWrap: 'wrap' }}>
                      {s.matchers.map((m) => (
                        <Chip
                          key={m.name}
                          size="small"
                          variant="outlined"
                          label={formatMatcher(m)}
                        />
                      ))}
                    </Stack>
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
          {group.messages.length > 0 && (
            <Card sx={{ mb: 3 }}>
              <CardHeader title="Telegram" />
              <Stack spacing={1.5} sx={{ p: 2.5 }}>
                {group.stormId !== null && (
                  <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                    Nhóm mở trong lúc bão cảnh báo: gửi trong tin tóm tắt bão, không có tin gốc riêng. Thao tác trên web.
                  </Typography>
                )}
                {group.messages.map((m, index) => (
                  <Stack key={m.destinationId ?? `deleted-${index}`} spacing={0.5}>
                    <Stack direction="row" spacing={1} sx={{
                      alignItems: "center"
                    }}>
                      <Typography variant="subtitle2">{m.destinationName ?? 'Destination đã xoá'}</Typography>
                      <Label color={MESSAGE_STATE[m.state].color}>{MESSAGE_STATE[m.state].text}</Label>
                    </Stack>
                    {m.sentAt && (
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        Gửi tin gốc lúc {fDateTime(m.sentAt, 'dd/MM HH:mm:ss')}
                      </Typography>
                    )}
                    {m.lastError && m.state !== 'sent' && (
                      <Typography variant="caption" sx={{ color: 'error.main', wordBreak: 'break-word' }}>
                        {m.lastError}
                        {m.state === 'failed' && ` · thử lại ${fToNow(m.nextAttemptAt)}`}
                      </Typography>
                    )}
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
          {deliveries.length > 0 && (
            <Card sx={{ mb: 3 }}>
              <CardHeader title="Email / Webhook / Teams" />
              <Stack spacing={1.5} sx={{ p: 2.5 }}>
                {deliveries.map((d) => (
                  <Stack key={d.id} spacing={0.5}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                      <Typography variant="subtitle2">{d.destination}</Typography>
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        {DELIVERY_EVENT[d.event]}
                      </Typography>
                      <Label color={DELIVERY_STATE[d.status].color}>{DELIVERY_STATE[d.status].text}</Label>
                    </Stack>
                    {d.sentAt && (
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        Gửi lúc {fDateTime(d.sentAt, 'dd/MM HH:mm:ss')}
                      </Typography>
                    )}
                    {d.lastError && d.status !== 'sent' && (
                      <Typography variant="caption" sx={{ color: 'error.main', wordBreak: 'break-word' }}>
                        {d.lastError} · {d.attempts} lần thử
                      </Typography>
                    )}
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
          <Card>
            <CardHeader title="Timeline" />
            <Stack direction="row" spacing={1} sx={{ p: 2.5, pb: 1 }}>
              <TextField
                fullWidth
                size="small"
                placeholder="Thêm ghi chú..."
                value={note}
                onChange={(e) => setNote(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && note.trim()) run('notes', { text: note });
                }}
              />
              <Button
                variant="contained"
                loading={busy === 'notes'}
                disabled={!note.trim()}
                onClick={() => run('notes', { text: note })}
              >
                Gửi
              </Button>
            </Stack>
            <Stack spacing={2} sx={{ p: 2.5 }}>
              {group.timeline.map((entry) => (
                <Stack key={entry.id} direction="row" spacing={1.5}>
                  <Box
                    sx={{
                      mt: 0.75,
                      width: 8,
                      height: 8,
                      flexShrink: 0,
                      borderRadius: '50%',
                      bgcolor: entry.loud ? 'error.main' : 'text.disabled',
                    }}
                  />
                  <Stack spacing={0.25} sx={{ minWidth: 0 }}>
                    <Typography variant="body2" sx={{ wordBreak: 'break-word' }}>
                      {entry.kind === 'note' ? <i>“{describeTimeline(entry.kind, entry.detail)}”</i> : describeTimeline(entry.kind, entry.detail)}
                    </Typography>
                    <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                      {fDateTime(entry.at, 'dd/MM HH:mm:ss')} · {entry.actorName ?? 'hệ thống'}
                    </Typography>
                  </Stack>
                </Stack>
              ))}
            </Stack>
          </Card>
        </Grid>
      </Grid>
    </Container>
  );
}

// ----------------------------------------------------------------------

function AlertRow({ alert }: { alert: Alert }) {
  const [expanded, setExpanded] = useState(false);
  const summary = alert.annotations.summary ?? alert.annotations.message ?? alert.annotations.description;

  return (
    <Box sx={{ px: 2.5, py: 1.5, opacity: alert.status === 'firing' && !alert.moved ? 1 : 0.6 }}>
      <Stack
        direction="row"
        spacing={1}
        onClick={() => setExpanded((v) => !v)}
        sx={{
          alignItems: "center",
          cursor: 'pointer'
        }}>
        <Label color={alert.status === 'firing' ? 'error' : 'success'}>{alert.status}</Label>
        <Stack sx={{ minWidth: 0, flexGrow: 1 }}>
          <Typography variant="subtitle2" noWrap>
            {alert.alertname}
            {alert.instance && (
              <Typography component="span" variant="body2" sx={{ color: 'text.secondary' }}>
                {' '}
                · {alert.namespace ? `${alert.namespace}/` : ''}
                {alert.instance}
              </Typography>
            )}
          </Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
            {alert.integrationName} · từ {fDateTime(alert.startsAt)}
            {alert.endsAt && ` · tới ${fDateTime(alert.endsAt)}`}
            {alert.resolvedReason && ` (${REASON[alert.resolvedReason]})`}
            {alert.moved && ' · đã chuyển sang nhóm khác'}
          </Typography>
        </Stack>
        <Iconify icon={expanded ? 'eva:arrow-ios-upward-fill' : 'eva:arrow-ios-downward-fill'} />
      </Stack>

      {summary && (
        <Typography variant="body2" sx={{ mt: 1 }}>
          {summary}
        </Typography>
      )}

      <Collapse in={expanded} unmountOnExit>
        <Stack
          direction="row"
          spacing={0.5}
          useFlexGap
          sx={{
            flexWrap: "wrap",
            mt: 1.5
          }}>
          {Object.entries(alert.labels).map(([k, v]) => (
            <Chip key={k} size="small" variant="outlined" label={`${k}=${v}`} />
          ))}
        </Stack>
        {Object.entries(alert.annotations).map(([k, v]) => (
          <Typography key={k} variant="caption" component="div" sx={{ mt: 1, wordBreak: 'break-word' }}>
            <b>{k}:</b> {v}
          </Typography>
        ))}
        {alert.generatorUrl && (
          <Link href={alert.generatorUrl} target="_blank" rel="noopener" variant="caption" sx={{ display: 'block', mt: 1 }}>
            Mở trong Prometheus
          </Link>
        )}
      </Collapse>
    </Box>
  );
}
