'use client';

import { useState } from 'react';

import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import MenuItem from '@mui/material/MenuItem';
import Checkbox from '@mui/material/Checkbox';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import ListItemButton from '@mui/material/ListItemButton';

import { useDebounce } from 'src/hooks/use-debounce';

import {
  errorMessage,
  useIncidents,
  createIncident,
  useAlertGroups,
  useUserOptions,
  useDestinations,
  useOncallSchedules,
  attachIncidentGroups,
  addIncidentResponder,
} from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';

import { StatusLabel } from 'src/sections/alert/labels';

import type { AlertGroup, IncidentDetails, IncidentSeverity } from 'src/types/alerting';

import { INCIDENT_SEVERITIES, IncidentStatusLabel, IncidentSeverityLabel } from './labels';

// ----------------------------------------------------------------------

/** Giá trị ô Destination: id, `none` = không gửi, `route` = theo Route của nhóm (chỉ khi khai báo từ nhóm). */
type DestinationChoice = string;

type DeclareProps = {
  open: boolean;
  onClose: () => void;
  onDone: (incident: IncidentDetails) => void;
  /** Khai báo từ một nhóm: điền sẵn tiêu đề, SEV, Destination theo Route. */
  group?: Pick<AlertGroup, 'id' | 'number' | 'title'> & { suggested: IncidentSeverity };
};

export function DeclareIncidentDialog(props: DeclareProps) {
  return (
    <Dialog fullWidth maxWidth="sm" open={props.open} onClose={props.onClose}>
      <DeclareForm {...props} />
    </Dialog>
  );
}

