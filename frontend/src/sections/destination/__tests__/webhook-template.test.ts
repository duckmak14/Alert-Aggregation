import { it, expect, describe } from 'vitest';

import { WEBHOOK_STARTER, webhookBodyError } from '../webhook-template';

describe('webhook template', () => {
  it('chữ khởi đầu là JSON hợp lệ', () => {
    expect(webhookBodyError(WEBHOOK_STARTER)).toBeNull();
    expect(JSON.parse(WEBHOOK_STARTER).description).toBe('{{summary}}\n{{alerts}}');
  });

  it('báo lỗi body sai, body mặc định luôn hợp lệ', () => {
    expect(webhookBodyError(null)).toBeNull();
    expect(webhookBodyError('[1]')).toBeNull();
    ['', '  ', '{"a": {{title}}}', '"chuỗi"', 'null', '{"a": 1,}'].forEach((body) =>
      expect(webhookBodyError(body), body).not.toBeNull()
    );
  });
});
