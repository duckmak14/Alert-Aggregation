'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import Checkbox from '@mui/material/Checkbox';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import CardHeader from '@mui/material/CardHeader';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';

import { paths } from 'src/routes/paths';

import { fToNow, fDateTime } from 'src/utils/format-time';

import {
  useIncident,
  errorMessage,
  usePostmortem,
  savePostmortem,
  useUserOptions,
  addPostmortemAction,
  setPostmortemPublished,
  updatePostmortemAction,
  deletePostmortemAction,
  downloadPostmortemMarkdown,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type {
  Postmortem,
  UserOption,
  IncidentDetails,
  PostmortemAction,
  PostmortemSections,
} from 'src/types/alerting';

import {
  durationText,
  secondsBetween,
  IncidentStatusLabel,
  IncidentSeverityLabel,
  PostmortemStatusLabel,
} from '../labels';

// ----------------------------------------------------------------------

const SECTIONS: { key: keyof PostmortemSections; label: string; placeholder: string }[] = [
  { key: 'summary', label: 'Tóm tắt', placeholder: 'Chuyện gì đã xảy ra, trong bao lâu.' },
  { key: 'impact', label: 'Ảnh hưởng', placeholder: 'Dịch vụ, người dùng, dữ liệu bị ảnh hưởng.' },
  {
    key: 'rootCause',
    label: 'Nguyên nhân',
    placeholder: 'Nguyên nhân gốc và điều kiện dẫn tới sự cố.',
  },
  { key: 'whatWentWell', label: 'Điều làm tốt', placeholder: '' },
  { key: 'whatWentWrong', label: 'Điều chưa tốt', placeholder: '' },
];

const EMPTY: PostmortemSections = {
  summary: '',
  impact: '',
  rootCause: '',
  whatWentWell: '',
  whatWentWrong: '',
};

/** ISO → giá trị ô `datetime-local` (giờ trình duyệt). */
function toLocalInput(iso: string) {
  return fDateTime(iso, "yyyy-MM-dd'T'HH:mm");
}

export function PostmortemView({ id }: { id: string }) {
  const settings = useSettingsContext();
  const { incident, isLoading, error, mutate: mutateIncident } = useIncident(id);
  const { postmortem, isLoading: pmLoading, mutate } = usePostmortem(id);

  if (!incident || pmLoading) {
    return (
      <Container maxWidth={settings.themeStretch ? false : 'xl'}>
        <EmptyContent
          filled
          title={isLoading || pmLoading ? 'Đang tải...' : 'Không tìm thấy Incident'}
          description={error ? errorMessage(error) : undefined}
          sx={{ py: 10 }}
        />
      </Container>
    );
  }

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <PostmortemForm
        key={postmortem ? 'existing' : 'new'}
        incident={incident}
        postmortem={postmortem ?? null}
        onSaved={async (p) => {
          await mutate(p, { revalidate: false });
          await mutateIncident();
        }}
      />
    </Container>
  );
}

// ----------------------------------------------------------------------

type FormProps = {
  incident: IncidentDetails;
  postmortem: Postmortem | null;
  onSaved: (p: Postmortem) => Promise<void>;
};

