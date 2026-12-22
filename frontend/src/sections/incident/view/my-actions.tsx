'use client';

import { useState } from 'react';

import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Divider from '@mui/material/Divider';
import Checkbox from '@mui/material/Checkbox';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';

import { paths } from 'src/routes/paths';
import { RouterLink } from 'src/routes/components';

import { fDate } from 'src/utils/format-time';

import { errorMessage, usePostmortemActions, updatePostmortemAction } from 'src/api/alerting';

import Label from 'src/components/label';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';

// ----------------------------------------------------------------------

const FILTERS = [
  { value: 'open', label: 'Chưa xong' },
  { value: 'overdue', label: 'Quá hạn' },
  { value: 'done', label: 'Đã xong' },
] as const;

type Filter = (typeof FILTERS)[number]['value'];

/** Việc cần làm sau sự cố của người đang đăng nhập. */
export function MyActions() {
  const { enqueueSnackbar } = useSnackbar();
  const [status, setStatus] = useState<Filter>('open');
  const { actions, isLoading, mutate } = usePostmortemActions({ owner: 'me', status });
  const [busy, setBusy] = useState<string | null>(null);

  const toggle = async (id: string, done: boolean) => {
    setBusy(id);
    try {
      await updatePostmortemAction(id, { done });
      await mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <Stack direction="row" sx={{ p: 2.5 }}>
        <TextField
          select
          size="small"
          label="Việc"
          value={status}
          onChange={(e) => setStatus(e.target.value as Filter)}
          sx={{ minWidth: 160 }}
        >
          {FILTERS.map((f) => (
            <MenuItem key={f.value} value={f.value}>
              {f.label}
            </MenuItem>
          ))}
        </TextField>
      </Stack>
      <Divider />
      {!actions.length && (
        <EmptyContent
          title={isLoading ? 'Đang tải...' : 'Không có việc nào'}
          description={
            isLoading ? undefined : 'Việc cần làm trong postmortem giao cho bạn hiện ở đây.'
          }
          sx={{ py: 8 }}
        />
      )}
      <Stack divider={<Divider />}>
        {actions.map((a) => (
          <Stack
            key={a.id}
            direction="row"
            spacing={1.5}
            sx={{ px: 2.5, py: 1.5, alignItems: 'flex-start' }}
          >
            <Checkbox
              size="small"
              checked={!!a.doneAt}
              disabled={!!busy}
              onChange={(e) => toggle(a.id, e.target.checked)}
              sx={{ p: 0.5 }}
              slotProps={{ input: { 'aria-label': `Xong: ${a.title}` } }}
            />
            <Stack sx={{ minWidth: 0, flexGrow: 1 }}>
              <Typography
                variant="body2"
                sx={{
                  wordBreak: 'break-word',
                  ...(a.doneAt && { textDecoration: 'line-through', color: 'text.disabled' }),
                }}
              >
                {a.title}
              </Typography>
              <Link
                component={RouterLink}
                href={paths.dashboard.incidents.postmortem(a.incidentId)}
                variant="caption"
                noWrap
              >
                INC-{a.incidentNumber} · {a.incidentTitle}
              </Link>
            </Stack>
            <Stack spacing={0.5} sx={{ alignItems: 'flex-end', flexShrink: 0 }}>
              <Typography variant="caption" sx={{ color: 'text.secondary' }}>
                {a.dueDate ? `hạn ${fDate(a.dueDate, 'dd/MM/yyyy')}` : 'không hạn'}
              </Typography>
              {a.overdue && (
                <Label color="error" variant="soft" sx={{ textTransform: 'none' }}>
                  Quá hạn
                </Label>
              )}
            </Stack>
          </Stack>
        ))}
      </Stack>
    </>
  );
}
