//! Silence sync (L2 giai đoạn 3): gọi API v2 của Alertmanager để tạo / gỡ silence cho Alert Group, và đồng bộ danh
//! sách silence về bảng `am_silences` mỗi 60 s. Xem `design/plans/l2-silence-sync.md`.
//!
//! Không bao giờ gọi mạng khi đang giữ `groups::lock`: gọi Alertmanager trước, ghi nhóm sau.
//! Token bearer đọc từ biến môi trường `Alertmanager__Tokens__<khoá>`, không lưu DB, không log.
use crate::alertmanager::Labels;
use crate::groups;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json as DbJson;
use sqlx::{FromRow, PgPool};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use uuid::Uuid;

/// Khoá advisory riêng của vòng đồng bộ (chỉ một replica chạy mỗi lượt). Khác `groups::lock`.
const SYNC_LOCK: i64 = 0x5113_0003;
const SYNC_INTERVAL: Duration = Duration::from_secs(60);
pub const MAX_SILENCE_MINUTES: i64 = 7 * 24 * 60;

// ----------------------------------------------------------------------
// Matcher

/// Matcher theo API v2 của Alertmanager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceMatcher {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub is_regex: bool,
    #[serde(default = "yes")]
    pub is_equal: bool,
}

fn yes() -> bool {
    true
}

impl std::fmt::Display for SilenceMatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let op = match (self.is_regex, self.is_equal) {
            (false, true) => "=",
            (false, false) => "!=",
            (true, true) => "=~",
            (true, false) => "!~",
        };
        write!(f, "{}{}\"{}\"", self.name, op, self.value.replace('"', "\\\""))
    }
}

fn eq(name: &str, value: &str) -> SilenceMatcher {
    SilenceMatcher {
        name: name.to_owned(),
        value: value.to_owned(),
        is_regex: false,
        is_equal: true,
    }
}

