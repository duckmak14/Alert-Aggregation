'use client';

import { useMemo, useState, useEffect, useCallback } from 'react';

import axios, { endpoints } from 'src/utils/axios';

import { CONFIG } from 'src/config-global';

import { AuthContext } from './auth-context';
import type { AuthUser, SecondFactor, AuthStateType } from '../../types';
import { setSession, STORAGE_KEY, isValidToken } from './utils';

// ----------------------------------------------------------------------
// Đăng nhập JWT tối giản: POST /api/auth/login → { accessToken, user }, GET /api/auth/me khi tải lại trang.
// Hợp đồng API sẽ chốt khi dựng backend.
// ----------------------------------------------------------------------

const DEV_USER: AuthUser = {
  id: 'dev',
  email: 'dev@localhost',
  displayName: 'Dev User',
  roles: ['Admin'],
};

type Props = {
  children: React.ReactNode;
};

export function AuthProvider({ children }: Props) {
  const [state, setState] = useState<AuthStateType>({ loading: true, user: null });

  const initialize = useCallback(async () => {
    if (CONFIG.auth.skip) {
      setState({ loading: false, user: DEV_USER });
      return;
    }

    try {
      const accessToken = sessionStorage.getItem(STORAGE_KEY);
      if (isValidToken(accessToken)) {
        setSession(accessToken);
        const res = await axios.get<AuthUser>(endpoints.auth.me);
        setState({ loading: false, user: res.data });
        return;
      }
    } catch (error) {
      console.error(error);
    }
    setSession(null);
    setState({ loading: false, user: null });
  }, []);

  useEffect(() => {
    initialize();
  }, [initialize]);

  const login = useCallback(async (email: string, password: string, second?: SecondFactor) => {
    const res = await axios.post<{ accessToken: string; user: AuthUser }>(endpoints.auth.login, {
      email,
      password,
      ...second,
    });
    setSession(res.data.accessToken);
    setState({ loading: false, user: res.data.user });
    return res.data.user;
  }, []);

  const refreshUser = useCallback(async () => {
    const res = await axios.get<AuthUser>(endpoints.auth.me);
    setState({ loading: false, user: res.data });
  }, []);

  const logout = useCallback(async () => {
    setSession(null);
    setState({ loading: false, user: CONFIG.auth.skip ? DEV_USER : null });
  }, []);

  const changePassword = useCallback(async (currentPassword: string, newPassword: string) => {
    const res = await axios.post<{ accessToken: string; user: AuthUser }>(endpoints.auth.password, {
      currentPassword,
      newPassword,
    });
    setSession(res.data.accessToken);
    setState({ loading: false, user: res.data.user });
  }, []);

  const status = state.loading ? 'loading' : state.user ? 'authenticated' : 'unauthenticated';

  const value = useMemo(
    () => ({
      user: state.user,
      method: 'jwt' as const,
      loading: status === 'loading',
      authenticated: status === 'authenticated',
      unauthenticated: status === 'unauthenticated',
      login,
      logout,
      changePassword,
      refreshUser,
    }),
    [state.user, status, login, logout, changePassword, refreshUser]
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}
