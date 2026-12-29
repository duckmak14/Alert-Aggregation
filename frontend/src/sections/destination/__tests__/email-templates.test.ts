import { it, expect, describe } from 'vitest';

import {
  isEdited,
  presetOf,
  EMAIL_PRESETS,
  templateValid,
  insertVariable,
  TEMPLATE_VARIABLES,
} from '../email-templates';

describe('email templates', () => {
  it('mẫu có sẵn chỉ dùng biến đã khai báo', () => {
    const known = TEMPLATE_VARIABLES.map((v) => v.name);
    Object.values(EMAIL_PRESETS).forEach((t) => {
      const used = [...`${t.subject}\n${t.body}`.matchAll(/\{\{(.*?)\}\}/g)].map((m) => m[1]);
      expect(used.length).toBeGreaterThan(0);
      used.forEach((name) => expect(known).toContain(name));
    });
  });

  it('nhận ra mẫu đang dùng và chữ tự sửa', () => {
    expect(presetOf(null)).toBe('default');
    expect(presetOf({ ...EMAIL_PRESETS.am })).toBe('am');
    expect(presetOf(EMAIL_PRESETS.custom)).toBe('custom');
    const edited = { ...EMAIL_PRESETS.om, subject: 'khác' };
    expect(presetOf(edited)).toBe('custom');
    expect([null, EMAIL_PRESETS.om, EMAIL_PRESETS.custom, edited].map(isEdited)).toEqual([false, false, false, true]);
  });

  it('chèn biến vào vị trí con trỏ, thay đoạn đang chọn', () => {
    expect(insertVariable('a  b', 'title', 2, 2)).toEqual({ text: 'a {{title}} b', caret: 11 });
    expect(insertVariable('xoá này', 'url', 4, 7)).toEqual({ text: 'xoá {{url}}', caret: 11 });
  });

  it('tiêu đề và nội dung không được trống', () => {
    expect(templateValid(null)).toBe(true);
    expect(templateValid({ subject: ' ', body: 'x' })).toBe(false);
    expect(templateValid(EMAIL_PRESETS.manager)).toBe(true);
  });
});
