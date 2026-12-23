import { paths } from 'src/routes/paths';

import packageJson from '../package.json';

// ----------------------------------------------------------------------

export const CONFIG = {
  appName: 'Alert Aggregation',
  appVersion: packageJson.version,
  /** Gốc API backend. Để trống = gọi đường dẫn tương đối (Next rewrites chuyển tiếp /api sang backend). */
  serverUrl: process.env.NEXT_PUBLIC_HOST_API ?? '',
  auth: {
    /** NEXT_PUBLIC_AUTH_SKIP=true: bỏ qua đăng nhập (dựng giao diện khi chưa có backend). */
    skip: process.env.NEXT_PUBLIC_AUTH_SKIP === 'true',
    redirectPath: paths.dashboard.root,
  },
  /**
   * `false`: ẩn tab Lịch trực, ô và cột Lịch trực ở Routes (menu thành "Escalation"). Chỉ ẩn trên web: dữ liệu và API
   * lịch trực giữ nguyên, Route đã gắn lịch vẫn giữ khi lưu.
   */
  showOncallSchedules: false,
};

export const HOST_API = CONFIG.serverUrl;

export const PATH_AFTER_LOGIN = CONFIG.auth.redirectPath;
