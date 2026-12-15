import { it, expect, describe } from 'vitest';
import { zodResolver } from '@hookform/resolvers/zod';

import { LoginSchema } from '../login-view';

// ----------------------------------------------------------------------

type Values = { email: string; password: string };

async function resolve(values: Values) {
  const resolver = zodResolver(LoginSchema);
  return resolver(values, undefined, { fields: {}, shouldUseNativeValidation: false });
}

describe('LoginSchema qua zodResolver', () => {
  it('báo thiếu email và mật khẩu khi bỏ trống', async () => {
    const { errors } = await resolve({ email: '', password: '' });
    expect(errors.email?.message).toBe('Nhập email');
    expect(errors.password?.message).toBe('Nhập mật khẩu');
  });

  it('báo email không hợp lệ', async () => {
    const { errors } = await resolve({ email: 'abc', password: 'x' });
    expect(errors.email?.message).toBe('Email không hợp lệ');
    expect(errors.password).toBeUndefined();
  });

  it('nhận dữ liệu hợp lệ', async () => {
    const { values, errors } = await resolve({ email: 'a@b.vn', password: 'x' });
    expect(errors).toEqual({});
    expect(values).toEqual({ email: 'a@b.vn', password: 'x' });
  });
});
