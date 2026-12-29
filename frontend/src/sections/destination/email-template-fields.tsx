import { useRef, useState } from 'react';

import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Tooltip from '@mui/material/Tooltip';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';

import { errorMessage, previewEmail } from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';

import type { EmailEvent, EmailPreview, EmailTemplate } from 'src/types/alerting';

import { isEdited, presetOf, PresetKey, EMAIL_PRESETS, insertVariable, EMAIL_VARIABLES } from './email-templates';

// ----------------------------------------------------------------------

/** Khớp giới hạn của backend. */
const MAX_SUBJECT = 200;
const MAX_BODY = 5000;

const EVENTS: Record<EmailEvent, string> = {
  opened: 'Mở',
  severity_raised: 'Tăng mức',
  resolved: 'Đã xử lý',
};

type Props = {
  /** `null` = mẫu mặc định của hệ thống. */
  value: EmailTemplate | null;
  onChange: (value: EmailTemplate | null) => void;
};

/** Mẫu thư riêng của một Destination Email: chọn mẫu, sửa tiêu đề / nội dung, chèn biến, xem trước. */
export function EmailTemplateFields({ value, onChange }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const subjectRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  /** Ô được chọn gần nhất: biến được chèn vào đó. */
  const [target, setTarget] = useState<keyof EmailTemplate>('body');
  const [event, setEvent] = useState<EmailEvent>('opened');
  const [preview, setPreview] = useState<EmailPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [pending, setPending] = useState<PresetKey | 'default' | null>(null);

  const change = (next: EmailTemplate | null) => {
    setPreview(null);
    onChange(next);
  };

  const applyPreset = (key: PresetKey | 'default') => change(key === 'default' ? null : { ...EMAIL_PRESETS[key] });

  const insert = (name: string) => {
    if (!value) return;
    const input = target === 'subject' ? subjectRef.current : bodyRef.current;
    const text = value[target];
    const next = insertVariable(text, name, input?.selectionStart ?? text.length, input?.selectionEnd ?? text.length);
    change({ ...value, [target]: next.text });
    // Đợi React ghi giá trị mới rồi mới đặt lại con trỏ.
    requestAnimationFrame(() => {
      input?.focus();
      input?.setSelectionRange(next.caret, next.caret);
    });
  };

  const showPreview = async () => {
    if (!value) return;
    setLoading(true);
    try {
      setPreview(await previewEmail({ ...value, event }));
    } catch (e) {
      setPreview(null);
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setLoading(false);
    }
  };

  return (
    <>
      <TextField
        select
        label="Mẫu thư"
        value={presetOf(value)}
        onChange={(e) => {
          const key = e.target.value as PresetKey | 'default';
          if (isEdited(value)) setPending(key);
          else applyPreset(key);
        }}
        helperText="Mỗi Destination có mẫu riêng. Muốn OM, AM, Quản lý nhận thư khác nhau thì tạo mỗi bên một Destination."
      >
        <MenuItem value="default">Mặc định</MenuItem>
        <MenuItem value="om">OM (kỹ thuật)</MenuItem>
        <MenuItem value="am">AM</MenuItem>
        <MenuItem value="manager">Quản lý</MenuItem>
        <MenuItem value="custom">Tự soạn</MenuItem>
      </TextField>

      {value && (
        <>
          <TextField
            label="Tiêu đề thư"
            value={value.subject}
            onChange={(e) => change({ ...value, subject: e.target.value })}
            onFocus={() => setTarget('subject')}
            error={!value.subject.trim()}
            inputRef={subjectRef}
            slotProps={{ htmlInput: { maxLength: MAX_SUBJECT } }}
          />
          <TextField
            label="Nội dung thư"
            multiline
            minRows={6}
            maxRows={16}
            value={value.body}
            onChange={(e) => change({ ...value, body: e.target.value })}
            onFocus={() => setTarget('body')}
            error={!value.body.trim()}
            inputRef={bodyRef}
            helperText="Chữ thuần, giữ nguyên xuống dòng; không dùng HTML."
            slotProps={{ htmlInput: { maxLength: MAX_BODY } }}
          />

          <div>
            <Typography variant="caption" component="div" sx={{ color: 'text.secondary', mb: 1 }}>
              Bấm để chèn biến vào {target === 'subject' ? 'tiêu đề' : 'nội dung'}:
            </Typography>
            <Stack direction="row" useFlexGap sx={{ flexWrap: 'wrap', gap: 0.75 }}>
              {EMAIL_VARIABLES.map((v) => (
                <Tooltip key={v.name} title={`{{${v.name}}}`}>
                  <Chip
                    size="small"
                    variant="outlined"
                    label={v.label}
                    onClick={() => insert(v.name)}
                    // Giữ con trỏ và đoạn đang chọn trong ô soạn.
                    onMouseDown={(e) => e.preventDefault()}
                  />
                </Tooltip>
              ))}
            </Stack>
          </div>

          <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
            <TextField
              select
              size="small"
              label="Sự kiện"
              value={event}
              onChange={(e) => {
                setPreview(null);
                setEvent(e.target.value as EmailEvent);
              }}
              sx={{ minWidth: 140 }}
            >
              {(Object.keys(EVENTS) as EmailEvent[]).map((key) => (
                <MenuItem key={key} value={key}>
                  {EVENTS[key]}
                </MenuItem>
              ))}
            </TextField>
            <Button variant="outlined" loading={loading} onClick={showPreview}>
              Xem trước
            </Button>
          </Stack>

          {preview && (
            <Box sx={{ p: 2, borderRadius: 1, bgcolor: 'background.neutral' }}>
              <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                Dữ liệu mẫu, không gửi thư
              </Typography>
              <Typography variant="subtitle2" sx={{ mt: 0.5, mb: 1, overflowWrap: 'anywhere' }}>
                {preview.subject}
              </Typography>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>
                {preview.text}
              </Typography>
            </Box>
          )}
        </>
      )}

      <ConfirmDialog
        open={pending !== null}
        onClose={() => setPending(null)}
        cancelText="Huỷ"
        title="Thay mẫu thư?"
        content="Tiêu đề và nội dung bạn đã sửa sẽ bị thay bằng mẫu mới chọn."
        action={
          <Button
            variant="contained"
            onClick={() => {
              if (pending) applyPreset(pending);
              setPending(null);
            }}
          >
            Thay mẫu
          </Button>
        }
      />
    </>
  );
}
