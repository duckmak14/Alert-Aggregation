'use client';

import { useState } from 'react';

import Tab from '@mui/material/Tab';
import Card from '@mui/material/Card';
import Tabs from '@mui/material/Tabs';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';
import { DataGrid, GridColDef } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';
import { useRouter } from 'src/routes/hooks';
import { RouterLink } from 'src/routes/components';

import { fToNow, fDateTime } from 'src/utils/format-time';

import { useIncidents } from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import EmptyContent from 'src/components/empty-content';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { Incident } from 'src/types/alerting';

import { MyActions } from './my-actions';
import { DeclareIncidentDialog } from '../incident-dialogs';
import {
  missingPostmortem,
  INCIDENT_SEVERITIES,
  IncidentStatusLabel,
  IncidentSeverityLabel,
  PostmortemStatusLabel,
} from '../labels';

// ----------------------------------------------------------------------

const TABS = [
  { value: 'open', label: 'Đang mở' },
  { value: 'resolved', label: 'Đã xử lý' },
  { value: 'all', label: 'Tất cả' },
  { value: 'actions', label: 'Việc của tôi' },
] as const;

type TabValue = (typeof TABS)[number]['value'];

export function IncidentListView() {
  const settings = useSettingsContext();
  const router = useRouter();
  const [tab, setTab] = useState<TabValue>('open');
  const [severity, setSeverity] = useState('');
  const [missing, setMissing] = useState(false);
  const [paginationModel, setPaginationModel] = useState({ page: 0, pageSize: 25 });
  const [declareOpen, setDeclareOpen] = useState(false);
  const { incidents, total, isLoading } = useIncidents({
    status: tab === 'actions' ? 'open' : tab,
    severity: severity || undefined,
    postmortem: missing ? 'missing' : undefined,
    page: paginationModel.page + 1,
    pageSize: paginationModel.pageSize,
  });

  const columns: GridColDef<Incident>[] = [
    {
      field: 'number',
      headerName: 'Incident',
      flex: 1,
      minWidth: 280,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 1, minWidth: 0 }}>
          <Link
            component={RouterLink}
            href={paths.dashboard.incidents.details(row.id)}
            variant="subtitle2"
            noWrap
          >
            INC-{row.number} · {row.title}
          </Link>
          {row.summary && (
            <Typography variant="caption" sx={{ color: 'text.secondary' }} noWrap>
              {row.summary}
            </Typography>
          )}
        </Stack>
      ),
    },
    {
      field: 'severity',
      headerName: 'Mức',
      width: 80,
      renderCell: ({ row }) => <IncidentSeverityLabel severity={row.severity} />,
    },
    {
      field: 'status',
      headerName: 'Trạng thái',
      width: 190,
      renderCell: ({ row }) => <IncidentStatusLabel status={row.status} />,
    },
    { field: 'commanderName', headerName: 'Chỉ huy', width: 150, valueGetter: (v) => v ?? '—' },
    {
      field: 'postmortemStatus',
      headerName: 'Postmortem',
      width: 140,
      renderCell: ({ row }) =>
        missingPostmortem(row) ? (
          <Label color="warning" variant="soft" sx={{ textTransform: 'none' }}>
            Thiếu
          </Label>
        ) : (
          <PostmortemStatusLabel status={row.postmortemStatus} />
        ),
    },
    {
      field: 'groupCount',
      headerName: 'Nhóm',
      width: 120,
      renderCell: ({ row }) => (
        <Typography variant="body2">
          {row.groupCount}
          {row.firingGroupCount > 0 && (
            <Typography component="span" variant="body2" sx={{ color: 'error.main' }}>
              {' '}
              ({row.firingGroupCount} firing)
            </Typography>
          )}
        </Typography>
      ),
    },
    {
      field: 'declaredAt',
      headerName: 'Khai báo',
      width: 150,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 1, lineHeight: 1.4 }}>
          <Typography variant="body2">{fDateTime(row.declaredAt, 'dd/MM HH:mm')}</Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            {row.resolvedAt ? `xử lý ${fToNow(row.resolvedAt)}` : fToNow(row.declaredAt)}
          </Typography>
        </Stack>
      ),
    },
  ];

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Incidents"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Incidents' }]}
        action={
          <Stack direction="row" spacing={1}>
            <Button
              variant="outlined"
              color="inherit"
              component={RouterLink}
              href={paths.dashboard.incidents.stats}
              startIcon={<Iconify icon="solar:chart-square-bold" />}
            >
              Thống kê
            </Button>
            <Button
              variant="contained"
              color="error"
              startIcon={<Iconify icon="solar:danger-triangle-bold" />}
              onClick={() => setDeclareOpen(true)}
            >
              Khai báo Incident
            </Button>
          </Stack>
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card>
        <Tabs
          value={tab}
          onChange={(_, value) => {
            setTab(value);
            setPaginationModel((m) => ({ ...m, page: 0 }));
          }}
          sx={{ px: 2.5 }}
        >
          {TABS.map((t) => (
            <Tab key={t.value} value={t.value} label={t.label} />
          ))}
        </Tabs>
        {tab === 'actions' ? (
          <MyActions />
        ) : (
          <>
            <Stack direction="row" spacing={2} sx={{ p: 2.5 }}>
              <TextField
                select
                size="small"
                label="Mức"
                value={severity}
                onChange={(e) => {
                  setSeverity(e.target.value);
                  setPaginationModel((m) => ({ ...m, page: 0 }));
                }}
                slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
                sx={{ minWidth: 140 }}
              >
                <MenuItem value="">Tất cả</MenuItem>
                {INCIDENT_SEVERITIES.map((s) => (
                  <MenuItem key={s} value={s}>
                    {s.toUpperCase()}
                  </MenuItem>
                ))}
              </TextField>
              <TextField
                select
                size="small"
                label="Postmortem"
                value={missing ? 'missing' : ''}
                onChange={(e) => {
                  setMissing(e.target.value === 'missing');
                  setPaginationModel((m) => ({ ...m, page: 0 }));
                }}
                slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
                sx={{ minWidth: 180 }}
              >
                <MenuItem value="">Tất cả</MenuItem>
                <MenuItem value="missing">Thiếu postmortem</MenuItem>
              </TextField>
            </Stack>
            <DataGrid
              autoHeight
              rows={incidents}
              columns={columns}
              loading={isLoading}
              rowCount={total}
              paginationMode="server"
              paginationModel={paginationModel}
              onPaginationModelChange={setPaginationModel}
              pageSizeOptions={[25, 50, 100]}
              getRowHeight={() => 'auto'}
              disableRowSelectionOnClick
              disableColumnMenu
              sx={{ border: 0 }}
              slots={{
                noRowsOverlay: () => (
                  <EmptyContent
                    title={tab === 'open' ? 'Không có Incident đang mở' : 'Không có Incident'}
                  />
                ),
              }}
            />
          </>
        )}
      </Card>

      <DeclareIncidentDialog
        open={declareOpen}
        onClose={() => setDeclareOpen(false)}
        onDone={(incident) => router.push(paths.dashboard.incidents.details(incident.id))}
      />
    </Container>
  );
}
