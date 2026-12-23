'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Tab from '@mui/material/Tab';
import Card from '@mui/material/Card';
import Chip from '@mui/material/Chip';
import Grid from '@mui/material/Grid';
import Tabs from '@mui/material/Tabs';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Divider from '@mui/material/Divider';
import Tooltip from '@mui/material/Tooltip';
import Collapse from '@mui/material/Collapse';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import Autocomplete from '@mui/material/Autocomplete';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { paths } from 'src/routes/paths';

import { fDateTime } from 'src/utils/format-time';

import { CONFIG } from 'src/config-global';
import { useAuthContext } from 'src/auth/hooks';
import {
  useUsers,
  errorMessage,
  useOncallShifts,
  saveOncallSchedule,
  useOncallSchedules,
  createOncallOverride,
  deleteOncallOverride,
  deleteOncallSchedule,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { UserAdmin, OncallSlot, OncallSchedule, OncallOverride } from 'src/types/alerting';

import { EscalationPolicies } from '../escalation-policies';

// ----------------------------------------------------------------------

const TIME = 'dd/MM HH:mm';

type FormState = {
  name: string;
  members: UserAdmin[];
  shiftDays: string;
  handoffTime: string;
  startDate: string;
};

/** Ngày hôm nay theo giờ Việt Nam, dạng YYYY-MM-DD. */
function todayVn() {
  return new Date(Date.now() + 7 * 3600 * 1000).toISOString().slice(0, 10);
}

/** Giá trị cho ô `datetime-local` (giờ của trình duyệt). */
function toLocalInput(date: Date) {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(
    date.getMinutes()
  )}`;
}

const inRange = (value: string, min: number, max: number) =>
  /^\d+$/.test(value.trim()) && Number(value) >= min && Number(value) <= max;

function shiftLabel(days: number) {
  if (days === 1) return 'mỗi ngày';
  if (days === 7) return 'mỗi tuần';
  return `${days} ngày`;
}

function SlotText({ slot, empty }: { slot: OncallSlot | null; empty: string }) {
  if (!slot) {
    return (
      <Typography variant="body2" sx={{ color: 'text.disabled' }}>
        {empty}
      </Typography>
    );
  }
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
      <Typography variant="subtitle2">{slot.name}</Typography>
      {slot.isOverride && <Label color="info">trực thay</Label>}
      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
        {fDateTime(slot.start, TIME)} → {fDateTime(slot.end, TIME)}
      </Typography>
    </Stack>
  );
}

// ----------------------------------------------------------------------

function ScheduleShifts({
  schedule,
  onRemoveOverride,
}: {
  schedule: OncallSchedule;
  onRemoveOverride: (o: OncallOverride) => void;
}) {
  const { shifts, overrides, isLoading } = useOncallShifts(schedule.id);

  return (
    <Box sx={{ px: 2.5, pb: 2.5 }}>
      <Typography variant="overline" sx={{ color: 'text.secondary' }}>
        Các ca trong 14 ngày tới
      </Typography>
      <Table size="small">
        <TableHead>
          <TableRow>
            <TableCell>Người trực</TableCell>
            <TableCell>Từ</TableCell>
            <TableCell>Đến</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {shifts.map((s) => (
            <TableRow key={`${s.start}-${s.userId}`}>
              <TableCell>
                {s.name} {s.isOverride && <Label color="info">trực thay</Label>}
              </TableCell>
              <TableCell>{fDateTime(s.start, TIME)}</TableCell>
              <TableCell>{fDateTime(s.end, TIME)}</TableCell>
            </TableRow>
          ))}
          {!isLoading && !shifts.length && (
            <TableRow>
              <TableCell colSpan={3} sx={{ color: 'text.disabled' }}>
                Chưa có ca nào (lịch chưa tới ngày bắt đầu hoặc không có thành viên).
              </TableCell>
            </TableRow>
          )}
        </TableBody>
      </Table>

      <Typography variant="overline" component="div" sx={{ color: 'text.secondary', mt: 2 }}>
        Ca thay tạm
      </Typography>
      {overrides.length ? (
        <Table size="small">
          <TableBody>
            {overrides.map((o) => (
              <TableRow key={o.id}>
                <TableCell>{o.userName}</TableCell>
                <TableCell>
                  {fDateTime(o.startsAt, TIME)} → {fDateTime(o.endsAt, TIME)}
                </TableCell>
                <TableCell sx={{ color: 'text.secondary' }}>tạo bởi {o.createdByName}</TableCell>
                <TableCell align="right" padding="checkbox">
                  {o.canDelete && (
                    <IconButton color="error" aria-label="Xoá ca thay tạm" onClick={() => onRemoveOverride(o)}>
                      <Iconify icon="solar:trash-bin-trash-bold" />
                    </IconButton>
                  )}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : (
        <Typography variant="body2" sx={{ color: 'text.disabled' }}>
          Không có ca thay tạm nào sắp tới.
        </Typography>
      )}
    </Box>
  );
}

// ----------------------------------------------------------------------

export function OncallListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { schedules, isLoading, mutate } = useOncallSchedules();
  const { users } = useUsers(isAdmin);

  const [expanded, setExpanded] = useState<string | null>(null);
  const [editing, setEditing] = useState<OncallSchedule | 'new' | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState<OncallSchedule | null>(null);

  const [overrideFor, setOverrideFor] = useState<OncallSchedule | null>(null);
  const [overrideUser, setOverrideUser] = useState<UserAdmin | null>(null);
  const [overrideStart, setOverrideStart] = useState('');
  const [overrideEnd, setOverrideEnd] = useState('');
  const [removingOverride, setRemovingOverride] = useState<OncallOverride | null>(null);
  const [shiftsVersion, setShiftsVersion] = useState(0);
  const [tab, setTab] = useState<'schedules' | 'escalation'>(
    CONFIG.showOncallSchedules ? 'schedules' : 'escalation'
  );
  const title = CONFIG.showOncallSchedules ? 'Lịch trực' : 'Escalation';

  const activeUsers = users.filter((u) => !u.disabledAt);

  const openForm = (row: OncallSchedule | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? { name: '', members: [], shiftDays: '7', handoffTime: '09:00', startDate: todayVn() }
        : {
            name: row.name,
            members: row.members
              .map((m) => users.find((u) => u.id === m.userId))
              .filter((u): u is UserAdmin => !!u),
            shiftDays: String(row.shiftDays),
            handoffTime: row.handoffTime,
            startDate: row.startDate,
          }
    );
  };

  const formValid =
    !!form &&
    !!form.name.trim() &&
    form.members.length > 0 &&
    inRange(form.shiftDays, 1, 28) &&
    /^\d{2}:\d{2}$/.test(form.handoffTime) &&
    /^\d{4}-\d{2}-\d{2}$/.test(form.startDate);

  const save = async () => {
    if (!editing || !form) return;
    setSaving(true);
    try {
      await saveOncallSchedule(editing === 'new' ? null : editing.id, {
        name: form.name.trim(),
        memberIds: form.members.map((m) => m.id),
        shiftDays: Number(form.shiftDays),
        handoffTime: form.handoffTime,
        startDate: form.startDate,
      });
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const openOverride = (row: OncallSchedule) => {
    const now = new Date();
    now.setSeconds(0, 0);
    setOverrideFor(row);
    setOverrideUser(null);
    setOverrideStart(toLocalInput(now));
    setOverrideEnd(toLocalInput(new Date(now.getTime() + 24 * 3600 * 1000)));
  };

  const overrideValid =
    !!overrideStart &&
    !!overrideEnd &&
    new Date(overrideEnd) > new Date(overrideStart) &&
    (!isAdmin || !!overrideUser);

  const saveOverride = async () => {
    if (!overrideFor) return;
    setSaving(true);
    try {
      await createOncallOverride(overrideFor.id, {
        userId: isAdmin ? overrideUser?.id : undefined,
        startsAt: new Date(overrideStart).toISOString(),
        endsAt: new Date(overrideEnd).toISOString(),
      });
      enqueueSnackbar(`Đã thêm ca thay tạm cho ${overrideFor.name}.`);
      setOverrideFor(null);
      setShiftsVersion((v) => v + 1);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading={title}
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: title }]}
        action={
          isAdmin &&
          tab === 'schedules' && (
            <Button variant="contained" startIcon={<Iconify icon="mingcute:add-line" />} onClick={() => openForm('new')}>
              Thêm lịch trực
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      {CONFIG.showOncallSchedules && (
        <Tabs value={tab} onChange={(_, value) => setTab(value)} sx={{ mb: 3 }}>
          <Tab value="schedules" label="Lịch trực" />
          <Tab value="escalation" label="Escalation" />
        </Tabs>
      )}

      {tab === 'escalation' && <EscalationPolicies isAdmin={isAdmin} users={users} schedules={schedules} />}

      {tab === 'schedules' && (
        <>
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 3 }}>
            Mỗi lịch là một vòng xoay: thành viên trực lần lượt theo thứ tự, mỗi ca dài N ngày, bàn giao vào giờ cố định
            (giờ Việt Nam). Ca thay tạm phủ lên vòng xoay. Gắn lịch cho Route ở màn Routes để tin Telegram của nhóm đang mở
            hiện người đang trực.
          </Typography>

          {!isLoading && !schedules.length && (
            <Card sx={{ p: 3 }}>
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                Chưa có lịch trực nào.
              </Typography>
            </Card>
          )}

          <Grid container spacing={3}>
            {schedules.map((row) => (
              <Grid key={row.id} size={{ xs: 12, md: 6 }}>
                <Card>
                  <Stack direction="row" sx={{ alignItems: 'center', px: 2.5, pt: 2 }}>
                    <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                      <Typography variant="h6" noWrap>
                        {row.name}
                      </Typography>
                      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                        Ca {shiftLabel(row.shiftDays)} · bàn giao {row.handoffTime} · từ{' '}
                        {row.startDate.split('-').reverse().join('/')}
                      </Typography>
                    </Box>
                    {isAdmin && (
                      <>
                        <IconButton aria-label="Sửa lịch trực" onClick={() => openForm(row)}>
                          <Iconify icon="solar:pen-bold" />
                        </IconButton>
                        <IconButton aria-label="Xoá lịch trực" color="error" onClick={() => setRemoving(row)}>
                          <Iconify icon="solar:trash-bin-trash-bold" />
                        </IconButton>
                      </>
                    )}
                  </Stack>

                  <Stack spacing={1.5} sx={{ px: 2.5, py: 2 }}>
                    <Box>
                      <Typography variant="overline" sx={{ color: 'text.secondary' }}>
                        Đang trực
                      </Typography>
                      <SlotText slot={row.current} empty="Chưa ai trực" />
                    </Box>
                    <Box>
                      <Typography variant="overline" sx={{ color: 'text.secondary' }}>
                        Ca kế
                      </Typography>
                      <SlotText slot={row.next} empty="—" />
                    </Box>
                    <Box>
                      <Typography variant="overline" sx={{ color: 'text.secondary' }}>
                        Thành viên (theo thứ tự)
                      </Typography>
                      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mt: 0.5 }}>
                        {row.members.map((m, i) => {
                          let warning: string | null = null;
                          if (m.disabled) warning = 'Tài khoản đã bị khoá nhưng vẫn trong vòng xoay';
                          else if (!m.telegramLinked) warning = 'Chưa liên kết Telegram, sẽ không nhận được tin riêng';
                          return (
                            <Tooltip key={m.userId} title={warning ?? m.email}>
                              <Chip
                                size="small"
                                variant="soft"
                                color={m.disabled ? 'error' : warning ? 'warning' : 'default'}
                                icon={warning ? <Iconify icon="solar:danger-triangle-bold" width={16} /> : undefined}
                                label={`${i + 1}. ${m.name}`}
                              />
                            </Tooltip>
                          );
                        })}
                      </Stack>
                    </Box>
                    <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                      Route dùng: {row.routes.length ? row.routes.join(', ') : '—'}
                    </Typography>
                  </Stack>

                  <Divider />
                  <Stack direction="row" spacing={1} sx={{ px: 2.5, py: 1.5 }}>
                    <Button
                      size="small"
                      color="inherit"
                      startIcon={<Iconify icon={expanded === row.id ? 'eva:arrow-ios-upward-fill' : 'eva:arrow-ios-downward-fill'} />}
                      onClick={() => setExpanded(expanded === row.id ? null : row.id)}
                    >
                      Các ca sắp tới
                    </Button>
                    <Box sx={{ flexGrow: 1 }} />
                    <Button
                      size="small"
                      variant="outlined"
                      startIcon={<Iconify icon="solar:user-plus-bold" />}
                      onClick={() => openOverride(row)}
                    >
                      Trực thay
                    </Button>
                  </Stack>
                  <Collapse in={expanded === row.id} unmountOnExit>
                    <ScheduleShifts
                      key={shiftsVersion}
                      schedule={row}
                      onRemoveOverride={(o) => setRemovingOverride(o)}
                    />
                  </Collapse>
                </Card>
              </Grid>
            ))}
          </Grid>
        </>
      )}

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{editing === 'new' ? 'Thêm lịch trực' : 'Sửa lịch trực'}</DialogTitle>
        {form && (
          <DialogContent>
            <Stack spacing={2.5} sx={{ pt: 1 }}>
              <TextField label="Tên" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
              <Autocomplete
                multiple
                options={activeUsers}
                value={form.members}
                onChange={(_, value) => setForm({ ...form, members: value })}
                getOptionLabel={(u) => `${u.displayName} (${u.email})`}
                isOptionEqualToValue={(a, b) => a.id === b.id}
                renderValue={(value, getItemProps) =>
                  value.map((u, i) => {
                    const { key, ...props } = getItemProps({ index: i });
                    return <Chip key={key} {...props} size="small" label={`${i + 1}. ${u.displayName}`} />;
                  })
                }
                renderInput={(params) => (
                  <TextField
                    {...params}
                    label="Thành viên"
                    helperText="Trực lần lượt theo thứ tự chọn. Muốn đổi thứ tự: bỏ ra rồi chọn lại."
                  />
                )}
              />
              <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
                <TextField
                  fullWidth
                  label="Độ dài ca (ngày)"
                  value={form.shiftDays}
                  onChange={(e) => setForm({ ...form, shiftDays: e.target.value })}
                  error={!inRange(form.shiftDays, 1, 28)}
                  helperText="1 = mỗi ngày, 7 = mỗi tuần. Từ 1 đến 28."
                />
                <TextField
                  fullWidth
                  type="time"
                  label="Giờ bàn giao"
                  value={form.handoffTime}
                  onChange={(e) => setForm({ ...form, handoffTime: e.target.value })}
                  helperText="Giờ Việt Nam."
                  slotProps={{ inputLabel: { shrink: true } }}
                />
                <TextField
                  fullWidth
                  type="date"
                  label="Ngày bắt đầu"
                  value={form.startDate}
                  onChange={(e) => setForm({ ...form, startDate: e.target.value })}
                  helperText="Người thứ 1 trực ca đầu."
                  slotProps={{ inputLabel: { shrink: true } }}
                />
              </Stack>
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

      <Dialog open={!!overrideFor} onClose={() => setOverrideFor(null)} fullWidth maxWidth="xs">
        <DialogTitle>Trực thay · {overrideFor?.name}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            {isAdmin ? (
              <Autocomplete
                options={activeUsers}
                value={overrideUser}
                onChange={(_, value) => setOverrideUser(value)}
                getOptionLabel={(u) => `${u.displayName} (${u.email})`}
                isOptionEqualToValue={(a, b) => a.id === b.id}
                renderInput={(params) => <TextField {...params} label="Người trực thay" />}
              />
            ) : (
              <Typography variant="body2" sx={{ color: 'text.secondary' }}>
                Bạn nhận trực thay trong khoảng thời gian dưới đây. Người khác muốn nhường ca cho bạn thì bạn tạo ca này.
              </Typography>
            )}
            <TextField
              type="datetime-local"
              label="Từ"
              value={overrideStart}
              onChange={(e) => setOverrideStart(e.target.value)}
              slotProps={{ inputLabel: { shrink: true } }}
            />
            <TextField
              type="datetime-local"
              label="Đến"
              value={overrideEnd}
              onChange={(e) => setOverrideEnd(e.target.value)}
              error={!!overrideStart && !!overrideEnd && new Date(overrideEnd) <= new Date(overrideStart)}
              helperText="Tối đa 31 ngày."
              slotProps={{ inputLabel: { shrink: true } }}
            />
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button color="inherit" variant="outlined" onClick={() => setOverrideFor(null)}>
            Huỷ
          </Button>
          <Button variant="contained" loading={saving} disabled={!overrideValid} onClick={saveOverride}>
            Lưu
          </Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        cancelText="Huỷ"
        title={`Xoá lịch trực ${removing?.name}?`}
        content="Xoá luôn các ca thay tạm của lịch. Lịch đang được Route dùng thì không xoá được."
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removing;
              setRemoving(null);
              if (!target) return;
              try {
                await deleteOncallSchedule(target.id);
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

      <ConfirmDialog
        open={!!removingOverride}
        onClose={() => setRemovingOverride(null)}
        cancelText="Huỷ"
        title="Xoá ca thay tạm?"
        content={
          removingOverride &&
          `${removingOverride.userName}, ${fDateTime(removingOverride.startsAt, TIME)} → ${fDateTime(removingOverride.endsAt, TIME)}. Khoảng thời gian này trở về theo vòng xoay.`
        }
        action={
          <Button
            variant="contained"
            color="error"
            onClick={async () => {
              const target = removingOverride;
              setRemovingOverride(null);
              if (!target) return;
              try {
                await deleteOncallOverride(target.id);
                setShiftsVersion((v) => v + 1);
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
    </Container>
  );
}
