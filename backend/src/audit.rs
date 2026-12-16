//! Audit log: thay đổi cấu hình và tài khoản. Xem design/plans/audit-log.md.
//!
//! - Ghi bằng `record` trong **cùng transaction** với thay đổi: rollback thì không có dòng nhật ký, và ngược lại.
//! - `changes` tính bằng `diff` từ JSON của DTO (tên trường camelCase như API). Không bao giờ chứa bí mật (`SECRET_KEYS`).
//! - Thao tác trên Alert Group không ghi ở đây: `timeline_entries` đã có người làm và nguồn.
use crate::auth::CurrentUser;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

/// Giữ nhật ký chừng này ngày; `groups::sweep` xoá phần cũ hơn theo lô.
pub const RETENTION_DAYS: i32 = 365;
/// Số dòng xoá tối đa mỗi lượt `sweep`, để không giữ lock lâu.
pub const RETENTION_BATCH: i64 = 1000;

/// Trường không bao giờ được ghi giá trị (kể cả khi DTO lỡ có).
const SECRET_KEYS: [&str; 11] = [
    "token",
    "tokenHash",
    "password",
    "passwordHash",
    "temporaryPassword",
    "code",
    "codeHash",
    "secret",
    "totpCode",
    "recoveryCode",
    "recoveryCodes",
];
/// Trường luôn bỏ qua: định danh và mốc thời gian tự đổi theo mỗi lần ghi.
const ALWAYS_IGNORED: [&str; 3] = ["id", "createdAt", "updatedAt"];

pub struct Entry {
    pub actor_id: Option<Uuid>,
    /// `None`: lấy email của `actor_id` lúc ghi.
    pub actor_label: Option<String>,
    pub source: &'static str,
    pub action: &'static str,
    pub target_type: &'static str,
    pub target_id: Option<String>,
    pub target_label: Option<String>,
    pub changes: Value,
    /// Làm bằng Personal Access Token: `record` thêm `tokenId` vào `changes`.
    pub token_id: Option<Uuid>,
}

impl Entry {
    /// Thao tác của người dùng đang gọi API: nguồn `web` (JWT) hoặc `api` (Personal Access Token).
    pub fn user(
        user: &CurrentUser,
        action: &'static str,
        target_type: &'static str,
        target_id: impl ToString,
        target_label: impl Into<String>,
    ) -> Self {
        let mut entry = Self::web(user.id, action, target_type, target_id, target_label);
        if user.token_id.is_some() {
            entry.source = "api";
            entry.token_id = user.token_id;
        }
        entry
    }

    /// Thao tác của người dùng `actor`, nguồn `web` (đổi bằng `via`).
    pub fn web(
        actor: Uuid,
        action: &'static str,
        target_type: &'static str,
        target_id: impl ToString,
        target_label: impl Into<String>,
    ) -> Self {
        Self {
            actor_id: Some(actor),
            actor_label: None,
            source: "web",
            action,
            target_type,
            target_id: Some(target_id.to_string()),
            target_label: Some(target_label.into()),
            changes: json!({}),
            token_id: None,
        }
    }

    /// Đổi nguồn (mặc định `web`), ví dụ `telegram` khi thao tác qua bot.
    pub fn via(mut self, source: &'static str) -> Self {
        self.source = source;
        self
    }

    pub fn changes(mut self, changes: Value) -> Self {
        self.changes = changes;
        self
    }
}

pub async fn record(conn: &mut PgConnection, entry: &Entry) -> sqlx::Result<()> {
    let changes = with_token(&entry.changes, entry.token_id);
    sqlx::query(
        "INSERT INTO audit_log (actor_id, actor_label, source, action, target_type, target_id, target_label, changes) \
         VALUES ($1, COALESCE($2, (SELECT email FROM users WHERE id = $1), ''), $3, $4, $5, $6, $7, $8)",
    )
    .bind(entry.actor_id)
    .bind(&entry.actor_label)
    .bind(entry.source)
    .bind(entry.action)
    .bind(entry.target_type)
    .bind(&entry.target_id)
    .bind(&entry.target_label)
    .bind(&changes)
    .execute(conn)
    .await?;
    Ok(())
}