function PostmortemForm({ incident, postmortem, onSaved }: FormProps) {
  const { enqueueSnackbar } = useSnackbar();
  const { users } = useUserOptions();
  const [values, setValues] = useState<PostmortemSections>(() =>
    postmortem
      ? {
          summary: postmortem.summary,
          impact: postmortem.impact,
          rootCause: postmortem.rootCause,
          whatWentWell: postmortem.whatWentWell,
          whatWentWrong: postmortem.whatWentWrong,
        }
      : EMPTY
  );
  const [startedAt, setStartedAt] = useState(() => toLocalInput(incident.startedAt));
  const [busy, setBusy] = useState<string | null>(null);

  const saved = postmortem ?? EMPTY;
  const changedSections = SECTIONS.filter((s) => values[s.key].trim() !== saved[s.key]);
  const startedChanged = startedAt !== toLocalInput(incident.startedAt);
  const startedInvalid =
    !startedAt || new Date(startedAt).getTime() > new Date(incident.declaredAt).getTime();
  const dirty = !postmortem || changedSections.length > 0 || startedChanged;
  const published = postmortem?.status === 'published';
  const resolved = incident.status === 'resolved';

  const run = async (key: string, action: () => Promise<Postmortem | void>, done?: string) => {
    setBusy(key);
    try {
      const p = await action();
      if (p) await onSaved(p);
      if (done) enqueueSnackbar(done);
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
    }
  };

  const save = () =>
    run(
      'save',
      () =>
        savePostmortem(incident.id, {
          ...Object.fromEntries(changedSections.map((s) => [s.key, values[s.key]])),
          ...(startedChanged ? { startedAt: new Date(startedAt).toISOString() } : {}),
        }),
      postmortem ? 'Đã lưu' : 'Đã tạo postmortem'
    );

  return (
    <>
      <CustomBreadcrumbs
        heading={`Postmortem INC-${incident.number}`}
        links={[
          { name: 'Tổng quan', href: paths.dashboard.root },
          { name: 'Incidents', href: paths.dashboard.incidents.root },
          { name: `INC-${incident.number}`, href: paths.dashboard.incidents.details(incident.id) },
          { name: 'Postmortem' },
        ]}
        action={
          postmortem && (
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
              <Button
                variant="outlined"
                color="inherit"
                startIcon={<Iconify icon="solar:download-minimalistic-bold" />}
                loading={busy === 'md'}
                disabled={!!busy && busy !== 'md'}
                onClick={() =>
                  run('md', () => downloadPostmortemMarkdown(incident.id, incident.number))
                }
              >
                Tải Markdown
              </Button>
              {published ? (
                <Button
                  variant="outlined"
                  color="inherit"
                  loading={busy === 'publish'}
                  disabled={!!busy && busy !== 'publish'}
                  onClick={() =>
                    run('publish', () => setPostmortemPublished(incident.id, false), 'Đã về nháp')
                  }
                >
                  Về nháp
                </Button>
              ) : (
                <Button
                  variant="contained"
                  color="success"
                  startIcon={<Iconify icon="solar:check-circle-bold" />}
                  loading={busy === 'publish'}
                  disabled={(!!busy && busy !== 'publish') || !resolved || dirty}
                  onClick={() =>
                    run(
                      'publish',
                      () => setPostmortemPublished(incident.id, true),
                      'Đã công bố postmortem'
                    )
                  }
                >
                  Công bố
                </Button>
              )}
            </Stack>
          )
        }
        sx={{ mb: 3 }}
      />

      <Card sx={{ p: 2.5, mb: 3 }}>
        <Stack spacing={1.5}>
          <Stack
            direction="row"
            spacing={1}
            useFlexGap
            sx={{ alignItems: 'center', flexWrap: 'wrap' }}
          >
            <IncidentSeverityLabel severity={incident.severity} />
            <IncidentStatusLabel status={incident.status} />
            {postmortem ? (
              <PostmortemStatusLabel status={postmortem.status} />
            ) : (
              <Label variant="soft" sx={{ textTransform: 'none' }}>
                Chưa có
              </Label>
            )}
            <Typography variant="subtitle2" sx={{ minWidth: 0 }} noWrap>
              {incident.title}
            </Typography>
          </Stack>
          {postmortem && (
            <Typography variant="caption" sx={{ color: 'text.secondary' }}>
              Tạo bởi {postmortem.createdByName ?? '—'} {fToNow(postmortem.createdAt)} · sửa lần
              cuối bởi {postmortem.updatedByName ?? '—'} {fToNow(postmortem.updatedAt)}
              {postmortem.publishedAt && ` · công bố ${fDateTime(postmortem.publishedAt)}`}
            </Typography>
          )}
          {!published && !resolved && postmortem && (
            <Typography variant="caption" sx={{ color: 'warning.main' }}>
              Incident chưa xử lý xong: viết nháp được, công bố sau khi Incident đã xử lý.
            </Typography>
          )}
        </Stack>
      </Card>

      <Grid container spacing={3}>
        <Grid size={{ xs: 12, md: 7 }}>
          <Card>
            <CardHeader
              title="Nội dung"
              subheader="Markdown thuần, xuất nguyên văn khi tải Markdown"
            />
            <Stack spacing={2.5} sx={{ p: 2.5 }}>
              {SECTIONS.map((s) => (
                <TextField
                  key={s.key}
                  label={s.label}
                  placeholder={s.placeholder}
                  value={values[s.key]}
                  onChange={(e) => setValues((v) => ({ ...v, [s.key]: e.target.value }))}
                  multiline
                  minRows={s.key === 'summary' || s.key === 'rootCause' ? 4 : 2}
                  slotProps={{ inputLabel: { shrink: true }, htmlInput: { maxLength: 20000 } }}
                />
              ))}
              <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
                <Button
                  variant="contained"
                  loading={busy === 'save'}
                  disabled={(!!busy && busy !== 'save') || !dirty || startedInvalid}
                  onClick={save}
                >
                  {postmortem ? 'Lưu' : 'Tạo postmortem'}
                </Button>
              </Stack>
            </Stack>
          </Card>
        </Grid>

        <Grid size={{ xs: 12, md: 5 }}>
          <Card sx={{ mb: 3 }}>
            <CardHeader title="Mốc thời gian" />
            <Stack spacing={2} sx={{ p: 2.5 }}>
              <TextField
                type="datetime-local"
                label="Sự cố bắt đầu"
                value={startedAt}
                onChange={(e) => setStartedAt(e.target.value)}
                error={startedInvalid}
                helperText={
                  startedInvalid
                    ? 'Không được sau lúc khai báo.'
                    : 'Mặc định: lúc nhóm gắn sớm nhất bắt đầu. Bấm Lưu để đổi.'
                }
                slotProps={{ inputLabel: { shrink: true } }}
              />
              <Timing label="Khai báo" value={fDateTime(incident.declaredAt)} />
              <Timing
                label="Xử lý xong"
                value={incident.resolvedAt ? fDateTime(incident.resolvedAt) : '—'}
              />
              <Divider />
              <Timing
                label="MTTA (bắt đầu → khai báo)"
                value={durationText(secondsBetween(incident.startedAt, incident.declaredAt))}
              />
              <Timing
                label="MTTR (bắt đầu → xử lý xong)"
                value={durationText(secondsBetween(incident.startedAt, incident.resolvedAt))}
              />
            </Stack>
          </Card>

          <ActionsCard
            incidentId={incident.id}
            postmortem={postmortem}
            users={users}
            onSaved={onSaved}
          />
        </Grid>
      </Grid>
    </>
  );
}

