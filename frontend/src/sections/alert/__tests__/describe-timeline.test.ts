import { it, expect, describe } from 'vitest';

import { describeTimeline } from '../labels';

describe('describeTimeline', () => {
  it('mô tả sự kiện của giai đoạn Act', () => {
    expect(describeTimeline('ack_timeout', { minutes: 30 })).toBe(
      'Quá 30 phút sau khi ack chưa xong, nhóm firing lại'
    );
    expect(describeTimeline('reminder', { count: 2, max: 3 })).toBe(
      'Nhắc lại lần 2/3: nhóm vẫn firing, chưa ai nhận'
    );
  });

  it('ghi nguồn khi thao tác qua Telegram', () => {
    expect(describeTimeline('acknowledged', { via: 'telegram' })).toBe('Acknowledge (qua Telegram)');
    expect(describeTimeline('acknowledged', {})).toBe('Acknowledge');
  });
});