/** Nội dung dialog: Dialog gỡ nội dung khi đóng, nên mỗi lần mở trạng thái được khởi tạo lại từ props. */
function DeclareForm({ onClose, onDone, group }: DeclareProps) {
  const { enqueueSnackbar } = useSnackbar();
  const { destinations } = useDestinations();
  const [title, setTitle] = useState(group?.title ?? '');
  const [severity, setSeverity] = useState<IncidentSeverity>(group?.suggested ?? 'sev3');
  const [summary, setSummary] = useState('');
  const [destination, setDestination] = useState<DestinationChoice>(group ? 'route' : 'none');
  const [saving, setSaving] = useState(false);

  const titleInvalid = !title.trim() || title.trim().length > 200;

  const submit = async () => {
    setSaving(true);
    try {
      const incident = await createIncident({
        title: title.trim(),
        severity,
        summary: summary.trim(),
        ...(destination === 'route'
          ? {}
          : { destinationId: destination === 'none' ? null : destination }),
        alertGroupIds: group ? [group.id] : [],
      });
      enqueueSnackbar(`Đã khai báo INC-${incident.number}.`);
      onDone(incident);
      onClose();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <DialogTitle>Khai báo Incident{group ? ` từ nhóm #${group.number}` : ''}</DialogTitle>
      <DialogContent>
        <Stack spacing={2.5} sx={{ pt: 1 }}>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>
            Bạn là người chỉ huy (đổi được sau). Nhóm gắn vào Incident chưa xử lý sẽ dừng Escalation
            và Reminder.
          </Typography>
          <TextField
            label="Tiêu đề"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            error={!!title && titleInvalid}
            helperText={`${title.trim().length}/200`}
            autoFocus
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
            placeholder="Người dùng / dịch vụ nào bị ảnh hưởng, mức nào"
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
            multiline
            minRows={2}
            helperText={`${summary.trim().length}/2000`}
            error={summary.trim().length > 2000}
          />
          <TextField
            select
            label="Gửi Telegram tới"
            value={destination}
            onChange={(e) => setDestination(e.target.value)}
          >
            {group && (
              <MenuItem value="route">Destination Telegram đầu tiên của Route nhóm #{group.number}</MenuItem>
            )}
            <MenuItem value="none">Không gửi</MenuItem>
            {destinations
              .filter((d) => d.enabled && d.kind === 'telegram')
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
        <Button
          variant="contained"
          color="error"
          loading={saving}
          disabled={titleInvalid || summary.trim().length > 2000}
          onClick={submit}
        >
          Khai báo
        </Button>
      </DialogActions>
    </>
  );
}

// ----------------------------------------------------------------------

type AttachToIncidentProps = {
  open: boolean;
  groupId: string;
  groupNumber: number;
  /** Incident nhóm đang thuộc (nếu có): không liệt kê lại. */
  currentIncidentId: string | null;
  onClose: () => void;
  onDone: () => void;
};

/** Từ trang nhóm: chọn một Incident đang mở để gắn nhóm vào. */
export function AttachToIncidentDialog(props: AttachToIncidentProps) {
  return (
    <Dialog fullWidth maxWidth="sm" open={props.open} onClose={props.onClose}>
      <AttachToIncidentForm {...props} />
    </Dialog>
  );
}

/** Chỉ tải danh sách Incident khi dialog mở. */
function AttachToIncidentForm({
  groupId,
  groupNumber,
  currentIncidentId,
  onClose,
  onDone,
}: AttachToIncidentProps) {
  const { enqueueSnackbar } = useSnackbar();
  const { incidents, isLoading } = useIncidents({ status: 'open', pageSize: 100 });
  const [saving, setSaving] = useState<string | null>(null);
  const choices = incidents.filter((i) => i.id !== currentIncidentId);

  const attach = async (incidentId: string, number: number) => {
    setSaving(incidentId);
    try {
      await attachIncidentGroups(incidentId, [groupId]);
      enqueueSnackbar(`Đã gắn nhóm #${groupNumber} vào INC-${number}.`);
      onDone();
      onClose();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(null);
    }
  };

  return (
    <>
      <DialogTitle>Gắn nhóm #{groupNumber} vào Incident</DialogTitle>
      <DialogContent>
        {currentIncidentId && (
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 1 }}>
            Nhóm sẽ được chuyển khỏi Incident hiện tại.
          </Typography>
        )}
        {!isLoading && choices.length === 0 && (
          <Typography variant="body2" sx={{ color: 'text.secondary', py: 2 }}>
            Không có Incident nào đang mở khác.
          </Typography>
        )}
        <Stack>
          {choices.map((i) => (
            <ListItemButton
              key={i.id}
              disabled={!!saving}
              onClick={() => attach(i.id, i.number)}
              sx={{ borderRadius: 1, gap: 1 }}
            >
              <IncidentSeverityLabel severity={i.severity} />
              <Typography variant="subtitle2" sx={{ flexShrink: 0 }}>
                INC-{i.number}
              </Typography>
              <Typography variant="body2" noWrap sx={{ flexGrow: 1 }}>
                {i.title}
              </Typography>
              <IncidentStatusLabel status={i.status} />
            </ListItemButton>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" variant="outlined" onClick={onClose}>
          Đóng
        </Button>
      </DialogActions>
    </>
  );
}

// ----------------------------------------------------------------------

type AttachGroupsProps = {
  open: boolean;
  incidentId: string;
  incidentNumber: number;
  /** Nhóm đã gắn: ẩn khỏi danh sách chọn. */
  attachedIds: string[];
  onClose: () => void;
  onDone: (incident: IncidentDetails) => void;
};

/** Từ trang Incident: tìm nhóm theo #số / tiêu đề / alertname để gắn. */
export function AttachGroupsDialog(props: AttachGroupsProps) {
  return (
    <Dialog fullWidth maxWidth="sm" open={props.open} onClose={props.onClose}>
      <AttachGroupsForm {...props} />
    </Dialog>
  );
}

function AttachGroupsForm({
  incidentId,
  incidentNumber,
  attachedIds,
  onClose,
  onDone,
}: AttachGroupsProps) {
  const { enqueueSnackbar } = useSnackbar();
  const [q, setQ] = useState('');
  const [selected, setSelected] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const search = useDebounce(q.trim(), 400);
  const { groups, isLoading } = useAlertGroups({
    status: search ? 'all' : 'open',
    q: search || undefined,
    pageSize: 50,
  });
  const choices = groups.filter((g) => !attachedIds.includes(g.id));

  const toggle = (id: string) =>
    setSelected((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));

  const submit = async () => {
    setSaving(true);
    try {
      const incident = await attachIncidentGroups(incidentId, selected);
      enqueueSnackbar(`Đã gắn ${selected.length} nhóm vào INC-${incidentNumber}.`);
      onDone(incident);
      onClose();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <DialogTitle>Gắn Alert Group vào INC-{incidentNumber}</DialogTitle>
      <DialogContent>
        <TextField
          fullWidth
          size="small"
          placeholder="Tìm #số, tiêu đề, alertname... (để trống: nhóm đang mở)"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          sx={{ mt: 1, mb: 1.5 }}
          autoFocus
        />
        {!isLoading && choices.length === 0 && (
          <Typography variant="body2" sx={{ color: 'text.secondary', py: 2 }}>
            Không có nhóm phù hợp.
          </Typography>
        )}
        <Stack sx={{ maxHeight: 360, overflowY: 'auto' }}>
          {choices.map((g) => (
            <ListItemButton
              key={g.id}
              onClick={() => toggle(g.id)}
              sx={{ borderRadius: 1, gap: 1, py: 0.5 }}
            >
              <Checkbox
                size="small"
                checked={selected.includes(g.id)}
                tabIndex={-1}
                disableRipple
              />
              <Typography variant="subtitle2" sx={{ flexShrink: 0 }}>
                #{g.number}
              </Typography>
              <Typography variant="body2" noWrap sx={{ flexGrow: 1 }}>
                {g.title}
                {g.incident && (
                  <Typography component="span" variant="caption" sx={{ color: 'warning.main' }}>
                    {' '}
                    · đang thuộc INC-{g.incident.number}
                  </Typography>
                )}
              </Typography>
              <StatusLabel status={g.status} />
            </ListItemButton>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" variant="outlined" onClick={onClose}>
          Huỷ
        </Button>
        <Button
          variant="contained"
          loading={saving}
          disabled={selected.length === 0}
          onClick={submit}
        >
          Gắn {selected.length || ''} nhóm
        </Button>
      </DialogActions>
    </>
  );
}

// ----------------------------------------------------------------------

type AddResponderProps = {
  open: boolean;
  incidentId: string;
  incidentNumber: number;
  /** Người đã là người hỗ trợ: không chọn lại. */
  responderIds: string[];
  onClose: () => void;
  onDone: (updated: IncidentDetails) => void;
};

export function AddResponderDialog(props: AddResponderProps) {
  return (
    <Dialog fullWidth maxWidth="xs" open={props.open} onClose={props.onClose}>
      <AddResponderForm {...props} />
    </Dialog>
  );
}

function AddResponderForm({
  incidentId,
  incidentNumber,
  responderIds,
  onClose,
  onDone,
}: AddResponderProps) {
  const { enqueueSnackbar } = useSnackbar();
  const { users } = useUserOptions();
  const { schedules } = useOncallSchedules();
  const [mode, setMode] = useState<'user' | 'schedule'>('user');
  const [userId, setUserId] = useState('');
  const [scheduleId, setScheduleId] = useState('');
  const [saving, setSaving] = useState(false);
  const chosen = mode === 'user' ? userId : scheduleId;

  const submit = async () => {
    setSaving(true);
    try {
      const updated = await addIncidentResponder(
        incidentId,
        mode === 'user' ? { userId } : { scheduleId }
      );
      onDone(updated);
      onClose();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <DialogTitle>Thêm người hỗ trợ INC-{incidentNumber}</DialogTitle>
      <DialogContent>
        <Stack spacing={2.5} sx={{ pt: 1 }}>
          <TextField
            select
            label="Thêm theo"
            value={mode}
            onChange={(e) => setMode(e.target.value as 'user' | 'schedule')}
          >
            <MenuItem value="user">Người</MenuItem>
            <MenuItem value="schedule">Người đang trực của lịch</MenuItem>
          </TextField>
          {mode === 'user' ? (
            <TextField
              select
              label="Người"
              value={userId}
              onChange={(e) => setUserId(e.target.value)}
            >
              {users
                .filter((u) => !responderIds.includes(u.id))
                .map((u) => (
                  <MenuItem key={u.id} value={u.id}>
                    {u.name}
                  </MenuItem>
                ))}
            </TextField>
          ) : (
            <TextField
              select
              label="Lịch trực"
              value={scheduleId}
              onChange={(e) => setScheduleId(e.target.value)}
              helperText="Thêm người đang trực lúc này; đổi ca sau đó không đổi người hỗ trợ."
            >
              {schedules.map((sc) => (
                <MenuItem key={sc.id} value={sc.id} disabled={!sc.current}>
                  {sc.name} — {sc.current ? sc.current.name : 'không có ai trực'}
                </MenuItem>
              ))}
            </TextField>
          )}
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            Người được thêm nhận tin riêng từ bot (nếu đã liên kết Telegram) và được nhắc tên trong
            group của Incident.
          </Typography>
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" variant="outlined" onClick={onClose}>
          Huỷ
        </Button>
        <Button variant="contained" loading={saving} disabled={!chosen} onClick={submit}>
          Thêm
        </Button>
      </DialogActions>
    </>
  );
}
