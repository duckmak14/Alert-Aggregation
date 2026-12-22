import { it, expect, describe } from 'vitest';

import { describeTimeline } from '../../alert/labels';
import { suggestedSeverity, describeIncidentEvent } from '../labels';

describe('describeIncidentEvent', () => {
  it('mô tả đổi trạng thái, mức, chỉ huy', () => {
    expect(
      describeIncidentEvent('status_changed', { from: 'investigating', to: 'monitoring' })
    ).toBe('Đang điều tra → Đang theo dõi');
    expect(describeIncidentEvent('severity_changed', { from: 'sev3', to: 'sev1' })).toBe(
      'Mức SEV3 → SEV1'
    );
    expect(describeIncidentEvent('commander_changed', { userName: 'An' })).toBe('Chỉ huy mới: An');
  });

  it('mô tả cập nhật kèm trạng thái và nhóm chuyển Incident', () => {
    expect(describeIncidentEvent('update', { text: 'Đã rollback', to: 'monitoring' })).toBe(
      '[Đang theo dõi] Đã rollback'
    );
    expect(describeIncidentEvent('update', { text: 'Đang xem log' })).toBe('Đang xem log');
    expect(describeIncidentEvent('group_detached', { number: 31, movedTo: 2 })).toBe(
      'Nhóm #31 chuyển sang INC-2'
    );
    expect(
      describeIncidentEvent('group_attached', { number: 31, title: 'KubePodCrashLooping' })
    ).toBe('Gắn nhóm #31 KubePodCrashLooping');
  });

  it('mô tả người hỗ trợ và thao tác qua Telegram', () => {
    expect(
      describeIncidentEvent('responder_added', { userName: 'Bình', scheduleName: 'Ops' })
    ).toBe('Mời hỗ trợ: Bình (đang trực lịch Ops)');
    expect(describeIncidentEvent('responder_added', { userName: 'Bình' })).toBe('Mời hỗ trợ: Bình');
    expect(describeIncidentEvent('responder_joined', { userName: 'Bình', via: 'telegram' })).toBe(
      'Bình tham gia hỗ trợ (qua Telegram)'
    );
    expect(describeIncidentEvent('update', { text: 'xong', via: 'telegram' })).toBe(
      'xong (qua Telegram)'
    );
  });

  it('gợi ý SEV khớp backend', () => {
    expect(suggestedSeverity('critical')).toBe('sev2');
    expect(suggestedSeverity('warning')).toBe('sev3');
  });
});

describe('describeTimeline của nhóm', () => {
  it('mô tả gắn / gỡ Incident', () => {
    expect(
      describeTimeline('incident_attached', { incidentNumber: 12, incidentTitle: 'DB chậm' })
    ).toBe('Gắn vào INC-12: DB chậm');
    expect(describeTimeline('incident_detached', { incidentNumber: 12, movedTo: 13 })).toBe(
      'Chuyển từ INC-12 sang INC-13'
    );
    expect(describeTimeline('incident_detached', { incidentNumber: 12 })).toBe('Gỡ khỏi INC-12');
  });
});
