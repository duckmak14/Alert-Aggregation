'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import Chip from '@mui/material/Chip';
import Grid from '@mui/material/Grid';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Tooltip from '@mui/material/Tooltip';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import Autocomplete from '@mui/material/Autocomplete';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { errorMessage, saveEscalationPolicy, useEscalationPolicies, deleteEscalationPolicy } from 'src/api/alerting';

import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';

import type { UserAdmin, OncallSchedule, EscalationStep, EscalationPolicy } from 'src/types/alerting';

// ----------------------------------------------------------------------

const MAX_STEPS = 10;

type StepForm = {
  kind: 'schedule' | 'user';
  scheduleId: string;
  user: UserAdmin | null;
  waitMinutes: string;
};

type FormState = {
  name: string;
  repeat: string;
  steps: StepForm[];
};

const inRange = (value: string, min: number, max: number) =>
  /^\d+$/.test(value.trim()) && Number(value) >= min && Number(value) <= max;

function stepValid(s: StepForm) {
  return inRange(s.waitMinutes, 1, 1440) && (s.kind === 'schedule' ? !!s.scheduleId : !!s.user);
}

/** "Lịch Ops" / "An" kèm cảnh báo cho người cụ thể chưa liên kết Telegram hoặc đã bị khoá. */
function StepChip({ step, index }: { step: EscalationStep; index: number }) {
  let warning: string | null = null;
  if (step.userId && step.disabled) warning = 'Tài khoản đã bị khoá, bước này không báo được';
  else if (step.userId && !step.telegramLinked) warning = 'Chưa liên kết Telegram: chỉ được nhắc tên, không có tin riêng';
  const target = step.scheduleName ? `Lịch ${step.scheduleName}` : (step.userName ?? '?');
  return (
    <Tooltip title={warning ?? ''}>
      <Chip
        size="small"
        variant="soft"
        color={step.disabled ? 'error' : warning ? 'warning' : 'default'}
        icon={
          warning ? (
            <Iconify icon="solar:danger-triangle-bold" width={16} />
          ) : (
            <Iconify icon={step.scheduleId ? 'solar:calendar-bold' : 'solar:user-bold'} width={16} />
          )
        }
        label={`${index + 1}. ${target} · chờ ${step.waitMinutes} phút`}
      />
    </Tooltip>
  );
}

type Props = {
  isAdmin: boolean;
  users: UserAdmin[];
  schedules: OncallSchedule[];
};