/// Matcher cho silence của một nhóm trên một Integration: `=` cho từng label của Group key, bỏ label tĩnh của
/// Integration (Alertmanager không có các label đó); luôn có `alertname` (nhiều tên thì regex `a|b`).
pub fn build_matchers(
    group_key: &BTreeMap<String, String>,
    static_labels: &Labels,
    alertnames: &[String],
) -> Result<Vec<SilenceMatcher>, String> {
    let mut out: Vec<SilenceMatcher> = group_key
        .iter()
        .filter(|(k, v)| static_labels.get(*k) != Some(*v))
        .map(|(k, v)| eq(k, v))
        .collect();
    if !out.iter().any(|m| m.name == "alertname") {
        let names: BTreeSet<&str> = alertnames
            .iter()
            .map(String::as_str)
            .filter(|n| !n.is_empty())
            .collect();
        match names.len() {
            0 => {}
            1 => out.push(eq("alertname", names.iter().next().copied().unwrap_or_default())),
            _ => out.push(SilenceMatcher {
                name: "alertname".to_owned(),
                value: names.iter().map(|n| regex::escape(n)).collect::<Vec<_>>().join("|"),
                is_regex: true,
                is_equal: true,
            }),
        }
    }
    // Alertmanager từ chối silence mà mọi matcher đều khớp chuỗi rỗng.
    if !out.iter().any(|m| !m.value.is_empty() && m.is_equal) {
        return Err("Không dựng được matcher cho silence (Group key rỗng).".to_owned());
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Silence khớp bộ label (giống Alertmanager: regex neo hai đầu, label thiếu = chuỗi rỗng).
pub fn silence_matches(matchers: &[SilenceMatcher], labels: &Labels) -> bool {
    !matchers.is_empty()
        && matchers.iter().all(|m| {
            let actual = labels.get(&m.name).map(String::as_str).unwrap_or("");
            let hit = if m.is_regex {
                Regex::new(&format!("^(?:{})$", m.value)).is_ok_and(|r| r.is_match(actual))
            } else {
                actual == m.value
            };
            hit == m.is_equal
        })
}

// ----------------------------------------------------------------------
// Client

/// Cách gọi Alertmanager của một Integration.
#[derive(FromRow, Clone)]
pub struct Target {
    pub id: Uuid,
    pub name: String,
    pub alertmanager_url: Option<String>,
    pub alertmanager_auth: String,
    pub alertmanager_token_key: Option<String>,
    pub static_labels: DbJson<Labels>,
}

pub const SELECT_TARGET: &str = "SELECT id, name, alertmanager_url, alertmanager_auth, alertmanager_token_key, \
     static_labels FROM integrations";

/// Biến môi trường chứa token của khoá.
pub fn token_env(key: &str) -> String {
    format!("Alertmanager__Tokens__{key}")
}

pub fn valid_token_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmSilence {
    pub id: String,
    pub matchers: Vec<SilenceMatcher>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub comment: String,
    pub status: AmStatus,
}

#[derive(Debug, Deserialize)]
pub struct AmStatus {
    pub state: String,
}

pub struct NewSilence<'a> {
    pub matchers: &'a [SilenceMatcher],
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub created_by: &'a str,
    pub comment: &'a str,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
}

impl Client {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?,
        })
    }

    fn request(&self, target: &Target, method: reqwest::Method, path: &str) -> Result<reqwest::RequestBuilder, String> {
        let base = target
            .alertmanager_url
            .as_deref()
            .ok_or_else(|| format!("Integration {} chưa cấu hình Alertmanager URL.", target.name))?;
        let mut request = self.http.request(method, format!("{base}{path}"));
        if target.alertmanager_auth == "bearer" {
            let key = target.alertmanager_token_key.as_deref().unwrap_or_default();
            let token = std::env::var(token_env(key))
                .ok()
                .filter(|t| !t.is_empty())
                .ok_or_else(|| {
                    format!(
                        "Thiếu biến môi trường {} cho Integration {}.",
                        token_env(key),
                        target.name
                    )
                })?;
            request = request.bearer_auth(token);
        }
        Ok(request)
    }

    /// Gửi và đọc JSON; lỗi trả câu ngắn (không kèm header / token).
    async fn send(&self, target: &Target, request: reqwest::RequestBuilder) -> Result<serde_json::Value, String> {
        let response = request
            .send()
            .await
            .map_err(|e| format!("Không gọi được Alertmanager của {}: {}", target.name, e.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail: String = text.trim().chars().take(200).collect();
            return Err(format!(
                "Alertmanager của {} trả {}: {}",
                target.name,
                status.as_u16(),
                detail
            ));
        }
        if text.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&text)
            .map_err(|e| format!("Phản hồi Alertmanager của {} không đọc được: {e}", target.name))
    }

    pub async fn status(&self, target: &Target) -> Result<serde_json::Value, String> {
        let request = self.request(target, reqwest::Method::GET, "/api/v2/status")?;
        self.send(target, request).await
    }

    pub async fn list(&self, target: &Target) -> Result<Vec<AmSilence>, String> {
        let request = self.request(target, reqwest::Method::GET, "/api/v2/silences")?;
        let value = self.send(target, request).await?;
        serde_json::from_value(value).map_err(|e| format!("Danh sách silence của {} không đọc được: {e}", target.name))
    }

    pub async fn create(&self, target: &Target, silence: &NewSilence<'_>) -> Result<String, String> {
        let body = json!({
            "matchers": silence.matchers,
            "startsAt": silence.starts_at,
            "endsAt": silence.ends_at,
            "createdBy": silence.created_by,
            "comment": silence.comment,
        });
        let request = self
            .request(target, reqwest::Method::POST, "/api/v2/silences")?
            .json(&body);
        let value = self.send(target, request).await?;
        value
            .get("silenceID")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("Alertmanager của {} không trả silenceID.", target.name))
    }

    pub async fn expire(&self, target: &Target, silence_id: &str) -> Result<(), String> {
        if !silence_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("Mã silence không hợp lệ.".to_owned());
        }
        let request = self.request(
            target,
            reqwest::Method::DELETE,
            &format!("/api/v2/silence/{silence_id}"),
        )?;
        match self.send(target, request).await {
            Ok(_) => Ok(()),
            // Silence đã hết hạn / không còn: coi như đã gỡ.
            Err(e) if e.contains(" trả 404") => Ok(()),
            Err(e) => Err(e),
        }
    }
}

// ----------------------------------------------------------------------
// Vòng đồng bộ

pub fn spawn(pool: PgPool, client: Client) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = sync_once(&pool, &client).await {
                tracing::error!(error = format!("{error:#}"), "đồng bộ silence lỗi");
            }
            tokio::time::sleep(SYNC_INTERVAL).await;
        }
    });
}

#[derive(FromRow)]
struct PendingExpire {
    integration_id: Uuid,
    silence_id: String,
}

