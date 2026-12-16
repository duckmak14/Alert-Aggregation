'use client';

import { useState } from 'react';

import Card from '@mui/material/Card';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import Tooltip from '@mui/material/Tooltip';
import MenuItem from '@mui/material/MenuItem';
import TextField from '@mui/material/TextField';
import Container from '@mui/material/Container';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import { DataGrid, GridColDef } from '@mui/x-data-grid';

import { paths } from 'src/routes/paths';

import { useCopyToClipboard } from 'src/hooks/use-copy-to-clipboard';

import { fDateTime } from 'src/utils/format-time';

import { useAuthContext } from 'src/auth/hooks';
import {
  useUsers,
  createUser,
  updateUser,
  errorMessage,
  resetUserTotp,
  resetUserPassword,
} from 'src/api/alerting';

import Label from 'src/components/label';
import Iconify from 'src/components/iconify';
import { useSnackbar } from 'src/components/snackbar';
import { ConfirmDialog } from 'src/components/custom-dialog';
import { useSettingsContext } from 'src/components/settings';
import CustomBreadcrumbs from 'src/components/custom-breadcrumbs';

import type { UserRole, UserAdmin, WithTemporaryPassword } from 'src/types/alerting';

// ----------------------------------------------------------------------

type FormState = {
  email: string;
  displayName: string;
  role: UserRole;
};

const EMPTY: FormState = { email: '', displayName: '', role: 'User' };

const isAdminRow = (u: UserAdmin) => u.roles.includes('Admin');
const looksLikeEmail = (value: string) => /^[^\s@]+@[^\s@]+$/.test(value.trim());

type Pending = { kind: 'lock' | 'unlock' | 'reset' | 'totp'; user: UserAdmin };

