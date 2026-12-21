import { it, expect, describe } from 'vitest';

import { describeTimeline } from '../labels';

describe('describeTimeline', () => {
  it('mô tả silence trên Alertmanager', () => {
    expect(describeTimeline('silenced', { until: null, silences: [{}, {}], comment: 'bảo trì' })).toBe(
      'Silence trên Alertmanager (2) tới ?: bảo trì'
    );
    expect(describeTimeline('silence_expired', {})).toBe('Silence bị gỡ trên Alertmanager, nhóm firing lại');
  });

  it('mô tả sự kiện của giai đoạn Act', () => {
    expect(describeTimeline('ack_timeout', { minutes: 30 })).toBe(
      'Quá 30 phút sau khi ack chưa xong, nhóm firing lại'
    );
    expect(describeTimeline('reminder', { count: 2, max: 3 })).toBe(
      'Nhắc lại lần 2/3: nhóm vẫn firing, chưa ai nhận'
    );
  });

  it('mô tả các bước escalation', () => {
    expect(
      describeTimeline('escalation', {
        step: 2,
        steps: 3,
        round: 1,
        rounds: 2,
        scheduleName: 'Ops',
        userName: 'An',
        telegramUserId: 42,
      })
    ).toBe('Escalation bước 2/3 (lượt 1/2): báo An (mention + tin riêng) — lịch Ops');
    expect(describeTimeline('escalation', { step: 1, steps: 1, rounds: 1, userName: 'An' })).toBe(
      'Escalation bước 1/1: báo An (chưa liên kết Telegram, chỉ nhắc tên)'
    );
    expect(
      describeTimeline('escalation', { step: 1, steps: 2, rounds: 1, scheduleName: 'Ops', reason: 'no_oncall' })
    ).toBe('Escalation bước 1/2: không có ai đang trực — lịch Ops');
    expect(describeTimeline('escalation_exhausted', { policy: 'P' })).toBe(
      'Escalation P đã báo hết các bước, nhóm vẫn chưa ai nhận'
    );
  });

  it('ghi nguồn khi thao tác qua Telegram', () => {
    expect(describeTimeline('acknowledged', { via: 'telegram' })).toBe('Acknowledge (qua Telegram)');
    expect(describeTimeline('acknowledged', {})).toBe('Acknowledge');
  });
});
