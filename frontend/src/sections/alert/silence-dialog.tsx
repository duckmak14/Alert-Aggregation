'use client';

import { useState } from 'react';

import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';

import { errorMessage, silenceGroup } from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';

// ----------------------------------------------------------------------

const PRESETS = [
  { value: '60', label: '1 giờ' },
  { value: '240', label: '4 giờ' },
  { value: '1440', label: '24 giờ' },
  { value: 'custom', label: 'Đến thời điểm...' },
];

/** Tối đa 7 ngày, như backend. */
const MAX_MINUTES = 7 * 24 * 60;

type Props = {
  open: boolean;
  groupId: string;
  groupKey: Record<string, string>;
  onClose: () => void;
  onDone: () => void;
};

export function SilenceDialog({ open, groupId, groupKey, onClose, onDone }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const [preset, setPreset] = useState('60');
  const [until, setUntil] = useState('');
  const [comment, setComment] = useState('');
  const [saving, setSaving] = useState(false);

  const untilTime = until ? new Date(until).getTime() : NaN;
  const customInvalid =
    preset === 'custom' &&
    (Number.isNaN(untilTime) || untilTime <= Date.now() || untilTime > Date.now() + MAX_MINUTES * 60_000);

  const submit = async () => {
    setSaving(true);
    try {
      await silenceGroup(groupId, {
        ...(preset === 'custom' ? { until: new Date(until).toISOString() } : { minutes: Number(preset) }),
        comment: comment.trim() || undefined,
      });
      enqueueSnackbar('Đã tạo silence trên Alertmanager.');
      onDone();
      onClose();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog fullWidth maxWidth="sm" open={open} onClose={onClose}>
      <DialogTitle>Silence trên Alertmanager</DialogTitle>
      <DialogContent>
        <Stack spacing={2.5} sx={{ pt: 1 }}>
          <Typography variant="body2" sx={{ color: 'text.secondary' }}>
            Tạo silence trên Alertmanager của từng Integration có alert firing trong nhóm. Matcher lấy theo Group key
            (bỏ label tĩnh của Integration, luôn có <code>alertname</code>). Nhóm chuyển sang Snoozed tới lúc silence
            hết hạn; Escalation và Reminder dừng.
          </Typography>
          <Stack direction="row" spacing={0.5} useFlexGap sx={{ flexWrap: 'wrap' }}>
            {Object.entries(groupKey).map(([k, v]) => (
              <Chip key={k} size="small" variant="outlined" label={`${k}="${v}"`} />
            ))}
          </Stack>
          <TextField select label="Thời hạn" value={preset} onChange={(e) => setPreset(e.target.value)}>
            {PRESETS.map((p) => (
              <MenuItem key={p.value} value={p.value}>
                {p.label}
              </MenuItem>
            ))}
          </TextField>
          {preset === 'custom' && (
            <TextField
              type="datetime-local"
              label="Hết hạn lúc"
              value={until}
              onChange={(e) => setUntil(e.target.value)}
              error={!!until && customInvalid}
              helperText="Tối đa 7 ngày kể từ bây giờ."
              slotProps={{ inputLabel: { shrink: true } }}
            />
          )}
          <TextField
            label="Ghi chú"
            value={comment}
            onChange={(e) => setComment(e.target.value)}
            multiline
            minRows={2}
            slotProps={{ htmlInput: { maxLength: 500 } }}
            helperText="Ghi vào comment của silence, sau “Alert Aggregation #số nhóm”."
          />
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button variant="outlined" color="inherit" onClick={onClose}>
          Huỷ
        </Button>
        <Button variant="contained" loading={saving} disabled={customInvalid} onClick={submit}>
          Tạo silence
        </Button>
      </DialogActions>
    </Dialog>
  );
}
