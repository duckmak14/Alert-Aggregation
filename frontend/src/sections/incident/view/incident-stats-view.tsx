'use client';

import { useState } from 'react';

import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import Table from '@mui/material/Table';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import TableRow from '@mui/material/TableRow';
import MenuItem from '@mui/material/MenuItem';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import Typography from '@mui/material/Typography';
import TableContainer from '@mui/material/TableContainer';

import { paths } from 'src/routes/paths';

import { useIncidentStats } from 'src/api/alerting';

import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { DurationStats, IncidentMonthStats } from 'src/types/alerting';

import { durationText } from '../labels';

// ----------------------------------------------------------------------

const SEVS = ['sev1', 'sev2', 'sev3', 'sev4'] as const;
const SEV_COLOR = {
  sev1: 'error.main',
  sev2: 'warning.main',
  sev3: 'info.main',
  sev4: 'grey.500',
} as const;

/** `2026-12` → `12/2026`. */
const monthText = (m: string) => `${m.slice(5)}/${m.slice(0, 4)}`;

function Duration({ value }: { value: DurationStats }) {
  if (value.avg === null) return <>—</>;
  return (
    <Stack sx={{ lineHeight: 1.4 }}>
      <Typography variant="body2">{durationText(value.avg)}</Typography>
      <Typography variant="caption" sx={{ color: 'text.secondary' }}>
        trung vị {durationText(value.p50)}
      </Typography>
    </Stack>
  );
}

/** Thanh ngang tô theo SEV, dài theo số Incident so với tháng nhiều nhất. */
function SevBar({ row, max }: { row: IncidentMonthStats; max: number }) {
  if (!row.total) return null;
  return (
    <Tooltip title={SEVS.map((s) => `${s.toUpperCase()}: ${row[s]}`).join(' · ')}>
      <Box
        sx={{
          display: 'flex',
          height: 8,
          borderRadius: 1,
          overflow: 'hidden',
          width: `${Math.max(8, (row.total / max) * 100)}%`,
          mt: 0.5,
        }}
      >
        {SEVS.filter((s) => row[s] > 0).map((s) => (
          <Box key={s} sx={{ flexGrow: row[s], bgcolor: SEV_COLOR[s] }} />
        ))}
      </Box>
    </Tooltip>
  );
}

export function IncidentStatsView() {
  const settings = useSettingsContext();
  const [months, setMonths] = useState(6);
  const { stats, isLoading } = useIncidentStats(months);
  const max = Math.max(1, ...stats.map((m) => m.total));

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Thống kê Incident"
        links={[
          { name: 'Tổng quan', href: paths.dashboard.root },
          { name: 'Incidents', href: paths.dashboard.incidents.root },
          { name: 'Thống kê' },
        ]}
        action={
          <TextField
            select
            size="small"
            label="Khoảng"
            value={months}
            onChange={(e) => setMonths(Number(e.target.value))}
            sx={{ minWidth: 140 }}
          >
            {[3, 6, 12].map((m) => (
              <MenuItem key={m} value={m}>
                {m} tháng
              </MenuItem>
            ))}
          </TextField>
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      <Card>
        <Typography variant="body2" sx={{ color: 'text.secondary', p: 2.5, pb: 0 }}>
          Theo ngày khai báo, giờ Việt Nam. MTTA = bắt đầu sự cố → khai báo; MTTR = bắt đầu sự cố →
          xử lý xong (chỉ Incident đã xử lý). Thiếu postmortem: SEV1 / SEV2 đã xử lý chưa công bố
          postmortem.
        </Typography>
        <TableContainer sx={{ mt: 2 }}>
          <Table size="small" sx={{ minWidth: 820 }}>
            <TableHead>
              <TableRow>
                <TableCell>Tháng</TableCell>
                <TableCell sx={{ width: 220 }}>Incident</TableCell>
                {SEVS.map((s) => (
                  <TableCell key={s} align="right">
                    {s.toUpperCase()}
                  </TableCell>
                ))}
                <TableCell>MTTA</TableCell>
                <TableCell>MTTR</TableCell>
                <TableCell align="right">Thiếu postmortem</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {stats.map((row) => (
                <TableRow key={row.month} hover>
                  <TableCell>
                    <Typography variant="subtitle2">{monthText(row.month)}</Typography>
                  </TableCell>
                  <TableCell>
                    <Typography variant="body2">
                      {row.total}
                      {row.total > 0 && (
                        <Typography
                          component="span"
                          variant="caption"
                          sx={{ color: 'text.secondary' }}
                        >
                          {' '}
                          ({row.resolved} đã xử lý)
                        </Typography>
                      )}
                    </Typography>
                    <SevBar row={row} max={max} />
                  </TableCell>
                  {SEVS.map((s) => (
                    <TableCell key={s} align="right">
                      {row[s] || '—'}
                    </TableCell>
                  ))}
                  <TableCell>
                    <Duration value={row.mttaSeconds} />
                  </TableCell>
                  <TableCell>
                    <Duration value={row.mttrSeconds} />
                  </TableCell>
                  <TableCell
                    align="right"
                    sx={{ color: row.missingPostmortems ? 'warning.main' : undefined }}
                  >
                    {row.missingPostmortems || '—'}
                  </TableCell>
                </TableRow>
              ))}
              {!stats.length && (
                <TableRow>
                  <TableCell colSpan={9} align="center" sx={{ py: 5, color: 'text.secondary' }}>
                    {isLoading ? 'Đang tải...' : 'Không có dữ liệu'}
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </TableContainer>
      </Card>
    </Container>
  );
}
