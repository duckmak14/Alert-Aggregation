import { useRef, useState } from 'react';

import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';

import { errorMessage, previewWebhook } from 'src/api/alerting';

import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';

import type { PreviewEvent } from 'src/types/alerting';

import { VariableChips } from './variable-chips';
import { insertVariable, PREVIEW_EVENTS } from './email-templates';
import { WEBHOOK_STARTER, webhookBodyError } from './webhook-template';

/** Khớp giới hạn của backend. */
const MAX_BODY = 10000;

type Props = {
  /** `null` = body mặc định của hệ thống. */
  value: string | null;
  onChange: (value: string | null) => void;
};

/** Body JSON của một Destination Webhook: mặc định hoặc tự soạn, chèn biến, xem trước JSON sẽ gửi. */
export function WebhookTemplateFields({ value, onChange }: Props) {
  const { enqueueSnackbar } = useSnackbar();
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const [event, setEvent] = useState<PreviewEvent>('opened');
  const [preview, setPreview] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [confirming, setConfirming] = useState(false);

  const error = webhookBodyError(value);

  const change = (next: string | null) => {
    setPreview(null);
    onChange(next);
  };

  const insert = (name: string) => {
    if (value === null) return;
    const input = bodyRef.current;
    const next = insertVariable(
      value,
      name,
      input?.selectionStart ?? value.length,
      input?.selectionEnd ?? value.length
    );
    change(next.text);
    // Đợi React ghi giá trị mới rồi mới đặt lại con trỏ.
    requestAnimationFrame(() => {
      input?.focus();
      input?.setSelectionRange(next.caret, next.caret);
    });
  };

  const showPreview = async () => {
    setLoading(true);
    try {
      const { body } = await previewWebhook({ body: value, event });
      setPreview(JSON.stringify(body, null, 2));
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
        label="Mẫu body"
        value={value === null ? 'default' : 'custom'}
        onChange={(e) => {
          if (e.target.value === 'custom') change(WEBHOOK_STARTER);
          else if (value !== WEBHOOK_STARTER) setConfirming(true);
          else change(null);
        }}
        helperText="Bấm Xem trước để thấy JSON sẽ gửi."
      >
        <MenuItem value="default">Mặc định</MenuItem>
        <MenuItem value="custom">Tự soạn</MenuItem>
      </TextField>

      {value !== null && (
        <>
          <TextField
            label="Body JSON"
            multiline
            minRows={8}
            maxRows={18}
            value={value}
            onChange={(e) => change(e.target.value)}
            error={!!error}
            inputRef={bodyRef}
            helperText={error ?? 'Đặt biến trong dấu nháy kép, vd. "title": "{{title}}".'}
            slotProps={{
              input: { sx: { '& textarea': { fontFamily: 'monospace', fontSize: 13 } } },
              htmlInput: { maxLength: MAX_BODY, spellCheck: false },
            }}
          />
          <VariableChips target="body" onInsert={insert} />
        </>
      )}

      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        <TextField
          select
          size="small"
          label="Sự kiện"
          value={event}
          onChange={(e) => {
            setPreview(null);
            setEvent(e.target.value as PreviewEvent);
          }}
          sx={{ minWidth: 140 }}
        >
          {(Object.keys(PREVIEW_EVENTS) as PreviewEvent[]).map((key) => (
            <MenuItem key={key} value={key}>
              {PREVIEW_EVENTS[key]}
            </MenuItem>
          ))}
        </TextField>
        <Button variant="outlined" loading={loading} disabled={!!error} onClick={showPreview}>
          Xem trước
        </Button>
      </Stack>

      {preview && (
        <Box sx={{ p: 2, borderRadius: 1, bgcolor: 'background.neutral' }}>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            Dữ liệu mẫu, không gửi đi
          </Typography>
          <Box
            component="pre"
            sx={{ m: 0, mt: 1, fontSize: 13, fontFamily: 'monospace', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}
          >
            {preview}
          </Box>
        </Box>
      )}

      <ConfirmDialog
        open={confirming}
        onClose={() => setConfirming(false)}
        cancelText="Huỷ"
        title="Về body mặc định?"
        content="Body JSON bạn đã soạn sẽ bị xoá."
        action={
          <Button
            variant="contained"
            onClick={() => {
              change(null);
              setConfirming(false);
            }}
          >
            Về mặc định
          </Button>
        }
      />
    </>
  );
}
