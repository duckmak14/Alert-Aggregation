// ----------------------------------------------------------------------

export type AuthUser = {
  id: string;
  email: string;
  displayName: string;
  roles: string[];
  telegramLinked?: boolean;
  /** Đang dùng mật khẩu tạm: phải đổi trước khi dùng tiếp. */
  mustChangePassword?: boolean;
  /** Đã bật xác thực 2 lớp (TOTP). */
  totpEnabled?: boolean;
  /** Số mã khôi phục chưa dùng. */
  recoveryCodesLeft?: number;
  avatarUrl?: string | null;
};

/** Lớp thứ hai khi đăng nhập: mã 6 số hoặc một mã khôi phục. */
export type SecondFactor = { totpCode?: string; recoveryCode?: string };

export type AuthUserType = AuthUser | null;

export type AuthStateType = {
  loading: boolean;
  user: AuthUserType;
};

export type JWTContextType = {
  user: AuthUserType;
  method: 'jwt';
  loading: boolean;
  authenticated: boolean;
  unauthenticated: boolean;
  /** Tài khoản đã bật TOTP mà thiếu mã: lỗi có `code: 'totp_required'`. Trả người dùng vừa đăng nhập. */
  login: (email: string, password: string, second?: SecondFactor) => Promise<AuthUser>;
  /** Đọc lại `/auth/me` (sau khi bật / tắt 2FA). */
  refreshUser: () => Promise<void>;
  logout: () => Promise<void>;
  /** Đổi mật khẩu của chính mình; nhận token mới (các phiên khác bị đăng xuất). */
  changePassword: (currentPassword: string, newPassword: string) => Promise<void>;
};