function Timing({ label, value }: { label: string; value: string }) {
  return (
    <Stack direction="row" spacing={2} sx={{ justifyContent: 'space-between' }}>
      <Typography variant="body2" sx={{ color: 'text.secondary' }}>
        {label}
      </Typography>
      <Typography variant="subtitle2" sx={{ textAlign: 'right' }}>
        {value}
      </Typography>
    </Stack>
  );
}

// ----------------------------------------------------------------------

type ActionsProps = {
  incidentId: string;
  postmortem: Postmortem | null;
  users: UserOption[];
  onSaved: (p: Postmortem) => Promise<void>;
};

function ActionsCard({ incidentId, postmortem, users, onSaved }: ActionsProps) {
  const { enqueueSnackbar } = useSnackbar();
  const [title, setTitle] = useState('');
  const [ownerId, setOwnerId] = useState('');
  const [dueDate, setDueDate] = useState('');
  const [busy, setBusy] = useState<string | null>(null);

  const run = async (key: string, action: () => Promise<unknown>) => {
    setBusy(key);
    try {
      await action();
      return true;
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
      return false;
    } finally {
      setBusy(null);
    }
  };

  /** Sửa một việc rồi cập nhật danh sách trong postmortem. */
  const patch = (a: PostmortemAction, input: Parameters<typeof updatePostmortemAction>[1]) =>
    run(a.id, async () => {
      const updated = await updatePostmortemAction(a.id, input);
      if (postmortem) {
        await onSaved({
          ...postmortem,
          actions: postmortem.actions.map((x) => (x.id === a.id ? updated : x)),
        });
      }
    });

  const add = async () => {
    const ok = await run('add', async () => {
      const p = await addPostmortemAction(incidentId, {
        title,
        ownerId: ownerId || null,
        dueDate: dueDate || null,
      });
      await onSaved(p);
    });
    if (ok) {
      setTitle('');
      setOwnerId('');
      setDueDate('');
    }
  };

  const actions = postmortem?.actions ?? [];
  const open = actions.filter((a) => !a.doneAt).length;

  return (
    <Card>
      <CardHeader
        title={`Việc cần làm (${open}/${actions.length})`}
        subheader={postmortem ? undefined : 'Tạo postmortem trước để thêm việc.'}
        sx={{ mb: 1 }}
      />
      <Stack divider={<Divider />}>
        {actions.map((a) => (
          <Stack key={a.id} spacing={1} sx={{ px: 2.5, py: 1.5 }}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
              <Checkbox
                size="small"
                checked={!!a.doneAt}
                disabled={!!busy}
                onChange={(e) => patch(a, { done: e.target.checked })}
                sx={{ p: 0.5 }}
                slotProps={{ input: { 'aria-label': `Xong: ${a.title}` } }}
              />
              <Typography
                variant="body2"
                sx={{
                  flexGrow: 1,
                  pt: 0.5,
                  wordBreak: 'break-word',
                  ...(a.doneAt && { textDecoration: 'line-through', color: 'text.disabled' }),
                }}
              >
                {a.title}
              </Typography>
              {a.overdue && (
                <Label color="error" variant="soft" sx={{ textTransform: 'none', mt: 0.5 }}>
                  Quá hạn
                </Label>
              )}
              {!a.doneAt && (
                <IconButton
                  size="small"
                  aria-label={`Xoá việc: ${a.title}`}
                  disabled={!!busy}
                  onClick={() =>
                    run(a.id, async () => {
                      await deletePostmortemAction(a.id);
                      if (postmortem) {
                        await onSaved({
                          ...postmortem,
                          actions: postmortem.actions.filter((x) => x.id !== a.id),
                        });
                      }
                    })
                  }
                >
                  <Iconify icon="solar:trash-bin-trash-bold" width={18} />
                </IconButton>
              )}
            </Stack>
            <Stack direction="row" spacing={1} sx={{ pl: 4 }}>
              <TextField
                select
                size="small"
                label="Phụ trách"
                value={a.ownerId ?? ''}
                disabled={!!busy || !!a.doneAt}
                onChange={(e) => patch(a, { ownerId: e.target.value || null })}
                slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
                sx={{ flex: 1, minWidth: 120 }}
              >
                <MenuItem value="">Chưa có</MenuItem>
                {a.ownerId && !users.some((u) => u.id === a.ownerId) && (
                  <MenuItem value={a.ownerId}>{a.ownerName ?? '?'}</MenuItem>
                )}
                {users.map((u) => (
                  <MenuItem key={u.id} value={u.id}>
                    {u.name}
                  </MenuItem>
                ))}
              </TextField>
              <TextField
                type="date"
                size="small"
                label="Hạn"
                value={a.dueDate ?? ''}
                disabled={!!busy || !!a.doneAt}
                onChange={(e) => patch(a, { dueDate: e.target.value || null })}
                slotProps={{ inputLabel: { shrink: true } }}
                sx={{ width: 140, flexShrink: 0 }}
              />
            </Stack>
          </Stack>
        ))}
      </Stack>

      {postmortem && (
        <Stack spacing={1.5} sx={{ p: 2.5, pt: actions.length ? 2.5 : 0 }}>
          <TextField
            size="small"
            label="Việc mới"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && title.trim()) add();
            }}
            slotProps={{ htmlInput: { maxLength: 200 } }}
          />
          <Stack direction="row" spacing={1}>
            <TextField
              select
              size="small"
              label="Phụ trách"
              value={ownerId}
              onChange={(e) => setOwnerId(e.target.value)}
              slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
              sx={{ flex: 1, minWidth: 120 }}
            >
              <MenuItem value="">Chưa có</MenuItem>
              {users.map((u) => (
                <MenuItem key={u.id} value={u.id}>
                  {u.name}
                </MenuItem>
              ))}
            </TextField>
            <TextField
              type="date"
              size="small"
              label="Hạn"
              value={dueDate}
              onChange={(e) => setDueDate(e.target.value)}
              slotProps={{ inputLabel: { shrink: true } }}
              sx={{ width: 140, flexShrink: 0 }}
            />
          </Stack>
          <Button
            variant="outlined"
            startIcon={<Iconify icon="mingcute:add-line" />}
            loading={busy === 'add'}
            disabled={(!!busy && busy !== 'add') || !title.trim()}
            onClick={add}
            sx={{ alignSelf: 'flex-start' }}
          >
            Thêm việc
          </Button>
        </Stack>
      )}
    </Card>
  );
}
