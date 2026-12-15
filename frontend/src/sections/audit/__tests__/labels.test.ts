import { it, expect, describe } from 'vitest';

import { auditActionLabel, formatAuditValue, summarizeAuditChanges } from '../labels';

describe('Audit log labels', () => {
  it('nhãn hành động, mã lạ giữ nguyên', () => {
    expect(auditActionLabel('route.update')).toBe('Sửa Route');
    expect(auditActionLabel('future.thing')).toBe('future.thing');
  });

  it('tóm tắt thay đổi: sửa, tạo, xoá', () => {
    expect(
      summarizeAuditChanges('route.update', {
        name: { from: 'a', to: 'b' },
        destinationId: { from: null, to: 'x' },
      })
    ).toBe('name: a → b; destinationId: — → x');
    expect(summarizeAuditChanges('route.create', { matchers: { to: ['x="1"'] } })).toBe('matchers: ["x=\\"1\\""]');
    expect(summarizeAuditChanges('route.delete', { name: { from: 'r' } })).toBe('name: r');
    expect(summarizeAuditChanges('integration.rotate_token', {})).toBe('');
  });

  it('đăng nhập thất bại hiện lý do', () => {
    expect(summarizeAuditChanges('auth.login_failed', { reason: 'wrong_password' } as never)).toBe('sai mật khẩu');
  });

  it('giá trị dài bị cắt', () => {
    expect(formatAuditValue('x'.repeat(100), 10)).toBe(`${'x'.repeat(9)}…`);
  });
});