/// Một lượt: gỡ silence của nhóm đã rời Snoozed, đọc lại silence của mọi Integration có URL, nhóm có silence bị gỡ
/// từ ngoài (UI Alertmanager) thì Unsnooze.
pub async fn sync_once(pool: &PgPool, client: &Client) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let mine: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(SYNC_LOCK)
        .fetch_one(&mut *tx)
        .await?;
    if !mine {
        return Ok(());
    }
    let targets: Vec<Target> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_TARGET} WHERE enabled AND alertmanager_url IS NOT NULL ORDER BY name"
    )))
    .fetch_all(&mut *tx)
    .await?;

    // 1. Nhóm đã rời Snoozed (Unsnooze / Resolve, kể cả từ Telegram) mà silence của app còn hiệu lực → gỡ.
    let pending: Vec<PendingExpire> = sqlx::query_as(
        "SELECT s.integration_id, s.silence_id FROM am_silences s JOIN alert_groups g ON g.id = s.alert_group_id \
         WHERE s.state IN ('active', 'pending') AND s.ends_at > now() AND g.status <> 'snoozed'",
    )
    .fetch_all(&mut *tx)
    .await?;
    for p in pending {
        let Some(target) = targets.iter().find(|t| t.id == p.integration_id) else {
            continue;
        };
        match client.expire(target, &p.silence_id).await {
            Ok(()) => {
                sqlx::query(
                    "UPDATE am_silences SET state = 'expired', ends_at = LEAST(ends_at, now()) \
                             WHERE integration_id = $1 AND silence_id = $2",
                )
                .bind(p.integration_id)
                .bind(&p.silence_id)
                .execute(&mut *tx)
                .await?;
                tracing::info!(integration = %target.name, silence = %p.silence_id, "gỡ silence của nhóm đã rời Snoozed");
            }
            Err(error) => tracing::warn!(integration = %target.name, %error, "gỡ silence lỗi, thử lại lượt sau"),
        }
    }

    // 2. Đọc lại silence.
    let mut released: BTreeSet<Uuid> = BTreeSet::new();
    for target in &targets {
        match client.list(target).await {
            Ok(list) => {
                let ids: Vec<String> = list.iter().map(|s| s.id.clone()).collect();
                for s in &list {
                    let before: Option<(String, Option<Uuid>)> = sqlx::query_as(
                        "SELECT state, alert_group_id FROM am_silences WHERE integration_id = $1 AND silence_id = $2",
                    )
                    .bind(target.id)
                    .bind(&s.id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    if let Some((old, Some(group))) = &before
                        && old != "expired"
                        && s.status.state == "expired"
                    {
                        released.insert(*group);
                    }
                    sqlx::query(
                        "INSERT INTO am_silences (integration_id, silence_id, matchers, starts_at, ends_at, state, \
                           created_by, comment, synced_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now()) \
                         ON CONFLICT (integration_id, silence_id) DO UPDATE SET matchers = EXCLUDED.matchers, \
                           starts_at = EXCLUDED.starts_at, ends_at = EXCLUDED.ends_at, state = EXCLUDED.state, \
                           created_by = EXCLUDED.created_by, comment = EXCLUDED.comment, synced_at = now()",
                    )
                    .bind(target.id)
                    .bind(&s.id)
                    .bind(DbJson(&s.matchers))
                    .bind(s.starts_at)
                    .bind(s.ends_at)
                    .bind(&s.status.state)
                    .bind(&s.created_by)
                    .bind(&s.comment)
                    .execute(&mut *tx)
                    .await?;
                }
                // Alertmanager đã dọn silence cũ (quá thời gian lưu): bỏ khỏi bảng.
                sqlx::query("DELETE FROM am_silences WHERE integration_id = $1 AND silence_id <> ALL($2)")
                    .bind(target.id)
                    .bind(&ids)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE integrations SET silence_sync_at = now(), silence_sync_error = NULL WHERE id = $1")
                    .bind(target.id)
                    .execute(&mut *tx)
                    .await?;
            }
            Err(error) => {
                tracing::warn!(integration = %target.name, %error, "đọc silence lỗi");
                sqlx::query("UPDATE integrations SET silence_sync_error = $2 WHERE id = $1")
                    .bind(target.id)
                    .bind(&error)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    tx.commit().await?;

    // 3. Silence của nhóm bị gỡ từ ngoài: nhóm còn Snoozed và không còn silence nào của app → Firing.
    if !released.is_empty() {
        let mut tx = pool.begin().await?;
        groups::lock(&mut tx).await?;
        for group in released {
            release_group(&mut tx, group, None, "silence_expired").await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Nhóm đang Snoozed vì silence của app mà không còn silence nào hiệu lực → Firing (như Unsnooze). Gọi dưới
/// `groups::lock`. Trả `true` nếu đã đổi nhóm.
pub async fn release_group(
    conn: &mut sqlx::PgConnection,
    group: Uuid,
    actor: Option<Uuid>,
    kind: &str,
) -> sqlx::Result<bool> {
    let still: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM am_silences WHERE alert_group_id = $1 AND state IN ('active', 'pending') \
           AND ends_at > now())",
    )
    .bind(group)
    .fetch_one(&mut *conn)
    .await?;
    if still {
        return Ok(false);
    }
    let changed = sqlx::query(
        "UPDATE alert_groups SET status = 'firing', snoozed_until = NULL, owner_id = NULL, updated_at = now() \
         WHERE id = $1 AND status = 'snoozed'",
    )
    .bind(group)
    .execute(&mut *conn)
    .await?
    .rows_affected()
        > 0;
    if changed {
        // Người dùng tự gỡ (như Unsnooze) không cần báo lại vào group; bị gỡ từ ngoài thì báo.
        groups::timeline(conn, group, kind, kind != "unsilenced", actor, json!({})).await?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn matchers_from_group_key_drop_static_and_keep_alertname() {
        let key: BTreeMap<String, String> = [("alertname", "DiskFull"), ("cluster", "vm-99"), ("instance", "a:9100")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let m = build_matchers(&key, &labels(&[("cluster", "vm-99")]), &["DiskFull".to_owned()]).unwrap();
        let shown: Vec<String> = m.iter().map(ToString::to_string).collect();
        assert_eq!(shown, vec!["alertname=\"DiskFull\"", "instance=\"a:9100\""]);
    }

    #[test]
    fn static_label_with_other_value_is_kept() {
        let key: BTreeMap<String, String> = [("cluster".to_owned(), "other".to_owned())].into();
        let m = build_matchers(&key, &labels(&[("cluster", "vm-99")]), &["A".to_owned()]).unwrap();
        assert!(m.contains(&eq("cluster", "other")));
    }

    #[test]
    fn alertname_regex_when_group_has_many_names() {
        let key: BTreeMap<String, String> = [("namespace".to_owned(), "ops".to_owned())].into();
        let names = vec!["B.x".to_owned(), "A".to_owned(), "A".to_owned()];
        let m = build_matchers(&key, &Labels::new(), &names).unwrap();
        let alert = m.iter().find(|m| m.name == "alertname").unwrap();
        assert!(alert.is_regex);
        assert_eq!(alert.value, "A|B\\.x");
        assert!(silence_matches(
            &m,
            &labels(&[("namespace", "ops"), ("alertname", "B.x")])
        ));
        assert!(!silence_matches(
            &m,
            &labels(&[("namespace", "ops"), ("alertname", "Bzx")])
        ));
    }

    #[test]
    fn empty_key_is_rejected() {
        let key: BTreeMap<String, String> = [("cluster".to_owned(), "vm-99".to_owned())].into();
        assert!(build_matchers(&key, &labels(&[("cluster", "vm-99")]), &[]).is_err());
    }

    #[test]
    fn matches_like_alertmanager() {
        let m = vec![
            eq("alertname", "DiskFull"),
            SilenceMatcher {
                name: "instance".to_owned(),
                value: "a.*".to_owned(),
                is_regex: true,
                is_equal: true,
            },
            SilenceMatcher {
                name: "env".to_owned(),
                value: "dev".to_owned(),
                is_regex: false,
                is_equal: false,
            },
        ];
        assert!(silence_matches(
            &m,
            &labels(&[("alertname", "DiskFull"), ("instance", "a1"), ("env", "prod")])
        ));
        // Regex neo hai đầu.
        assert!(!silence_matches(
            &m,
            &labels(&[("alertname", "DiskFull"), ("instance", "ba1")])
        ));
        assert!(!silence_matches(
            &m,
            &labels(&[("alertname", "DiskFull"), ("instance", "a1"), ("env", "dev")])
        ));
        assert!(!silence_matches(&[], &labels(&[("alertname", "x")])));
    }

    #[test]
    fn parse_alertmanager_silence_list() {
        let raw = r#"[{"id":"7c1f","status":{"state":"active"},"updatedAt":"2026-12-21T01:00:00Z",
            "comment":"c","createdBy":"An","startsAt":"2026-12-21T01:00:00Z","endsAt":"2026-12-21T02:00:00Z",
            "matchers":[{"name":"alertname","value":"X","isRegex":false,"isEqual":true}]}]"#;
        let list: Vec<AmSilence> = serde_json::from_str(raw).unwrap();
        assert_eq!(list[0].id, "7c1f");
        assert_eq!(list[0].status.state, "active");
        assert_eq!(list[0].matchers[0], eq("alertname", "X"));
    }

    #[test]
    fn token_key_shape() {
        assert!(valid_token_key("ocp_prod1"));
        assert!(!valid_token_key("a-b"));
        assert!(!valid_token_key(""));
        assert_eq!(token_env("ocp"), "Alertmanager__Tokens__ocp");
    }
}
