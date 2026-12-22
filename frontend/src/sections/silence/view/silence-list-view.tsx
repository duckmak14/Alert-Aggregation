'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';
import { DataGrid, GridColDef } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';
import { RouterLink } from 'src/routes/components';

import { fToNow, fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import { useSilences, errorMessage, expireSilence, useIntegrations } from 'src/api/alerting';

import Label from 'src/components/label';
import { useSnackbar } from 'src/components/snackbar';
import EmptyContent from 'src/components/empty-content';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import { formatMatcher } from 'src/sections/alert/labels';

import type { Silence } from 'src/types/alerting';

// ----------------------------------------------------------------------

const STATES = [
  { value: 'active', label: 'Đang hiệu lực' },
  { value: 'expired', label: 'Đã hết hạn' },
  { value: 'all', label: 'Tất cả' },
] as const;

type StateFilter = (typeof STATES)[number]['value'];

export function SilenceListView() {
  const settings = useSettingsContext();
  const { user } = useAuthContext();
  const isAdmin = !!user?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { integrations } = useIntegrations();

  const [state, setState] = useState<StateFilter>('active');
  const [integrationId, setIntegrationId] = useState('');
  const { silences, isLoading, mutate } = useSilences({ state, integrationId: integrationId || undefined });
  const [expiring, setExpiring] = useState<Silence | null>(null);

  const configured = integrations.filter((i) => i.alertmanagerUrl);

  const expire = async () => {
    if (!expiring) return;
    try {
      await expireSilence(expiring.integrationId, expiring.silenceId);
      enqueueSnackbar('Đã gỡ silence.');
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setExpiring(null);
    }
  };

  const columns: GridColDef<Silence>[] = [
    { field: 'integrationName', headerName: 'Integration', width: 150 },
    {
      field: 'matchers',
      headerName: 'Matcher',
      flex: 1,
      minWidth: 260,
      sortable: false,
      renderCell: ({ row }) => (
        <Stack spacing={0.5} sx={{ py: 1 }}>
          <Stack direction="row" spacing={0.5} useFlexGap sx={{ flexWrap: 'wrap' }}>
            {row.matchers.map((m) => (
              <Chip key={`${m.name}-${m.value}`} size="small" variant="outlined" label={formatMatcher(m)} />
            ))}
          </Stack>
          {row.comment && (
            <Typography variant="caption" sx={{ color: 'text.secondary', wordBreak: 'break-word' }}>
              {row.comment}
            </Typography>
          )}
        </Stack>
      ),
    },
    {
      field: 'alertGroupNumber',
      headerName: 'Nguồn',
      width: 130,
      renderCell: ({ row }) =>
        row.alertGroupId ? (
          <Link component={RouterLink} href={paths.dashboard.alerts.details(row.alertGroupId)}>
            Nhóm #{row.alertGroupNumber}
          </Link>
        ) : (
          <Label color="default">Tạo ngoài app</Label>
        ),
    },
    { field: 'createdBy', headerName: 'Người tạo', width: 140 },
    {
      field: 'endsAt',
      headerName: 'Hết hạn',
      width: 150,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 1, lineHeight: 1.4 }}>
          <Typography variant="body2">{fDateTime(row.endsAt, 'dd/MM HH:mm')}</Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            {fToNow(row.endsAt)}
          </Typography>
        </Stack>
      ),
    },
    {
      field: 'state',
      headerName: 'Trạng thái',
      width: 110,
      renderCell: ({ row }) => {
        const expired = row.state === 'expired' || new Date(row.endsAt).getTime() <= Date.now();
        if (expired) return <Label color="default">hết hạn</Label>;
        return <Label color={row.state === 'active' ? 'success' : 'info'}>{row.state}</Label>;
      },
    },
    {
      field: 'actions',
      headerName: '',
      width: 100,
      sortable: false,
      renderCell: ({ row }) =>
        isAdmin &&
        row.state !== 'expired' &&
        new Date(row.endsAt).getTime() > Date.now() && (
          <Button size="small" color="error" onClick={() => setExpiring(row)}>
            Gỡ
          </Button>
        ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Silences"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Silences' }]}
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Typography variant="body2" sx={{ color: 'text.secondary', mb: 3 }}>
        Silence trên Alertmanager của các Integration đã cấu hình Alertmanager URL, đồng bộ mỗi phút (gồm cả silence tạo
        ngoài app). Tạo silence cho một nhóm ở trang chi tiết Alert Group.
      </Typography>

      <Card>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2} sx={{ p: 2.5 }}>
          <TextField
            select
            size="small"
            label="Trạng thái"
            value={state}
            onChange={(e) => setState(e.target.value as StateFilter)}
            sx={{ minWidth: 180 }}
          >
            {STATES.map((s) => (
              <MenuItem key={s.value} value={s.value}>
                {s.label}
              </MenuItem>
            ))}
          </TextField>
          <TextField
            select
            size="small"
            label="Integration"
            value={integrationId}
            onChange={(e) => setIntegrationId(e.target.value)}
            slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
            sx={{ minWidth: 200 }}
          >
            <MenuItem value="">Tất cả</MenuItem>
            {configured.map((i) => (
              <MenuItem key={i.id} value={i.id}>
                {i.name}
              </MenuItem>
            ))}
          </TextField>
        </Stack>
        <DataGrid
          autoHeight
          rows={silences}
          columns={columns}
          loading={isLoading}
          getRowId={(row) => `${row.integrationId}/${row.silenceId}`}
          getRowHeight={() => 'auto'}
          disableRowSelectionOnClick
          disableColumnMenu
          hideFooter={silences.length <= 100}
          sx={{ border: 0 }}
          slots={{
            noRowsOverlay: () => (
              <EmptyContent
                title="Không có silence"
                description={
                  configured.length === 0
                    ? 'Chưa Integration nào cấu hình Alertmanager URL (sửa ở màn Integrations).'
                    : undefined
                }
              />
            ),
          }}
        />
      </Card>

      <ConfirmDialog
        open={!!expiring}
        onClose={() => setExpiring(null)}
        cancelText="Huỷ"
        title="Gỡ silence"
        content={
          expiring &&
          `Gỡ silence ${expiring.matchers.map(formatMatcher).join(', ')} trên ${expiring.integrationName}? Alertmanager sẽ gửi lại các alert khớp.`
        }
        action={
          <Button variant="contained" color="error" onClick={expire}>
            Gỡ
          </Button>
        }
      />
    </Container>
  );
}