/// `changes` kèm `tokenId: { to }` (chỉ định danh, không phải bí mật) khi làm bằng Personal Access Token; giữ dạng
/// `{ from?, to? }` như mọi trường khác để màn Nhật ký hiện được.
fn with_token(changes: &Value, token_id: Option<Uuid>) -> Value {
    let mut changes = changes.clone();
    if let (Some(id), Some(map)) = (token_id, changes.as_object_mut()) {
        map.insert("tokenId".to_owned(), json!({ "to": id }));
    }
    changes
}

/// JSON của một DTO để đưa vào `diff`.
pub fn json_of<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Trường nào đổi: `{ "<trường>": { "from": …, "to": … } }`.
/// Tạo (`before = None`): chỉ `to`, bỏ trường `null`. Xoá (`after = None`): chỉ `from`, bỏ trường `null`.
/// Bỏ qua `ignore`, `ALWAYS_IGNORED` và mọi trường bí mật.
pub fn diff(before: Option<&Value>, after: Option<&Value>, ignore: &[&str]) -> Value {
    let empty = Map::new();
    let as_map = |v: Option<&Value>| v.and_then(Value::as_object).unwrap_or(&empty).clone();
    let (old, new) = (as_map(before), as_map(after));
    let skip = |key: &str| ignore.contains(&key) || ALWAYS_IGNORED.contains(&key) || SECRET_KEYS.contains(&key);

    let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
    keys.sort();
    keys.dedup();

    let mut out = Map::new();
    for key in keys.into_iter().filter(|k| !skip(k)) {
        let (from, to) = (old.get(key), new.get(key));
        let change = match (before.is_some(), after.is_some()) {
            (false, _) => to.filter(|v| !v.is_null()).map(|v| json!({ "to": v })),
            (_, false) => from.filter(|v| !v.is_null()).map(|v| json!({ "from": v })),
            _ if from == to => None,
            _ => Some(json!({ "from": from.unwrap_or(&Value::Null), "to": to.unwrap_or(&Value::Null) })),
        };
        if let Some(change) = change {
            out.insert(key.clone(), change);
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_update_only_changed_fields() {
        let before =
            json!({ "id": 1, "name": "a", "matchers": ["x=1"], "enabled": true, "updatedAt": "t1", "openGroups": 3 });
        let after = json!({ "id": 1, "name": "b", "matchers": ["x=1", "y=2"], "enabled": true, "updatedAt": "t2", "openGroups": 5 });
        assert_eq!(
            diff(Some(&before), Some(&after), &["openGroups"]),
            json!({
                "matchers": { "from": ["x=1"], "to": ["x=1", "y=2"] },
                "name": { "from": "a", "to": "b" },
            })
        );
        // Không đổi gì: rỗng.
        assert_eq!(diff(Some(&before), Some(&before), &[]), json!({}));
        // Trường null ↔ có giá trị vẫn là thay đổi.
        let locked = json!({ "disabledAt": "2026-12-15T00:00:00Z" });
        assert_eq!(
            diff(Some(&json!({ "disabledAt": null })), Some(&locked), &[]),
            json!({ "disabledAt": { "from": null, "to": "2026-12-15T00:00:00Z" } })
        );
    }

    #[test]
    fn diff_create_and_delete() {
        let value = json!({ "id": 7, "name": "r", "destinationId": null, "createdAt": "t" });
        assert_eq!(diff(None, Some(&value), &[]), json!({ "name": { "to": "r" } }));
        assert_eq!(diff(Some(&value), None, &[]), json!({ "name": { "from": "r" } }));
    }

    #[test]
    fn token_id_added_only_for_pat() {
        let changes = json!({ "name": { "to": "r" } });
        assert_eq!(with_token(&changes, None), changes);
        let id = Uuid::nil();
        assert_eq!(
            with_token(&changes, Some(id)),
            json!({ "name": { "to": "r" }, "tokenId": { "to": "00000000-0000-0000-0000-000000000000" } })
        );
    }

    #[test]
    fn diff_never_contains_secrets() {
        let before = json!({ "name": "i", "token": "old", "tokenHash": "h1", "passwordHash": "p1" });
        let after = json!({ "name": "i", "token": "new", "tokenHash": "h2", "passwordHash": "p2",
                            "temporaryPassword": "x", "code": "c", "codeHash": "ch", "password": "pw",
                            "secret": "s", "totpCode": "123456", "recoveryCode": "r", "recoveryCodes": ["r"] });
        assert_eq!(diff(Some(&before), Some(&after), &[]), json!({}));
        assert_eq!(diff(None, Some(&after), &[]), json!({ "name": { "to": "i" } }));
    }
}