export function UserListView() {
  const settings = useSettingsContext();
  const { user: me } = useAuthContext();
  const isAdmin = !!me?.roles?.includes('Admin');
  const { enqueueSnackbar } = useSnackbar();
  const { users, isLoading, mutate } = useUsers(isAdmin);

  const [editing, setEditing] = useState<UserAdmin | 'new' | null>(null);
  const [form, setForm] = useState<FormState>(EMPTY);
  const [saving, setSaving] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);
  const [issued, setIssued] = useState<WithTemporaryPassword | null>(null);

  const openForm = (row: UserAdmin | 'new') => {
    setEditing(row);
    setForm(
      row === 'new'
        ? EMPTY
        : { email: row.email, displayName: row.displayName, role: isAdminRow(row) ? 'Admin' : 'User' }
    );
  };

  const formValid = !!form.displayName.trim() && (editing !== 'new' || looksLikeEmail(form.email));

  const save = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      if (editing === 'new') {
        const created = await createUser({
          email: form.email.trim(),
          displayName: form.displayName.trim(),
          roles: [form.role],
        });
        setIssued(created);
      } else {
        await updateUser(editing.id, { displayName: form.displayName.trim(), roles: [form.role] });
        enqueueSnackbar(`Đã lưu ${editing.email}.`);
      }
      setEditing(null);
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const confirmPending = async () => {
    const target = pending;
    setPending(null);
    if (!target) return;
    try {
      if (target.kind === 'reset') {
        setIssued(await resetUserPassword(target.user.id));
      } else if (target.kind === 'totp') {
        await resetUserTotp(target.user.id);
        enqueueSnackbar(`Đã gỡ xác thực 2 lớp của ${target.user.email}.`);
      } else {
        await updateUser(target.user.id, { disabled: target.kind === 'lock' });
        enqueueSnackbar(target.kind === 'lock' ? `Đã khoá ${target.user.email}.` : `Đã mở khoá ${target.user.email}.`);
      }
      mutate();
    } catch (e) {
      enqueueSnackbar(errorMessage(e), { variant: 'error' });
    }
  };

  const columns: GridColDef<UserAdmin>[] = [
    // Cột thao tác đứng đầu: khổ hẹp vẫn thấy nút mà không cần cuộn ngang.
    {
      field: 'actions',
      headerName: '',
      width: 176,
      sortable: false,
      renderCell: ({ row }) => {
        const self = row.id === me?.id;
        const locked = !!row.disabledAt;
        return (
          <Stack direction="row">
            <Tooltip title="Sửa">
              <IconButton aria-label={`Sửa ${row.email}`} onClick={() => openForm(row)}>
                <Iconify icon="solar:pen-bold" />
              </IconButton>
            </Tooltip>
            {!self && (
              <Tooltip title="Đặt lại mật khẩu">
                <IconButton
                  aria-label={`Đặt lại mật khẩu ${row.email}`}
                  onClick={() => setPending({ kind: 'reset', user: row })}
                >
                  <Iconify icon="solar:key-bold" />
                </IconButton>
              </Tooltip>
            )}
            {!self && row.totpEnabled && (
              <Tooltip title="Gỡ xác thực 2 lớp">
                <IconButton
                  aria-label={`Gỡ xác thực 2 lớp ${row.email}`}
                  onClick={() => setPending({ kind: 'totp', user: row })}
                >
                  <Iconify icon="solar:shield-cross-bold" />
                </IconButton>
              </Tooltip>
            )}
            {!self && (
              <Tooltip title={locked ? 'Mở khoá' : 'Khoá'}>
                <IconButton
                  aria-label={`${locked ? 'Mở khoá' : 'Khoá'} ${row.email}`}
                  color={locked ? 'default' : 'error'}
                  onClick={() => setPending({ kind: locked ? 'unlock' : 'lock', user: row })}
                >
                  <Iconify icon={locked ? 'solar:lock-keyhole-unlocked-bold' : 'solar:lock-keyhole-bold'} />
                </IconButton>
              </Tooltip>
            )}
          </Stack>
        );
      },
    },
    {
      field: 'email',
      headerName: 'Email',
      flex: 1,
      minWidth: 220,
      renderCell: ({ row }) => (
        <Stack sx={{ py: 0.5 }}>
          <Typography variant="body2">{row.email}</Typography>
          <Typography variant="caption" sx={{ color: 'text.secondary' }}>
            {row.displayName}
            {row.id === me?.id && ' (bạn)'}
          </Typography>
        </Stack>
      ),
    },
    {
      field: 'roles',
      headerName: 'Quyền',
      width: 100,
      renderCell: ({ row }) =>
        isAdminRow(row) ? <Label color="info">Admin</Label> : <Label color="default">User</Label>,
    },
    {
      field: 'disabledAt',
      headerName: 'Trạng thái',
      width: 150,
      renderCell: ({ row }) => {
        const status = row.disabledAt ? (
          <Label color="error">Đã khoá</Label>
        ) : row.mustChangePassword ? (
          <Label color="warning">Chờ đổi mật khẩu</Label>
        ) : (
          <Label color="success">Hoạt động</Label>
        );
        // 2FA nằm chung cột trạng thái: thêm cột riêng làm bảng tràn khổ 1280.
        return (
          <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
            {status}
            {row.totpEnabled && <Label color="info">2FA</Label>}
          </Stack>
        );
      },
    },
    {
      field: 'telegramLinked',
      headerName: 'Telegram',
      width: 120,
      renderCell: ({ row }) => (row.telegramLinked ? <Label color="success">đã liên kết</Label> : '—'),
    },
    {
      field: 'lastLoginAt',
      headerName: 'Đăng nhập cuối',
      width: 150,
      renderCell: ({ row }) => (row.lastLoginAt ? fDateTime(row.lastLoginAt) : 'chưa đăng nhập'),
    },
  ];

  const editingSelf = editing !== 'new' && editing?.id === me?.id;

  return (
    <Container maxWidth={settings.themeStretch ? false : 'xl'}>
      <CustomBreadcrumbs
        heading="Người dùng"
        links={[{ name: 'Tổng quan', href: paths.dashboard.root }, { name: 'Người dùng' }]}
        action={
          isAdmin && (
            <Button variant="contained" startIcon={<Iconify icon="mingcute:add-line" />} onClick={() => openForm('new')}>
              Thêm người dùng
            </Button>
          )
        }
        sx={{ mb: { xs: 3, md: 5 } }}
      />

      {!isAdmin ? (
        <Alert severity="info">Chỉ Admin quản lý người dùng.</Alert>
      ) : (
        <>
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2 }}>
            Mỗi người trực một tài khoản riêng để liên kết Telegram và bấm nút Ack / Snooze / Resolve. Tài khoản không
            xoá được, chỉ khoá: lịch sử ai đã xử lý nhóm vẫn được giữ. Khoá hay đổi quyền có hiệu lực ngay.
          </Typography>

          <Card>
            <DataGrid
              autoHeight
              rows={users}
              columns={columns}
              loading={isLoading}
              getRowHeight={() => 'auto'}
              disableRowSelectionOnClick
              disableColumnMenu
              hideFooter
              sx={{ border: 0, '& .MuiDataGrid-cell': { py: 1, display: 'flex', alignItems: 'center' } }}
            />
          </Card>
        </>
      )}

      <Dialog open={!!editing} onClose={() => setEditing(null)} fullWidth maxWidth="sm">
        <DialogTitle>{editing === 'new' ? 'Thêm người dùng' : 'Sửa người dùng'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            <TextField
              label="Email"
              value={form.email}
              disabled={editing !== 'new'}
              onChange={(e) => setForm({ ...form, email: e.target.value })}
              error={editing === 'new' && !!form.email && !looksLikeEmail(form.email)}
              helperText={editing === 'new' ? 'Dùng để đăng nhập. Không đổi được sau khi tạo.' : ' '}
            />
            <TextField
              label="Tên hiển thị"
              value={form.displayName}
              onChange={(e) => setForm({ ...form, displayName: e.target.value })}
              helperText="Hiện trong timeline và tin Telegram (ack bởi, resolve bởi)."
            />
            <TextField
              select
              label="Quyền"
              value={form.role}
              disabled={editingSelf}
              onChange={(e) => setForm({ ...form, role: e.target.value as UserRole })}
              helperText={
                editingSelf
                  ? 'Không tự đổi quyền của chính mình.'
                  : 'User: xem và xử lý Alert Group. Admin: thêm sửa cấu hình và quản lý người dùng.'
              }
            >
              <MenuItem value="User">User</MenuItem>
              <MenuItem value="Admin">Admin</MenuItem>
            </TextField>
            {editing === 'new' && (
              <Alert severity="info">Hệ thống sinh mật khẩu tạm, hiện một lần sau khi tạo. Người dùng phải đổi ở lần đăng nhập đầu.</Alert>
            )}
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button color="inherit" variant="outlined" onClick={() => setEditing(null)}>
            Huỷ
          </Button>
          <Button variant="contained" loading={saving} disabled={!formValid} onClick={save}>
            {editing === 'new' ? 'Tạo' : 'Lưu'}
          </Button>
        </DialogActions>
      </Dialog>

      <ConfirmDialog
        open={!!pending}
        onClose={() => setPending(null)}
        cancelText="Huỷ"
        title={
          pending?.kind === 'reset'
            ? `Đặt lại mật khẩu ${pending.user.email}?`
            : pending?.kind === 'totp'
              ? `Gỡ xác thực 2 lớp của ${pending.user.email}?`
              : pending?.kind === 'lock'
              ? `Khoá ${pending?.user.email}?`
              : `Mở khoá ${pending?.user.email}?`
        }
        content={
          pending?.kind === 'reset'
            ? 'Hệ thống sinh mật khẩu tạm mới; người này bị đăng xuất khỏi mọi phiên và phải đổi mật khẩu khi đăng nhập lại.'
            : pending?.kind === 'totp'
              ? 'Dùng khi người này mất cả điện thoại lẫn mã khôi phục. Sau khi gỡ, họ đăng nhập chỉ bằng mật khẩu và tự bật lại ở menu tài khoản.'
              : pending?.kind === 'lock'
              ? 'Người này bị đăng xuất ngay, không đăng nhập được và không bấm được nút trong Telegram. Nhóm họ đang nhận vẫn giữ nguyên.'
              : 'Người này đăng nhập lại được bằng mật khẩu cũ; liên kết Telegram vẫn còn.'
        }
        action={
          <Button variant="contained" color={pending?.kind === 'lock' ? 'error' : 'primary'} onClick={confirmPending}>
            {pending?.kind === 'reset'
              ? 'Đặt lại'
              : pending?.kind === 'totp'
                ? 'Gỡ 2FA'
                : pending?.kind === 'lock'
                  ? 'Khoá'
                  : 'Mở khoá'}
          </Button>
        }
      />

      <TemporaryPasswordDialog issued={issued} onClose={() => setIssued(null)} />
    </Container>
  );
}