export function EscalationPolicies({ isAdmin, users, schedules }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const { policies, isLoading, mutate } = useEscalationPolicies();

  const [editing, setEditing] = useState<EscalationPolicy | 'new' | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState<EscalationPolicy | null>(null);

  const activeUsers = users.filter((u) => !u.disabledAt);
  const newStep = (): StepForm => ({
    kind: schedules.length ? 'schedule' : 'user',
    scheduleId: schedules[0]?.id ?? '',
    user: null,
    waitMinutes: '15',
  });

  const openForm = (row: EscalationPolicy | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? { name: '', repeat: '0', steps: [newStep()] }
        : {
            name: row.name,
            repeat: String(row.repeat),
            steps: row.steps.map((s) => ({
              kind: s.scheduleId ? 'schedule' : 'user',
              scheduleId: s.scheduleId ?? '',
              user: users.find((u) => u.id === s.userId) ?? null,
              waitMinutes: String(s.waitMinutes),
            })),
          }
    );
  };

  const setStep = (i: number, patch: Partial<StepForm>) =>
    form && setForm({ ...form, steps: form.steps.map((s, j) => (j === i ? { ...s, ...patch } : s)) });

  const moveStep = (i: number, delta: number) => {
    if (!form) return;
    const steps = [...form.steps];
    [steps[i], steps[i + delta]] = [steps[i + delta], steps[i]];
    setForm({ ...form, steps });
  };

  const formValid =
    !!form &&
    !!form.name.trim() &&
    inRange(form.repeat, 0, 5) &&
    form.steps.length > 0 &&
    form.steps.length <= MAX_STEPS &&
    form.steps.every(stepValid);

  const save = async () => {
    if (!editing || !form) return;
    setSaving(true);
    try {
      await saveEscalationPolicy(editing === 'new' ? null : editing.id, {
        name: form.name.trim(),
        repeat: Number(form.repeat),
        steps: form.steps.map((s) => ({
          scheduleId: s.kind === 'schedule' ? s.scheduleId : undefined,
          userId: s.kind === 'user' ? s.user?.id : undefined,
          waitMinutes: Number(s.waitMinutes),
        })),
      });
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ alignItems: 'flex-start', mb: 3, gap: 2 }}>
        <Typography variant="body2" sx={{ color: 'text.secondary', flexGrow: 1 }}>
          Nhóm Firing thuộc Route có Escalation policy được báo lần lượt theo các bước: mention trong group của
          Destination và nhắn riêng từ bot. Dừng khi nhóm được Acknowledge / Snooze / Resolve; firing lại thì chạy lại từ
          bước 1. Route có policy thì không chạy Reminder.
        </Typography>
        {isAdmin && (
          <Button
            variant="contained"
            startIcon={<Iconify icon="mingcute:add-line" />}
            onClick={() => openForm('new')}
            sx={{ flexShrink: 0 }}
          >
            Thêm policy
          </Button>
        )}
      </Stack>

      {!isLoading && !policies.length && (
        <Card sx={{ p: 3 }}>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>
            Chưa có Escalation policy nào.
          </Typography>
        </Card>
      )}

      <Grid container spacing={3}>
        {policies.map((row) => (
          <Grid key={row.id} size={{ xs: 12, md: 6 }}>
            <Card>
              <Stack direction="row" sx={{ alignItems: 'center', px: 2.5, pt: 2 }}>
                <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                  <Typography variant="h6" noWrap>
                    {row.name}
                  </Typography>
                  <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                    {row.steps.length} bước · {row.repeat ? `lặp thêm ${row.repeat} lượt` : 'không lặp'}
                  </Typography>
                </Box>
                {isAdmin && (
                  <>
                    <IconButton aria-label="Sửa Escalation policy" onClick={() => openForm(row)}>
                      <Iconify icon="solar:pen-bold" />
                    </IconButton>
                    <IconButton aria-label="Xoá Escalation policy" color="error" onClick={() => setRemoving(row)}>
                      <Iconify icon="solar:trash-bin-trash-bold" />
                    </IconButton>
                  </>
                )}
              </Stack>
              <Stack spacing={1.5} sx={{ px: 2.5, py: 2 }}>
                <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
                  {row.steps.map((s, i) => (
                    <StepChip key={i} step={s} index={i} />
                  ))}
                </Stack>
                <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                  Route dùng: {row.routes.length ? row.routes.join(', ') : '—'}
                </Typography>
              </Stack>
            </Card>
          </Grid>
        ))}
      </Grid>

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="md">
        <DialogTitle>{editing === 'new' ? 'Thêm Escalation policy' : 'Sửa Escalation policy'}</DialogTitle>
        {form && (
          <DialogContent>
            <Stack spacing={2.5} sx={{ pt: 1 }}>
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
                <TextField
                  fullWidth
                  label="Tên"
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                />
                <TextField
                  label="Lặp thêm (lượt)"
                  value={form.repeat}
                  onChange={(e) => setForm({ ...form, repeat: e.target.value })}
                  error={!inRange(form.repeat, 0, 5)}
                  helperText="0–5. Hết bước thì quay lại bước 1."
                  sx={{ minWidth: { sm: 200 } }}
                />
              </Stack>

              {form.steps.map((s, i) => (
                <Stack
                  key={i}
                  direction={{ xs: 'column', sm: 'row' }}
                  spacing={1.5}
                  sx={{ alignItems: { sm: 'flex-start' } }}
                >
                  <Typography variant="subtitle2" sx={{ pt: { sm: 2 }, minWidth: 56 }}>
                    Bước {i + 1}
                  </Typography>
                  <TextField
                    select
                    label="Báo cho"
                    value={s.kind}
                    onChange={(e) => setStep(i, { kind: e.target.value as StepForm['kind'] })}
                    sx={{ minWidth: 150 }}
                  >
                    <MenuItem value="schedule">Người đang trực</MenuItem>
                    <MenuItem value="user">Người cụ thể</MenuItem>
                  </TextField>
                  {s.kind === 'schedule' ? (
                    <TextField
                      select
                      fullWidth
                      label="Lịch trực"
                      value={s.scheduleId}
                      onChange={(e) => setStep(i, { scheduleId: e.target.value })}
                      error={!s.scheduleId}
                      helperText={schedules.length ? undefined : 'Chưa có lịch trực nào.'}
                    >
                      {schedules.map((sc) => (
                        <MenuItem key={sc.id} value={sc.id}>
                          {sc.name}
                        </MenuItem>
                      ))}
                    </TextField>
                  ) : (
                    <Autocomplete
                      fullWidth
                      options={activeUsers}
                      value={s.user}
                      onChange={(_, value) => setStep(i, { user: value })}
                      getOptionLabel={(u) => `${u.displayName} (${u.email})`}
                      isOptionEqualToValue={(a, b) => a.id === b.id}
                      renderInput={(params) => <TextField {...params} label="Người" error={!s.user} />}
                    />
                  )}
                  <TextField
                    label="Chờ (phút)"
                    value={s.waitMinutes}
                    onChange={(e) => setStep(i, { waitMinutes: e.target.value })}
                    error={!inRange(s.waitMinutes, 1, 1440)}
                    helperText="rồi sang bước kế"
                    sx={{ minWidth: 120 }}
                  />
                  <Stack direction="row" sx={{ pt: { sm: 1 } }}>
                    <IconButton aria-label="Lên" disabled={i === 0} onClick={() => moveStep(i, -1)}>
                      <Iconify icon="eva:arrow-ios-upward-fill" />
                    </IconButton>
                    <IconButton
                      aria-label="Xuống"
                      disabled={i === form.steps.length - 1}
                      onClick={() => moveStep(i, 1)}
                    >
                      <Iconify icon="eva:arrow-ios-downward-fill" />
                    </IconButton>
                    <IconButton
                      aria-label="Xoá bước"
                      color="error"
                      disabled={form.steps.length === 1}
                      onClick={() => setForm({ ...form, steps: form.steps.filter((_, j) => j !== i) })}
                    >
                      <Iconify icon="solar:trash-bin-trash-bold" />
                    </IconButton>
                  </Stack>
                </Stack>
              ))}
              <Box>
                <Button
                  size="small"
                  startIcon={<Iconify icon="mingcute:add-line" />}
                  disabled={form.steps.length >= MAX_STEPS}
                  onClick={() => setForm({ ...form, steps: [...form.steps, newStep()] })}
                >
                  Thêm bước
                </Button>
              </Box>
            </Stack>
          </DialogContent>
        )}
        <DialogActions>
          <Button color="inherit" variant="outlined" onClick={() => setEditing(null)}>
            Huỷ
          </Button>
          <Button variant="contained" loading={saving} disabled={!formValid} onClick={save}>
            Lưu
          </Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        cancelText="Huỷ"
        title={`Xoá Escalation policy ${removing?.name}?`}
        content="Policy đang được Route dùng thì không xoá được."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removing;
              setRemoving(null);
              if (!target) return;
              try {
                await deleteEscalationPolicy(target.id);
                mutate();
              } catch (e) {
                enqueueSnackbar(errorMessage(e), { variant: 'error' });
              }
            }}
          >
            Xoá
          </Button>
        }
      />
    </>
  );
}
