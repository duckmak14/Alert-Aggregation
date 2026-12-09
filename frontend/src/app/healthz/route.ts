// ----------------------------------------------------------------------
// Đường kiểm tra sống cho readinessProbe / livenessProbe (OpenShift). Chỉ trả 200, không gọi backend.
// Có `trailingSlash: true` trong next.config.mjs → đường thật là `/healthz/`.
// ----------------------------------------------------------------------

export const dynamic = 'force-dynamic';

function ok(body: string | null) {
  return new Response(body, {
    status: 200,
    headers: { 'Content-Type': 'text/plain; charset=utf-8', 'Cache-Control': 'no-store' },
  });
}

export function GET() {
  return ok('ok');
}

export function HEAD() {
  return ok(null);
}