// ----------------------------------------------------------------------

function TemporaryPasswordDialog({ issued, onClose }: { issued: WithTemporaryPassword | null; onClose: () => void }) {
  const { copy } = useCopyToClipboard();
  const { enqueueSnackbar } = useSnackbar();

  return (
    <Dialog open={!!issued} onClose={onClose} fullWidth maxWidth="sm">
      <DialogTitle>Mật khẩu tạm của {issued?.user.email}</DialogTitle>
      <DialogContent>
        <Alert severity="warning" sx={{ mb: 2 }}>
          Mật khẩu chỉ hiện một lần. Gửi cho người dùng qua kênh riêng; họ phải đổi ở lần đăng nhập đầu.
        </Alert>
        <TextField
          fullWidth
          value={issued?.temporaryPassword ?? ''}
          slotProps={{
            input: {
              readOnly: true,
              sx: { fontFamily: 'monospace' },
              endAdornment: (
                <IconButton
                  aria-label="Chép mật khẩu tạm"
                  onClick={() => {
                    copy(issued?.temporaryPassword ?? '');
                    enqueueSnackbar('Đã chép mật khẩu tạm');
                  }}
                >
                  <Iconify icon="solar:copy-bold" />
                </IconButton>
              ),
            },
          }}
        />
      </DialogContent>
      <DialogActions>
        <Button variant="contained" onClick={onClose}>
          Đã lưu mật khẩu
        </Button>
      </DialogActions>
    </Dialog>
  );
}
