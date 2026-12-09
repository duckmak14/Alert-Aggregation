// @vitest-environment node
import { it, vi, expect, describe, afterEach } from 'vitest';

import { GET, HEAD } from 'src/app/healthz/route';

// ----------------------------------------------------------------------

describe('/healthz (probe Kubernetes)', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('answers 200 without calling the backend', async () => {
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);

    const res = GET();

    expect(res.status).toBe(200);
    expect(await res.text()).toBe('ok');
    expect(res.headers.get('cache-control')).toBe('no-store');
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('answers HEAD with 200 and no body', async () => {
    const res = HEAD();

    expect(res.status).toBe(200);
    expect(await res.text()).toBe('');
  });
});
