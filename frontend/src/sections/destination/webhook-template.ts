// Body JSON tự soạn của Destination Webhook.

/** Chữ khởi đầu khi chọn "Tự soạn". */
export const WEBHOOK_STARTER = `{
  "event": "{{event_code}}",
  "title": "[{{label.system}}] {{title}} - {{event}}",
  "severity": "{{severity}}",
  "status": "{{status_code}}",
  "description": "{{summary}}\\n{{alerts}}",
  "link": "{{url}}"
}`;

/** Lỗi để hiện dưới ô soạn, `null` = hợp lệ. Tên biến do backend kiểm. */
export function webhookBodyError(body: string | null) {
  if (body === null) return null;
  if (!body.trim()) return 'Nhập body JSON.';
  try {
    const value = JSON.parse(body);
    return typeof value === 'object' && value !== null ? null : 'Body phải là object hoặc mảng JSON.';
  } catch {
    return 'Chưa phải JSON hợp lệ: kiểm dấu phẩy, dấu ngoặc và để biến trong dấu nháy kép.';
  }
}
