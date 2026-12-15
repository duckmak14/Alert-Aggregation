// ----------------------------------------------------------------------

export type AuthUser = {
  id: string;
  email: string;
  displayName: string;
  roles: string[];
  telegramLinked?: boolean;
  /** Đang dùng mật khẩu tạm: phải đổi trước khi dùng tiếp. */
  mustChangePassword?: boolean;
  avatarUrl?: string | null;
};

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
  login: (email: string, password: string) => Promise<void>;
  logout: () => Promise<void>;
  /** Đổi mật khẩu của chính mình; nhận token mới (các phiên khác bị đăng xuất). */
  changePassword: (currentPassword: string, newPassword: string) => Promise<void>;
};
