import { m } from 'motion/react';
import { useState } from 'react';

import Box from '@mui/material/Box';
import Avatar from '@mui/material/Avatar';
import Dialog from '@mui/material/Dialog';
import Divider from '@mui/material/Divider';
import { alpha } from '@mui/material/styles';
import MenuItem from '@mui/material/MenuItem';
import MenuList from '@mui/material/MenuList';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import DialogTitle from '@mui/material/DialogTitle';
import DialogContent from '@mui/material/DialogContent';

import { paths } from 'src/routes/paths';
import { useRouter } from 'src/routes/hooks';

import { useAuthContext } from 'src/auth/hooks';

import { varHover } from 'src/components/animate';
import { useSnackbar } from 'src/components/snackbar';
import CustomPopover, { usePopover } from 'src/components/custom-popover';

import { ChangePasswordForm } from 'src/sections/auth/change-password-form';

import TotpDialog from './totp-dialog';
import ApiTokenDialog from './api-token-dialog';
import TelegramLinkDialog from './telegram-link-dialog';

// ----------------------------------------------------------------------

export default function AccountPopover() {
  const router = useRouter();
  const { user, logout } = useAuthContext();
  const popover = usePopover();
  const [linkOpen, setLinkOpen] = useState(false);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [tokensOpen, setTokensOpen] = useState(false);
  const [totpOpen, setTotpOpen] = useState(false);
  const { enqueueSnackbar } = useSnackbar();

  const handleLogout = async () => {
    popover.onClose();
    await logout();
    router.replace(paths.auth.login);
  };

  return (
    <>
      <IconButton
        component={m.button}
        whileTap="tap"
        whileHover="hover"
        variants={varHover(1.05)}
        onClick={popover.onOpen}
        sx={{
          width: 40,
          height: 40,
          background: (theme) => alpha(theme.palette.grey[500], 0.08),
          ...(popover.open && {
            background: (theme) =>
              `linear-gradient(135deg, ${theme.palette.primary.light} 0%, ${theme.palette.primary.main} 100%)`,
          }),
        }}
      >
        <Avatar
          src={user?.avatarUrl ?? undefined}
          alt={user?.displayName}
          sx={{
            width: 36,
            height: 36,
            border: (theme) => `solid 2px ${theme.palette.background.default}`,
          }}
        >
          {user?.displayName?.charAt(0).toUpperCase()}
        </Avatar>
      </IconButton>

      <CustomPopover open={popover.open} onClose={popover.onClose} sx={{ width: 220, p: 0 }}>
        <Box sx={{ p: 2, pb: 1.5 }}>
          <Typography variant="subtitle2" noWrap>
            {user?.displayName}
          </Typography>
          <Typography variant="body2" sx={{ color: 'text.secondary' }} noWrap>
            {user?.email}
          </Typography>
        </Box>

        <Divider sx={{ borderStyle: 'dashed' }} />

        <MenuList>
          <MenuItem
            onClick={() => {
              popover.onClose();
              setLinkOpen(true);
            }}
            sx={{ m: 1 }}
          >
            Liên kết Telegram
          </MenuItem>
          <MenuItem
            onClick={() => {
              popover.onClose();
              setTokensOpen(true);
            }}
            sx={{ m: 1 }}
          >
            Token API
          </MenuItem>
          <MenuItem
            onClick={() => {
              popover.onClose();
              setPasswordOpen(true);
            }}
            sx={{ m: 1 }}
          >
            Đổi mật khẩu
          </MenuItem>
          <MenuItem
            onClick={() => {
              popover.onClose();
              setTotpOpen(true);
            }}
            sx={{ m: 1 }}
          >
            Xác thực 2 lớp
          </MenuItem>
          <MenuItem
            onClick={handleLogout}
            sx={{ m: 1, fontWeight: 'fontWeightBold', color: 'error.main' }}
          >
            Đăng xuất
          </MenuItem>
        </MenuList>
      </CustomPopover>

      <TelegramLinkDialog open={linkOpen} onClose={() => setLinkOpen(false)} />
      <ApiTokenDialog open={tokensOpen} onClose={() => setTokensOpen(false)} />
      <TotpDialog open={totpOpen} onClose={() => setTotpOpen(false)} />

      <Dialog open={passwordOpen} onClose={() => setPasswordOpen(false)} fullWidth maxWidth="xs">
        <DialogTitle>Đổi mật khẩu</DialogTitle>
        <DialogContent>
          <Typography variant="body2" sx={{ color: 'text.secondary', mb: 2.5 }}>
            Các phiên đăng nhập khác của bạn sẽ bị đăng xuất.
          </Typography>
          {passwordOpen && (
            <ChangePasswordForm
              onCancel={() => setPasswordOpen(false)}
              onDone={() => {
                setPasswordOpen(false);
                enqueueSnackbar('Đã đổi mật khẩu.');
              }}
            />
          )}
        </DialogContent>
      </Dialog>
    </>
  );
}
