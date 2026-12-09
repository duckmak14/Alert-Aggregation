import axios, { AxiosRequestConfig } from 'axios';

import { HOST_API } from 'src/config-global';

// ----------------------------------------------------------------------

const axiosInstance = axios.create({ baseURL: HOST_API });

axiosInstance.interceptors.response.use(
  (res) => res,
  (error) => {
    // Token hết hạn / bị thu hồi giữa phiên → về trang đăng nhập.
    if (
      typeof window !== 'undefined' &&
      error?.response?.status === 401 &&
      sessionStorage.getItem('accessToken') &&
      !window.location.pathname.startsWith('/auth/')
    ) {
      sessionStorage.removeItem('accessToken');
      delete axiosInstance.defaults.headers.common.Authorization;
      window.location.href = '/auth/login';
    }
    return Promise.reject(error?.response?.data ?? error?.message ?? 'Something went wrong');
  }
);

export default axiosInstance;

// ----------------------------------------------------------------------

export const fetcher = async (args: string | [string, AxiosRequestConfig]) => {
  const [url, config] = Array.isArray(args) ? args : [args];
  const res = await axiosInstance.get(url, { ...config });
  return res.data;
};

// ----------------------------------------------------------------------

export const endpoints = {
  auth: {
    me: '/api/auth/me',
    login: '/api/auth/login',
  },
  alerts: {
    list: '/api/alerts',
    details: (id: string) => `/api/alerts/${id}`,
    summary: '/api/alerts/summary',
  },
  sources: '/api/sources',
};
