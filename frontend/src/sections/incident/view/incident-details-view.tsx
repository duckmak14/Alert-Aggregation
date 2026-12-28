'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import Link from '@mui/material/Link';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Divider from '@mui/material/Divider';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import CardHeader from '@mui/material/CardHeader';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { paths } from 'src/routes/paths';
import { useRouter } from 'src/routes/hooks';
import { RouterLink } from 'src/routes/components';

import { fToNow, fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import {
  useIncident,
  joinIncident,
  errorMessage,
  deleteIncident,
  updateIncident,
  useUserOptions,
  addIncidentNote,
  useDestinations,
  postIncidentUpdate,
  detachIncidentGroup,
  attachIncidentGroups,
  removeIncidentResponder,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import { StatusLabel, SeverityLabel } from 'src/sections/alert/labels';

import type {
  IncidentStatus,
  IncidentDetails,
  IncidentMessage,
  IncidentSeverity,
  IncidentResponder,
} from 'src/types/alerting';

import { AddResponderDialog, AttachGroupsDialog } from '../incident-dialogs';
import {
  durationText,
  secondsBetween,
  INCIDENT_STATUSES,
  missingPostmortem,
  INCIDENT_SEVERITIES,
  IncidentStatusLabel,
  INCIDENT_STATUS_TEXT,
  IncidentSeverityLabel,
  PostmortemStatusLabel,
  describeIncidentEvent,
} from '../labels';

// ----------------------------------------------------------------------

const MESSAGE_STATE: Record<
  IncidentMessage['state'],
  { text: string; color: 'success' | 'info' | 'warning' | 'error' }
> = {
  sent: { text: 'đã gửi', color: 'success' },
  pending: { text: 'đang chờ gửi', color: 'info' },
  failed: { text: 'lỗi, đang thử lại', color: 'warning' },
  blocked: { text: 'bị chặn — Admin cần sửa Destination', color: 'error' },
};

function responderSource(r: IncidentResponder) {
  if (r.via === 'self') return 'tự tham gia';
  if (r.via === 'schedule') return `đang trực lịch ${r.scheduleName ?? '?'}`;
  return r.addedByName ? `do ${r.addedByName} thêm` : 'được thêm';
}

/** "40 phút", "1 giờ 20 phút", "2 ngày 3 giờ" (khớp tin Telegram). */
function duration(from: string, to: string) {
  const minutes = Math.max(
    0,
    Math.floor((new Date(to).getTime() - new Date(from).getTime()) / 60000)
  );
  const d = Math.floor(minutes / 1440);
  const h = Math.floor((minutes % 1440) / 60);
  const m = minutes % 60;
  if (d > 0) return h > 0 ? `${d} ngày ${h} giờ` : `${d} ngày`;
  if (h > 0) return m > 0 ? `${h} giờ ${m} phút` : `${h} giờ`;
  return `${m} phút`;
}

export function IncidentDetailsView({ id }: { id: string }) {
  const settings = useSettingsContext();
  const router = useRouter();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { incident, isLoading, error, mutate } = useIncident(id);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const [updateOpen, setUpdateOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [attachOpen, setAttachOpen] = useState(false);
  const [responderOpen, setResponderOpen] = useState(false);
  const [confirmResolve, setConfirmResolve] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const run = async (key: string, action: () => Promise<IncidentDetails | void>) => {
    setBusy(key);
    try {
      const updated = await action();
      if (updated) await mutate(updated, { revalidate: false });
      return true;
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
      return false;
    } finally {
      setBusy(null);
    }
  };

  if (!incident) {
    return (
      <Container maxWidth={settings.themeStretch ? false : 'xl'}>
        <EmptyContent
          filled
          title={isLoading ? 'Đang tải...' : 'Không tìm thấy Incident'}
          description={error ? errorMessage(error) : undefined}
          sx={{ py: 10 }}
        />
      </Container>
    );
  }

  const resolved = incident.status === 'resolved';
  const me = incident.responders.find((r) => r.userId === user?.id);
  const setStatus = (status: IncidentStatus) => run(status, () => updateIncident(id, { status }));
  const statusButton = (status: IncidentStatus, label: string, iconName: string) => (
    <Button
      key={status}
      size="small"
      variant="outlined"
      color="inherit"
      loading={busy === status}
      disabled={!!busy && busy !== status}
      startIcon={<Iconify icon={iconName} />}
      onClick={() => setStatus(status)}
    >
      {label}
    </Button>
  );

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading={`INC-${incident.number} ${incident.title}`}
        links={[
          { name: 'Tổng quan', href: paths.dashboard.root },
          { name: 'Incidents', href: paths.dashboard.incidents.root },
          { name: `INC-${incident.number}` },
        ]}
        sx={{ mb: 3 }}
      />

      <Card sx={{ p: 2.5, mb: 3 }}>
        <Stack
          direction={{ xs: 'column', md: 'row' }}
          spacing={2}
          sx={{ justifyContent: 'space-between' }}
        >
          <Stack spacing={1.5} sx={{ minWidth: 0, flex: 1 }}>
            <Stack
              direction="row"
              spacing={1}
              useFlexGap
              sx={{ alignItems: 'center', flexWrap: 'wrap' }}
            >
              <IncidentSeverityLabel severity={incident.severity} />
              <IncidentStatusLabel status={incident.status} />
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                {incident.groupCount} nhóm
                {incident.firingGroupCount > 0 && `, ${incident.firingGroupCount} firing`}
              </Typography>
            </Stack>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>
              Chỉ huy <b>{incident.commanderName ?? 'chưa có'}</b> · khai báo{' '}
              {fDateTime(incident.declaredAt, 'dd/MM HH:mm')}
              {incident.declaredByName && ` bởi ${incident.declaredByName}`}
              {incident.resolvedAt
                ? ` · đã xử lý sau ${duration(incident.declaredAt, incident.resolvedAt)}`
                : ` · mở ${fToNow(incident.declaredAt)}`}
              {' · '}Telegram: <b>{incident.destinationName ?? 'không gửi'}</b>
            </Typography>
            {incident.summary && (
              <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>
                <b>Ảnh hưởng:</b> {incident.summary}
              </Typography>
            )}
          </Stack>

          <Stack
            direction="row"
            spacing={1}
            useFlexGap
            sx={{
              flexWrap: 'wrap',
              alignItems: 'flex-start',
              justifyContent: { md: 'flex-end' },
              maxWidth: { md: 460 },
            }}
          >
            {!resolved && (
              <Button
                size="small"
                variant="contained"
                startIcon={<Iconify icon="solar:chat-round-line-bold" />}
                disabled={!!busy}
                onClick={() => setUpdateOpen(true)}
              >
                Viết cập nhật
              </Button>
            )}
            {!resolved &&
              INCIDENT_STATUSES.filter((s) => s !== 'resolved' && s !== incident.status).map((s) =>
                statusButton(s, INCIDENT_STATUS_TEXT[s], 'solar:flag-bold')
              )}
            {!resolved && (
              <Button
                size="small"
                variant="outlined"
                color="success"
                loading={busy === 'resolved'}
                disabled={!!busy && busy !== 'resolved'}
                startIcon={<Iconify icon="solar:check-circle-bold" />}
                onClick={() =>
                  incident.openGroupCount > 0 ? setConfirmResolve(true) : setStatus('resolved')
                }
              >
                Đã xử lý
              </Button>
            )}
            {resolved && statusButton('investigating', 'Mở lại', 'solar:restart-bold')}
            {incident.commanderId !== user?.id && !resolved && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                loading={busy === 'commander'}
                disabled={!!busy && busy !== 'commander'}
                startIcon={<Iconify icon="solar:user-hand-up-bold" />}
                onClick={() =>
                  run('commander', () => updateIncident(id, { commanderId: user?.id }))
                }
              >
                Nhận chỉ huy
              </Button>
            )}
            {!resolved && !me?.joinedAt && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                loading={busy === 'join'}
                disabled={!!busy && busy !== 'join'}
                startIcon={<Iconify icon="solar:hand-shake-bold" />}
                onClick={() => run('join', () => joinIncident(id))}
              >
                Tham gia
              </Button>
            )}
            <Button
              size="small"
              variant="outlined"
              color="inherit"
              disabled={!!busy}
              startIcon={<Iconify icon="solar:pen-bold" />}
              onClick={() => setEditOpen(true)}
            >
              Sửa
            </Button>
            {isAdmin && (
              <Button
                size="small"
                variant="outlined"
                color="error"
                disabled={!!busy}
                startIcon={<Iconify icon="solar:trash-bin-trash-bold" />}
                onClick={() => setConfirmDelete(true)}
              >
                Xoá
              </Button>
            )}
          </Stack>
        </Stack>
      </Card>

      <Grid container spacing={3}>
        <Grid size={{ xs: 12, md: 7 }}>
          <Card>
            <CardHeader
              title={`Alert Group (${incident.groups.length})`}
              action={
                <Button
                  size="small"
                  startIcon={<Iconify icon="mingcute:add-line" />}
                  onClick={() => setAttachOpen(true)}
                >
                  Gắn nhóm
                </Button>
              }
              sx={{ mb: 1 }}
            />
            {incident.groups.length === 0 && (
              <Typography variant="body2" sx={{ color: 'text.secondary', px: 2.5, pb: 2.5 }}>
                Chưa gắn nhóm nào.
              </Typography>
            )}
            <Stack divider={<Divider />}>
              {incident.groups.map((g) => (
                <Stack
                  key={g.id}
                  direction="row"
                  spacing={1.5}
                  sx={{ px: 2.5, py: 1.5, alignItems: 'center' }}
                >
                  <StatusLabel status={g.status} />
                  <Stack sx={{ minWidth: 0, flexGrow: 1 }}>
                    <Link
                      component={RouterLink}
                      href={paths.dashboard.alerts.details(g.id)}
                      variant="subtitle2"
                      noWrap
                    >
                      #{g.number} {g.title}
                    </Link>
                    <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
                      {g.firingCount} alert firing · {g.routeName ?? '—'}
                      {g.ownerName && ` · ${g.ownerName}`} · alert cuối {fToNow(g.lastAlertAt)}
                    </Typography>
                  </Stack>
                  <Box sx={{ display: { xs: 'none', sm: 'block' } }}>
                    <SeverityLabel severity={g.severity} />
                  </Box>
                  <Button
                    size="small"
                    color="inherit"
                    loading={busy === `detach-${g.id}`}
                    disabled={!!busy && busy !== `detach-${g.id}`}
                    onClick={() => run(`detach-${g.id}`, () => detachIncidentGroup(id, g.id))}
                  >
                    Gỡ
                  </Button>
                </Stack>
              ))}
            </Stack>
          </Card>

          {incident.suggestedGroups.length > 0 && (
            <Card sx={{ mt: 3 }}>
              <CardHeader
                title="Nhóm có thể liên quan"
                subheader="Nhóm đang mở cùng cluster và namespace với nhóm của Incident"
                sx={{ mb: 1 }}
              />
              <Stack divider={<Divider />}>
                {incident.suggestedGroups.map((g) => (
                  <Stack
                    key={g.id}
                    direction="row"
                    spacing={1.5}
                    sx={{ px: 2.5, py: 1.5, alignItems: 'center' }}
                  >
                    <StatusLabel status={g.status} />
                    <Stack sx={{ minWidth: 0, flexGrow: 1 }}>
                      <Link
                        component={RouterLink}
                        href={paths.dashboard.alerts.details(g.id)}
                        variant="subtitle2"
                        noWrap
                      >
                        #{g.number} {g.title}
                      </Link>
                      <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
                        {g.firingCount} alert firing · {g.routeName ?? '—'} · alert cuối{' '}
                        {fToNow(g.lastAlertAt)}
                      </Typography>
                    </Stack>
                    <Button
                      size="small"
                      loading={busy === `suggest-${g.id}`}
                      disabled={!!busy && busy !== `suggest-${g.id}`}
                      onClick={() => run(`suggest-${g.id}`, () => attachIncidentGroups(id, [g.id]))}
                    >
                      Gắn
                    </Button>
                  </Stack>
                ))}
              </Stack>
            </Card>
          )}
        </Grid>

        <Grid size={{ xs: 12, md: 5 }}>
          <Card sx={{ mb: 3 }}>
            <CardHeader
              title="Postmortem"
              action={<PostmortemStatusLabel status={incident.postmortemStatus} />}
              sx={{ mb: 1 }}
            />
            <Stack spacing={1.5} sx={{ px: 2.5, pb: 2.5 }}>
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                Bắt đầu {fDateTime(incident.startedAt, 'dd/MM HH:mm')} · MTTA{' '}
                <b>{durationText(secondsBetween(incident.startedAt, incident.declaredAt))}</b>
                {incident.resolvedAt && (
                  <>
                    {' '}
                    · MTTR{' '}
                    <b>{durationText(secondsBetween(incident.startedAt, incident.resolvedAt))}</b>
                  </>
                )}
              </Typography>
              {missingPostmortem(incident) && (
                <Label
                  color="warning"
                  variant="soft"
                  sx={{ textTransform: 'none', alignSelf: 'flex-start' }}
                >
                  Thiếu postmortem
                </Label>
              )}
              <Button
                variant={incident.postmortemStatus === 'none' ? 'contained' : 'outlined'}
                color="inherit"
                component={RouterLink}
                href={paths.dashboard.incidents.postmortem(id)}
                startIcon={<Iconify icon="solar:document-text-bold" />}
                sx={{ alignSelf: 'flex-start' }}
              >
                {incident.postmortemStatus === 'none' ? 'Viết postmortem' : 'Mở postmortem'}
              </Button>
            </Stack>
          </Card>

          <Card sx={{ mb: 3 }}>
            <CardHeader
              title={`Người hỗ trợ (${incident.responders.length})`}
              action={
                !resolved && (
                  <Button
                    size="small"
                    startIcon={<Iconify icon="mingcute:add-line" />}
                    onClick={() => setResponderOpen(true)}
                  >
                    Thêm
                  </Button>
                )
              }
              sx={{ mb: 1 }}
            />
            {incident.responders.length === 0 && (
              <Typography variant="body2" sx={{ color: 'text.secondary', px: 2.5, pb: 2.5 }}>
                Chưa có người hỗ trợ.
              </Typography>
            )}
            <Stack divider={<Divider />}>
              {incident.responders.map((r) => (
                <Stack
                  key={r.userId}
                  direction="row"
                  spacing={1.5}
                  sx={{ px: 2.5, py: 1.5, alignItems: 'center' }}
                >
                  <Stack sx={{ minWidth: 0, flexGrow: 1 }}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                      <Typography variant="subtitle2" noWrap>
                        {r.userName}
                      </Typography>
                      <Label
                        color={r.joinedAt ? 'success' : 'warning'}
                        sx={{ textTransform: 'none' }}
                      >
                        {r.joinedAt ? 'Đã tham gia' : 'Chưa tham gia'}
                      </Label>
                    </Stack>
                    <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                      {responderSource(r)} · {fToNow(r.addedAt)}
                      {!r.telegramLinked && ' · chưa liên kết Telegram'}
                    </Typography>
                  </Stack>
                  <Button
                    size="small"
                    color="inherit"
                    loading={busy === `responder-${r.userId}`}
                    disabled={!!busy && busy !== `responder-${r.userId}`}
                    onClick={() =>
                      run(`responder-${r.userId}`, () => removeIncidentResponder(id, r.userId))
                    }
                  >
                    Gỡ
                  </Button>
                </Stack>
              ))}
            </Stack>
          </Card>

          {incident.messages.length > 0 && (
            <Card sx={{ mb: 3 }}>
              <CardHeader title="Telegram" />
              <Stack spacing={1.5} sx={{ p: 2.5 }}>
                {incident.messages.map((m, index) => (
                  <Stack key={m.destinationId ?? `deleted-${index}`} spacing={0.5}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                      <Typography variant="subtitle2">
                        {m.destinationName ?? 'Destination đã xoá'}
                      </Typography>
                      <Label color={MESSAGE_STATE[m.state].color}>
                        {MESSAGE_STATE[m.state].text}
                      </Label>
                    </Stack>
                    {m.sentAt && (
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        Gửi tin gốc lúc {fDateTime(m.sentAt, 'dd/MM HH:mm:ss')}
                      </Typography>
                    )}
                    {m.lastError && m.state !== 'sent' && (
                      <Typography
                        variant="caption"
                        sx={{ color: 'error.main', wordBreak: 'break-word' }}
                      >
                        {m.lastError}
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
                placeholder="Ghi chú nội bộ (không gửi Telegram)..."
                value={note}
                onChange={(e) => setNote(e.target.value)}
                onKeyDown={async (e) => {
                  if (
                    e.key === 'Enter' &&
                    note.trim() &&
                    (await run('note', () => addIncidentNote(id, note)))
                  )
                    setNote('');
                }}
              />
              <Button
                variant="contained"
                loading={busy === 'note'}
                disabled={!note.trim()}
                onClick={async () => {
                  if (await run('note', () => addIncidentNote(id, note))) setNote('');
                }}
              >
                Gửi
              </Button>
            </Stack>
            <Stack spacing={2} sx={{ p: 2.5 }}>
              {incident.timeline.map((entry) => (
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
                    <Typography
                      variant="body2"
                      sx={{ wordBreak: 'break-word', whiteSpace: 'pre-wrap' }}
                    >
                      {entry.kind === 'note' ? (
                        <i>“{describeIncidentEvent(entry.kind, entry.detail)}”</i>
                      ) : entry.kind === 'update' ? (
                        <b>{describeIncidentEvent(entry.kind, entry.detail)}</b>
                      ) : (
                        describeIncidentEvent(entry.kind, entry.detail)
                      )}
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

      <Dialog fullWidth maxWidth="sm" open={updateOpen} onClose={() => setUpdateOpen(false)}>
        <UpdateForm
          incident={incident}
          onClose={() => setUpdateOpen(false)}
          onSubmit={(text, status) => run('update', () => postIncidentUpdate(id, text, status))}
        />
      </Dialog>

      <Dialog fullWidth maxWidth="sm" open={editOpen} onClose={() => setEditOpen(false)}>
        <EditForm
          incident={incident}
          onClose={() => setEditOpen(false)}
          onSubmit={(input) => run('edit', () => updateIncident(id, input))}
        />
      </Dialog>

      <AddResponderDialog
        open={responderOpen}
        incidentId={id}
        incidentNumber={incident.number}
        responderIds={incident.responders.map((r) => r.userId)}
        onClose={() => setResponderOpen(false)}
        onDone={(updated) => mutate(updated, { revalidate: false })}
      />

      <AttachGroupsDialog
        open={attachOpen}
        incidentId={id}
        incidentNumber={incident.number}
        attachedIds={incident.groups.map((g) => g.id)}
        onClose={() => setAttachOpen(false)}
        onDone={(updated) => mutate(updated, { revalidate: false })}
      />

      <ConfirmDialog
        open={confirmResolve}
        onClose={() => setConfirmResolve(false)}
        cancelText="Huỷ"
        title="Đánh dấu đã xử lý"
        content={`Còn ${incident.openGroupCount} nhóm chưa resolve. Đóng Incident không đổi trạng thái các nhóm; nhóm còn Firing sẽ chạy lại Escalation từ bước 1.`}
        action={
          <Button
            variant="contained"
            color="success"
            onClick={() => {
              setConfirmResolve(false);
              setStatus('resolved');
            }}
          >
            Đã xử lý
          </Button>
        }
      />

      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        cancelText="Huỷ"
        title={`Xoá INC-${incident.number}`}
        content="Xoá Incident và timeline của nó, gỡ các nhóm đang gắn. Tin Telegram đã gửi giữ nguyên. Không hoàn tác được."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              setConfirmDelete(false);
              if (await run('delete', () => deleteIncident(id))) {
                enqueueSnackbar(`Đã xoá INC-${incident.number}.`);
                router.push(paths.dashboard.incidents.root);
              }
            }}
          >
            Xoá
          </Button>
        }
      />
    </Container>
  );
}

// ----------------------------------------------------------------------

type UpdateFormProps = {
  incident: IncidentDetails;
  onClose: () => void;
  onSubmit: (text: string, status?: IncidentStatus) => Promise<boolean>;
};

/** Cập nhật tình hình: gửi reply Telegram; chọn trạng thái mới thì đổi luôn. */
function UpdateForm({ incident, onClose, onSubmit }: UpdateFormProps) {
  const [text, setText] = useState('');
  const [status, setStatus] = useState<IncidentStatus | ''>('');
  const [saving, setSaving] = useState(false);
  const invalid = !text.trim() || text.trim().length > 2000;

  const submit = async () => {
    setSaving(true);
    const done = await onSubmit(text.trim(), status || undefined);
    setSaving(false);
    if (done) onClose();
  };

  return (
    <>
      <DialogTitle>Cập nhật INC-{incident.number}</DialogTitle>
      <DialogContent>
        <Stack spacing={2.5} sx={{ pt: 1 }}>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>
            {incident.destinationName
              ? `Gửi reply vào tin Incident trên ${incident.destinationName}.`
              : 'Incident không gửi Telegram: cập nhật chỉ hiện trên web.'}
          </Typography>
          <TextField
            label="Tình hình hiện tại"
            value={text}
            onChange={(e) => setText(e.target.value)}
            multiline
            minRows={3}
            autoFocus
            helperText={`${text.trim().length}/2000`}
            error={text.trim().length > 2000}
          />
          <TextField
            select
            label="Đổi trạng thái"
            value={status}
            onChange={(e) => setStatus(e.target.value as IncidentStatus | '')}
            slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
          >
            <MenuItem value="">Giữ nguyên ({INCIDENT_STATUS_TEXT[incident.status]})</MenuItem>
            {INCIDENT_STATUSES.filter((s) => s !== incident.status).map((s) => (
              <MenuItem key={s} value={s}>
                {INCIDENT_STATUS_TEXT[s]}
              </MenuItem>
            ))}
          </TextField>
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" variant="outlined" onClick={onClose}>
          Huỷ
        </Button>
        <Button variant="contained" loading={saving} disabled={invalid} onClick={submit}>
          Gửi cập nhật
        </Button>
      </DialogActions>
    </>
  );
}

// ----------------------------------------------------------------------

type EditInput = {
  title?: string;
  severity?: IncidentSeverity;
  summary?: string;
  commanderId?: string;
  destinationId?: string | null;
};

type EditFormProps = {
  incident: IncidentDetails;
  onClose: () => void;
  onSubmit: (input: EditInput) => Promise<boolean>;
};

function EditForm({ incident, onClose, onSubmit }: EditFormProps) {
  const { destinations } = useDestinations();
  const { users } = useUserOptions();
  const commanderMissing =
    !!incident.commanderId && !users.some((u) => u.id === incident.commanderId);
  const [title, setTitle] = useState(incident.title);
  const [severity, setSeverity] = useState<IncidentSeverity>(incident.severity);
  const [summary, setSummary] = useState(incident.summary);
  const [commanderId, setCommanderId] = useState(incident.commanderId ?? '');
  const [destinationId, setDestinationId] = useState(incident.destinationId ?? '');
  const [saving, setSaving] = useState(false);
  const invalid = !title.trim() || title.trim().length > 200 || summary.trim().length > 2000;

  const submit = async () => {
    const input: EditInput = {};
    if (title.trim() !== incident.title) input.title = title.trim();
    if (severity !== incident.severity) input.severity = severity;
    if (summary.trim() !== incident.summary) input.summary = summary.trim();
    if (commanderId && commanderId !== incident.commanderId) input.commanderId = commanderId;
    if ((destinationId || null) !== incident.destinationId)
      input.destinationId = destinationId || null;
    if (Object.keys(input).length === 0) {
      onClose();
      return;
    }
    setSaving(true);
    const done = await onSubmit(input);
    setSaving(false);
    if (done) onClose();
  };

  return (
    <>
      <DialogTitle>Sửa INC-{incident.number}</DialogTitle>
      <DialogContent>
        <Stack spacing={2.5} sx={{ pt: 1 }}>
          <TextField
            label="Tiêu đề"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            helperText={`${title.trim().length}/200`}
          />
          <TextField
            select
            label="Mức độ"
            value={severity}
            onChange={(e) => setSeverity(e.target.value as IncidentSeverity)}
          >
            {INCIDENT_SEVERITIES.map((s) => (
              <MenuItem key={s} value={s}>
                {s.toUpperCase()}
              </MenuItem>
            ))}
          </TextField>
          <TextField
            label="Ảnh hưởng"
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
            multiline
            minRows={2}
            helperText={`${summary.trim().length}/2000`}
            error={summary.trim().length > 2000}
          />
          <TextField
            select
            label="Chỉ huy"
            value={commanderId}
            onChange={(e) => setCommanderId(e.target.value)}
          >
            {!incident.commanderId && <MenuItem value="">Chưa có</MenuItem>}
            {commanderMissing && (
              <MenuItem value={incident.commanderId ?? ''}>{incident.commanderName}</MenuItem>
            )}
            {users.map((u) => (
              <MenuItem key={u.id} value={u.id}>
                {u.name}
              </MenuItem>
            ))}
          </TextField>
          <TextField
            select
            label="Gửi Telegram tới"
            value={destinationId}
            onChange={(e) => setDestinationId(e.target.value)}
            helperText="Đổi nơi gửi: tin cũ giữ nguyên, nơi mới nhận một tin gốc mới."
            slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
          >
            <MenuItem value="">Không gửi</MenuItem>
            {destinations
              .filter((d) => (d.enabled && d.kind === 'telegram') || d.id === incident.destinationId)
              .map((d) => (
                <MenuItem key={d.id} value={d.id}>
                  {d.name}
                </MenuItem>
              ))}
          </TextField>
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" variant="outlined" onClick={onClose}>
          Huỷ
        </Button>
        <Button variant="contained" loading={saving} disabled={invalid} onClick={submit}>
          Lưu
        </Button>
      </DialogActions>
    </>
  );
}
