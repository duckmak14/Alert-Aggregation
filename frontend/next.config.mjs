/**
 * @type {import('next').NextConfig}
 */

const nextConfig = {
  trailingSlash: true,
  images: { unoptimized: true },
  // Không lộ "X-Powered-By: Next.js".
  poweredByHeader: false,
  experimental: {
    optimizePackageImports: ['@mui/lab'],
  },

  // Trình duyệt gọi /api/... cùng tên miền; Next chuyển tiếp phía server sang backend (không CORS, không lộ địa chỉ backend).
  // BACKEND_URL đặt lúc chạy (Deployment trên OpenShift); máy dev mặc định http://localhost:5000.
  async rewrites() {
    const backendUrl = process.env.BACKEND_URL || 'http://localhost:5000';
    return [{ source: '/api/:path*', destination: `${backendUrl}/api/:path*` }];
  },
};

export default nextConfig;
