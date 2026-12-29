//! Mẫu email riêng của Destination (`config.template`): tiêu đề và nội dung chữ thuần có biến `{{ten_bien}}`.
//! Xem `design/plans/email-template.md`.
//!
//! - Thay biến một lượt: giá trị (đến từ alert) có chứa `{{...}}` không bị thay tiếp.
//! - Bản HTML do app dựng từ chữ thuần, escape toàn bộ; mẫu và alert không chèn được thẻ HTML.
//! - Tiêu đề không bao giờ có ký tự điều khiển (tên alert không chèn được header thư).
use super::send::GroupInfo;
use crate::messenger::render::{escape, local_datetime};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json as DbJson;
use sqlx::PgPool;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const MAX_SUBJECT: usize = 200;
const MAX_BODY: usize = 5000;
/// Số alert liệt kê trong `{{alerts}}`.
const MAX_ALERTS: usize = 20;
/// Số alert đọc để lấy nguồn / cluster / namespace.
const MAX_READ: i64 = 200;
/// Cắt mỗi giá trị lấy từ alert.
const MAX_VALUE: usize = 500;
const EMPTY: &str = "—";

/// Biến dùng được trong mẫu. Danh sách trên web: `frontend/src/sections/destination/email-templates.ts`.
const VARS: [&str; 17] = [
    "number",
    "title",
    "event",
    "severity",
    "status",
    "route",
    "owner",
    "firing_count",
    "integrations",
    "clusters",
    "namespaces",
    "started_at",
    "resolved_at",
    "duration",
    "summary",
    "alerts",
    "url",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub subject: String,
    pub body: String,
}

#[derive(Debug, PartialEq)]
enum Part<'a> {
    Text(&'a str),
    Var(&'a str),
}

/// Tách mẫu thành chữ và biến. Lỗi khi `{{` không đóng hoặc biến không tồn tại.
fn parse(text: &str) -> Result<Vec<Part<'_>>, String> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            parts.push(Part::Text(&rest[..start]));
        }
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| "Có `{{` chưa đóng bằng `}}`.".to_owned())?;
        let name = after[..end].trim();
        if !VARS.contains(&name) {
            return Err(format!("Biến không tồn tại: {{{{{}}}}}.", clip(name, 50)));
        }
        parts.push(Part::Var(name));
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    Ok(parts)
}

impl Template {
    /// Kiểm và chuẩn hoá mẫu Admin gửi lên: bỏ khoảng trắng thừa ở hai đầu, tiêu đề một dòng.
    pub fn checked(subject: &str, body: &str) -> Result<Self, String> {
        let subject = one_line(subject);
        let body = body.replace("\r\n", "\n").trim().to_owned();
        if subject.is_empty() || subject.chars().count() > MAX_SUBJECT {
            return Err(format!("Tiêu đề thư từ 1 đến {MAX_SUBJECT} ký tự."));
        }
        if body.is_empty() || body.chars().count() > MAX_BODY {
            return Err(format!("Nội dung thư từ 1 đến {MAX_BODY} ký tự."));
        }
        parse(&subject).map_err(|e| format!("Tiêu đề thư: {e}"))?;
        parse(&body).map_err(|e| format!("Nội dung thư: {e}"))?;
        Ok(Self { subject, body })
    }

    /// Từ JSON `{ subject, body }`.
    pub fn from_value(raw: &Value) -> Result<Self, String> {
        let template: Template = serde_json::from_value(raw.clone())
            .map_err(|_| "Mẫu thư cần `subject` và `body` dạng chuỗi.".to_owned())?;
        Self::checked(&template.subject, &template.body)
    }

    /// `(tiêu đề, chữ thuần, HTML)`.
    pub fn render(&self, vars: &Vars) -> Result<(String, String, String), String> {
        let subject: String = parse(&self.subject)?.iter().map(|p| vars.text(p)).collect();
        let subject = clip(&one_line(&subject), MAX_SUBJECT);
        let mut text = String::new();
        let mut html = String::new();
        for part in parse(&self.body)? {
            let value = vars.text(&part);
            text.push_str(value);
            match part {
                Part::Var("url") if value != EMPTY => {
                    let url = escape(value);
                    html.push_str(&format!("<a href=\"{url}\">{url}</a>"));
                }
                _ => html.push_str(&escape(value).replace('\n', "<br>\n")),
            }
        }
        text.push('\n');
        Ok((subject, text, format!("<div>{html}</div>")))
    }
}

