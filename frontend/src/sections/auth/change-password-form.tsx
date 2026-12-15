'use client';

import { useState } from 'react';

import Stack from '@mui/material/Stack';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import TextField from '@mui/material/TextField';

import { errorMessage } from 'src/api/alerting';
import { useAuthContext } from 'src/auth/hooks';

// ----------------------------------------------------------------------

/** Khớp backend `MIN_PASSWORD_LEN`. */
export const MIN_PASSWORD_LEN = 10;

type Props = {
  onDone: () => void;
  onCancel?: () => void;
  submitText?: string;
};

/** Đổi mật khẩu của chính mình: dùng trong dialog (menu tài khoản) và màn bắt đổi mật khẩu tạm. */
export function ChangePasswordForm({ onDone, onCancel, submitText = 'Đổi mật khẩu' }: Props) {
  const { changePassword } = useAuthContext();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);

  // Đếm theo ký tự như backend (chuỗi có dấu tiếng Việt).
  const tooShort = !!next && [...next].length < MIN_PASSWORD_LEN;
  const mismatch = !!confirm && confirm !== next;
  const sameAsCurrent = !!next && next === current;
  const valid = !!current && [...next].length >= MIN_PASSWORD_LEN && next === confirm && !sameAsCurrent;

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!valid) return;
    setSaving(true);
    setError('');
    try {
      await changePassword(current, next);
      onDone();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <form onSubmit={submit}>
      <Stack spacing={2.5}>
        {error && <Alert severity="error">{error}</Alert>}
        <TextField
          type="password"
          label="Mật khẩu hiện tại"
          autoComplete="current-password"
          value={current}
          onChange={(e) => setCurrent(e.target.value)}
        />
        <TextField
          type="password"
          label="Mật khẩu mới"
          autoComplete="new-password"
          value={next}
          onChange={(e) => setNext(e.target.value)}
          error={tooShort || sameAsCurrent}
          helperText={
            sameAsCurrent ? 'Mật khẩu mới phải khác mật khẩu hiện tại.' : `Tối thiểu ${MIN_PASSWORD_LEN} ký tự.`
          }
        />
        <TextField
          type="password"
          label="Nhập lại mật khẩu mới"
          autoComplete="new-password"
          value={confirm}
          onChange={(e) => setConfirm(e.target.value)}
          error={mismatch}
          helperText={mismatch ? 'Không khớp với mật khẩu mới.' : ' '}
        />
        <Stack direction="row" spacing={1.5} sx={{ justifyContent: 'flex-end' }}>
          {onCancel && (
            <Button color="inherit" variant="outlined" onClick={onCancel}>
              Huỷ
            </Button>
          )}
          <Button type="submit" variant="contained" loading={saving} disabled={!valid}>
            {submitText}
          </Button>
        </Stack>
      </Stack>
    </form>
  );
}
