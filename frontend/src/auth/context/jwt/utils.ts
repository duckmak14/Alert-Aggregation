import axios from 'src/utils/axios';

// ----------------------------------------------------------------------

export const STORAGE_KEY = 'accessToken';

function jwtDecode(token: string): { exp?: number } {
  const base64 = token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/');
  const json = decodeURIComponent(
    window
      .atob(base64)
      .split('')
      .map((c) => `%${`00${c.charCodeAt(0).toString(16)}`.slice(-2)}`)
      .join('')
  );
  return JSON.parse(json);
}

export const isValidToken = (accessToken: string | null): accessToken is string => {
  if (!accessToken) return false;
  try {
    const { exp } = jwtDecode(accessToken);
    return !exp || exp > Date.now() / 1000;
  } catch {
    return false;
  }
};

export const setSession = (accessToken: string | null) => {
  if (accessToken) {
    sessionStorage.setItem(STORAGE_KEY, accessToken);
    axios.defaults.headers.common.Authorization = `Bearer ${accessToken}`;
  } else {
    sessionStorage.removeItem(STORAGE_KEY);
    delete axios.defaults.headers.common.Authorization;
  }
};