/// Giá trị của các biến cho một thư.
pub struct Vars(BTreeMap<&'static str, String>);

impl Vars {
    fn text<'a>(&'a self, part: &Part<'a>) -> &'a str {
        match part {
            Part::Text(text) => text,
            Part::Var(name) => self.0.get(name).map_or(EMPTY, String::as_str),
        }
    }
}

/// Phần của nhóm chỉ mẫu riêng cần (thư mặc định không đọc).
pub struct Details {
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    /// Nhóm còn mở: chỉ alert đang firing; đã xử lý: mọi alert. Tối đa `MAX_READ`.
    pub alerts: Vec<AlertInfo>,
    /// Tổng số alert trước khi cắt.
    pub total: usize,
}

#[derive(sqlx::FromRow)]
pub struct AlertInfo {
    alertname: String,
    severity: Option<String>,
    namespace: Option<String>,
    instance: Option<String>,
    labels: DbJson<BTreeMap<String, String>>,
    annotations: DbJson<BTreeMap<String, String>>,
    starts_at: DateTime<Utc>,
    integration: String,
}

/// Đọc chi tiết nhóm. `None`: nhóm không còn.
pub async fn load(pool: &PgPool, group_id: Uuid) -> sqlx::Result<Option<Details>> {
    let times: Option<(DateTime<Utc>, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT created_at, resolved_at FROM alert_groups WHERE id = $1")
            .bind(group_id)
            .fetch_optional(pool)
            .await?;
    let Some((created_at, resolved_at)) = times else {
        return Ok(None);
    };
    const WANTED: &str = "a.alert_group_id = $1 AND (a.status = 'firing' OR NOT EXISTS \
         (SELECT 1 FROM alerts f WHERE f.alert_group_id = $1 AND f.status = 'firing'))";
    // Chỉ ghép với hằng số; giá trị đi qua `bind`.
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM alerts a WHERE {WANTED}"
    )))
    .bind(group_id)
    .fetch_one(pool)
    .await?;
    let alerts: Vec<AlertInfo> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT a.alertname, a.severity, a.namespace, a.instance, a.labels, a.annotations, a.starts_at, \
                i.name AS integration \
         FROM alerts a JOIN integrations i ON i.id = a.integration_id WHERE {WANTED} \
         ORDER BY CASE a.severity WHEN 'critical' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, a.starts_at, a.alertname, a.instance, a.id LIMIT $2"
    )))
    .bind(group_id)
    .bind(MAX_READ)
    .fetch_all(pool)
    .await?;
    Ok(Some(Details {
        created_at,
        resolved_at,
        alerts,
        total: usize::try_from(total).unwrap_or_default(),
    }))
}

fn event_text(event: &str) -> &'static str {
    match event {
        "opened" => "mở",
        "severity_raised" => "tăng mức",
        "resolved" => "đã xử lý",
        _ => "tin thử",
    }
}

fn status_text(status: &str) -> &str {
    match status {
        "firing" => "đang xảy ra",
        "acknowledged" => "đang xử lý",
        "snoozed" => "tạm hoãn",
        "resolved" => "đã xử lý",
        other => other,
    }
}

pub fn vars(group: &GroupInfo, details: &Details, event: &str, url: Option<&str>, now: DateTime<Utc>) -> Vars {
    let filled = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| EMPTY.to_owned(), |s| clip(s, MAX_VALUE))
    };
    let distinct = |pick: fn(&AlertInfo) -> Option<&str>| {
        let values: BTreeSet<&str> = details
            .alerts
            .iter()
            .filter_map(pick)
            .filter(|s| !s.is_empty())
            .collect();
        filled(Some(&values.into_iter().collect::<Vec<_>>().join(", ")))
    };
    let summary = details.alerts.iter().find_map(|a| a.annotations.get("summary"));
    Vars(BTreeMap::from([
        ("number", group.number.to_string()),
        ("title", filled(Some(&group.title))),
        ("event", event_text(event).to_owned()),
        ("severity", group.severity.to_uppercase()),
        ("status", status_text(&group.status).to_owned()),
        ("route", filled(group.route.as_deref())),
        (
            "owner",
            group.owner.clone().unwrap_or_else(|| "chưa ai nhận".to_owned()),
        ),
        ("firing_count", group.firing_count.to_string()),
        ("integrations", distinct(|a| Some(a.integration.as_str()))),
        ("clusters", distinct(cluster)),
        ("namespaces", distinct(|a| a.namespace.as_deref())),
        ("started_at", local_datetime(details.created_at)),
        (
            "resolved_at",
            details.resolved_at.map_or_else(|| EMPTY.to_owned(), local_datetime),
        ),
        (
            "duration",
            duration_text(details.resolved_at.unwrap_or(now) - details.created_at),
        ),
        ("summary", filled(summary.map(String::as_str))),
        ("alerts", alerts_text(details)),
        ("url", url.unwrap_or(EMPTY).to_owned()),
    ]))
}

fn cluster(alert: &AlertInfo) -> Option<&str> {
    let label = |key: &str| alert.labels.get(key).map(String::as_str).filter(|s| !s.is_empty());
    label("ocp_cluster").or_else(|| label("cluster"))
}

/// Khối nhiều dòng, mỗi alert cách nhau một dòng trống. Chỉ các trường đã chọn, không in toàn bộ label.
fn alerts_text(details: &Details) -> String {
    let mut blocks: Vec<String> = details
        .alerts
        .iter()
        .take(MAX_ALERTS)
        .enumerate()
        .map(|(i, a)| {
            let severity = a.severity.as_deref().unwrap_or(EMPTY).to_uppercase();
            let mut lines = vec![format!("{}. {} ({severity})", i + 1, clip(&a.alertname, MAX_VALUE))];
            let mut field = |name: &str, value: Option<&str>| {
                if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
                    lines.push(format!("{name}: {}", clip(value, MAX_VALUE)));
                }
            };
            field("Instance", a.instance.as_deref());
            field("Namespace", a.namespace.as_deref());
            field("Mô tả", a.annotations.get("summary").map(String::as_str));
            field("Bắt đầu", Some(&local_datetime(a.starts_at)));
            lines.join("\n")
        })
        .collect();
    if blocks.is_empty() {
        return EMPTY.to_owned();
    }
    let hidden = details.total.saturating_sub(blocks.len());
    if hidden > 0 {
        blocks.push(format!("... và {hidden} alert khác"));
    }
    blocks.join("\n\n")
}

fn duration_text(d: Duration) -> String {
    let minutes = d.num_minutes();
    let (days, hours, mins) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let parts: Vec<String> = [(days, "ngày"), (hours, "giờ"), (mins, "phút")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect();
    if parts.is_empty() {
        "dưới 1 phút".to_owned()
    } else {
        parts.join(" ")
    }
}

/// Gộp mọi khoảng trắng và ký tự điều khiển thành một dấu cách.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Dữ liệu mẫu cho xem trước và gửi thử.
pub fn sample(event: &str, now: DateTime<Utc>) -> (GroupInfo, Details) {
    let resolved = event == "resolved";
    let created_at = now - Duration::minutes(135);
    let alert = |instance: &str, minutes: i64| AlertInfo {
        alertname: "DiskFull".to_owned(),
        severity: Some("critical".to_owned()),
        namespace: Some("payment".to_owned()),
        instance: Some(instance.to_owned()),
        labels: DbJson(BTreeMap::from([("cluster".to_owned(), "ocp-prod".to_owned())])),
        annotations: DbJson(BTreeMap::from([(
            "summary".to_owned(),
            "Ổ đĩa /data đã dùng 95%".to_owned(),
        )])),
        starts_at: created_at + Duration::minutes(minutes),
        integration: "ocp-prod".to_owned(),
    };
    let alerts = vec![alert("db-01:9100", 0), alert("db-02:9100", 4)];
    let group = GroupInfo {
        id: Uuid::nil(),
        number: 128,
        title: "DiskFull".to_owned(),
        status: if resolved { "resolved" } else { "firing" }.to_owned(),
        severity: "critical".to_owned(),
        firing_count: if resolved { 0 } else { 2 },
        route: Some("Production".to_owned()),
        owner: resolved.then(|| "Nguyễn Văn A".to_owned()),
    };
    let details = Details {
        created_at,
        resolved_at: resolved.then_some(now),
        total: alerts.len(),
        alerts,
    };
    (group, details)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn render(subject: &str, body: &str, group: &GroupInfo, details: &Details) -> (String, String, String) {
        let vars = vars(group, details, "opened", Some("https://aa.example/x?a=1&b=2"), now());
        Template::checked(subject, body).unwrap().render(&vars).unwrap()
    }

    #[test]
    fn rejects_bad_templates() {
        let err = |s: &str, b: &str| Template::checked(s, b).unwrap_err();
        assert!(err("{{sverity}}", "x").contains("Biến không tồn tại: {{sverity}}"));
        assert!(err("ok", "a {{title").contains("chưa đóng"));
        assert!(err("ok", "{{}}").contains("Biến không tồn tại"));
        assert!(err("  ", "x").contains("Tiêu đề"));
        assert!(err("x", " \n ").contains("Nội dung"));
        assert!(err(&"a".repeat(201), "x").contains("Tiêu đề"));
        assert!(err("x", &"a".repeat(5001)).contains("Nội dung"));
        assert!(Template::from_value(&serde_json::json!({ "subject": "x" })).is_err());
        assert!(Template::from_value(&serde_json::json!({ "subject": 1, "body": "x" })).is_err());
    }

    #[test]
    fn every_variable_has_a_value() {
        let (g, d) = sample("resolved", now());
        let vars = vars(&g, &d, "resolved", Some("u"), now());
        for name in VARS {
            assert!(vars.0.get(name).is_some_and(|v| v != EMPTY), "{name}");
        }
        assert_eq!(vars.0.len(), VARS.len());
    }

    #[test]
    fn renders_sample() {
        let (g, d) = sample("opened", now());
        let (subject, text, html) = render(
            "[{{severity}}] #{{ number }} {{title}} - {{event}}",
            "{{clusters}} {{namespaces}}\n{{alerts}}\n{{duration}} {{resolved_at}}\n{{url}}",
            &g,
            &d,
        );
        assert_eq!(subject, "[CRITICAL] #128 DiskFull - mở");
        assert!(text.starts_with("ocp-prod payment\n1. DiskFull (CRITICAL)\nInstance: db-01:9100\n"));
        assert!(text.contains("2 giờ 15 phút —\n"));
        assert!(html.contains("<a href=\"https://aa.example/x?a=1&amp;b=2\">"));
        assert!(html.contains("<br>"));
    }

    #[test]
    fn values_cannot_inject_html_headers_or_variables() {
        let (mut g, mut d) = sample("opened", now());
        g.title = "A\r\nBcc: x@evil.example <script> {{owner}}".to_owned();
        d.alerts[0]
            .annotations
            .insert("summary".to_owned(), "<img src=x>".to_owned());
        let (subject, text, html) = render("{{title}}", "<b>{{title}}</b> {{summary}}", &g, &d);
        assert_eq!(subject, "A Bcc: x@evil.example <script> {{owner}}");
        assert!(text.contains("{{owner}}"));
        assert!(!html.contains("<script>") && !html.contains("<img") && !html.contains("<b>"));
    }

    #[test]
    fn long_subject_and_many_alerts_are_cut() {
        let (mut g, mut d) = sample("opened", now());
        g.title = "đ".repeat(400);
        let one = || sample("opened", now()).1.alerts.remove(0);
        d.alerts = (0..25).map(|_| one()).collect();
        d.total = 300;
        let (subject, text, _) = render("{{title}}", "{{alerts}}", &g, &d);
        assert_eq!(subject.chars().count(), MAX_SUBJECT);
        assert!(text.contains("20. DiskFull") && !text.contains("21. DiskFull"));
        assert!(text.contains("... và 280 alert khác"));
    }

    #[test]
    fn missing_values_show_dash() {
        let (mut g, mut d) = sample("opened", now());
        g.route = None;
        d.alerts.clear();
        d.total = 0;
        let vars = vars(&g, &d, "opened", None, now());
        let t = Template::checked("x", "{{route}}|{{clusters}}|{{summary}}|{{alerts}}|{{url}}").unwrap();
        let (_, text, html) = t.render(&vars).unwrap();
        assert_eq!(text, "—|—|—|—|—\n");
        assert!(!html.contains("<a "));
    }

    #[test]
    fn duration_reads_naturally() {
        assert_eq!(duration_text(Duration::seconds(20)), "dưới 1 phút");
        assert_eq!(duration_text(Duration::minutes(1500)), "1 ngày 1 giờ");
    }
}
