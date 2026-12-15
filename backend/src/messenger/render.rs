//! Dựng nội dung tin Telegram (HTML) từ trạng thái Alert Group. Hàm thuần, không đụng DB / mạng.
use chrono::{DateTime, FixedOffset, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Telegram giới hạn 4096 ký tự; chừa chỗ cho phần cuối tin.
const MAX_LEN: usize = 3800;
/// Số alert hiện khối đầy đủ; alert sau đó mỗi cái một dòng (tối đa `MAX_ALERT_LINES`).
const MAX_FULL_ALERTS: usize = 3;
const MAX_ALERT_LINES: usize = 10;
const MAX_SUMMARY: usize = 300;
const MAX_DESCRIPTION: usize = 300;
const MAX_ACTION: usize = 200;
const SEPARATOR: &str = "━━━━━━━━━━━━━━━━━━━━";
/// Quá chừng này sự kiện loud dồn lại thì gộp thành một reply.
pub const MAX_SEPARATE_REPLIES: usize = 5;
const MAX_SUMMARY_LINES: usize = 20;

pub struct GroupView {
    pub id: Uuid,
    pub number: i64,
    pub title: String,
    pub status: String,
    pub severity: String,
    pub resolved_by: Option<String>,
    pub snoozed_until: Option<DateTime<Utc>>,
    pub firing_count: i32,
    pub route_name: Option<String>,
    pub owner_name: Option<String>,
}

pub struct AlertView {
    pub alertname: String,
    /// `firing` / `resolved`.
    pub status: String,
    pub labels: BTreeMap<String, String>,
    pub annotations: BTreeMap<String, String>,
    pub generator_url: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

pub struct EntryView {
    pub id: i64,
    pub kind: String,
    pub detail: Value,
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Giờ Việt Nam (UTC+7), dạng `dd/MM HH:mm`.
fn local_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&vn()).format("%d/%m %H:%M").to_string()
}

/// Giờ Việt Nam đầy đủ, dạng `2026-12-15 10:04:05 (GMT+7)`.
fn local_datetime(t: DateTime<Utc>) -> String {
    format!("{} (GMT+7)", t.with_timezone(&vn()).format("%Y-%m-%d %H:%M:%S"))
}

fn vn() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset hợp lệ")
}

/// Cắt chuỗi tối đa `max` ký tự (thêm "…"), rồi escape.
fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return escape(text);
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}…", escape(cut.trim_end()))
}

/// Chỉ giữ link http(s): Telegram trả 400 cho link hỏng, làm tin bị chặn.
fn safe_url(url: &str) -> Option<String> {
    let url = url.trim();
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 1000
        && !url.chars().any(char::is_whitespace);
    ok.then(|| escape(url))
}

/// Dòng đầu: mức độ (theo template của đội vận hành) + số và tiêu đề nhóm.
fn header_line(g: &GroupView) -> String {
    let title: String = g.title.chars().take(200).collect();
    let level = if g.status == "resolved" {
        "✅ <b>RESOLVED</b>".to_owned()
    } else {
        match g.severity.as_str() {
            "critical" => "🔥 <b>CRITICAL</b>".to_owned(),
            "warning" => "⚠️ <b>WARNING</b>".to_owned(),
            "info" => "ℹ️ <b>INFO</b>".to_owned(),
            other => format!("🚨 <b>{}</b>", escape(&other.to_uppercase())),
        }
    };
    format!("{level} · <b>#{} {}</b>", g.number, escape(&title))
}

fn status_line(g: &GroupView) -> String {
    let status = match g.status.as_str() {
        "acknowledged" => match &g.owner_name {
            Some(owner) => format!("🟡 Đã ack bởi {}", escape(owner)),
            None => "🟡 Đã ack".to_owned(),
        },
        "snoozed" => match g.snoozed_until {
            Some(t) => format!("💤 Snooze đến {}", local_time(t)),
            None => "💤 Snooze không hạn".to_owned(),
        },
        "resolved" => {
            if g.resolved_by.as_deref() == Some("user") {
                match &g.owner_name {
                    Some(owner) => format!("Đã resolve bởi {}", escape(owner)),
                    None => "Đã resolve bởi người dùng".to_owned(),
                }
            } else {
                "Đã resolve (hệ thống)".to_owned()
            }
        }
        _ => "🔴 Đang firing".to_owned(),
    };
    match &g.route_name {
        Some(route) => format!("{status} · Route: {}", escape(route)),
        None => status,
    }
}

/// Các label hiện trong khối alert, theo thứ tự của template (gộp một dòng cho gọn).
const SHOWN_LABELS: [(&str, &str); 10] = [
    ("ocp_cluster", "Cluster"),
    ("namespace", "Namespace"),
    ("pod", "Pod"),
    ("instance", "Instance"),
    ("node", "Node"),
    ("job", "Job"),
    ("service", "Service"),
    ("path", "Path"),
    ("category", "Category"),
    ("priority", "Priority"),
];

fn labels_line(a: &AlertView) -> Option<String> {
    let parts: Vec<String> = SHOWN_LABELS
        .iter()
        .filter_map(|(key, name)| {
            a.labels
                .get(*key)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{name}: <code>{}</code>", clip(v, 120)))
        })
        .collect();
    (!parts.is_empty()).then(|| format!("🏷 {}", parts.join(" · ")))
}

fn annotation<'a>(a: &'a AlertView, key: &str) -> Option<&'a str> {
    a.annotations.get(key).map(|v| v.trim()).filter(|v| !v.is_empty())
}

/// Khối đầy đủ của một alert (rút gọn từ template: bỏ Impact, Quick checks, Escalation — xem trên web).
fn alert_block(a: &AlertView) -> String {
    let mut lines = vec![SEPARATOR.to_owned()];
    if a.status == "resolved" {
        lines.push(format!("✅ <code>{}</code>", escape(&a.alertname)));
    } else {
        lines.push(format!("<code>{}</code>", escape(&a.alertname)));
    }
    lines.extend(labels_line(a));
    if let Some(owner) = annotation(a, "owner") {
        lines.push(format!("👥 Owner: <code>{}</code>", clip(owner, 100)));
    }
    if let Some(summary) = annotation(a, "summary") {
        lines.push(format!("💡 {}", clip(summary, MAX_SUMMARY)));
    }
    if a.status != "resolved" {
        if let Some(description) = annotation(a, "description") {
            lines.push(format!("📝 {}", clip(description, MAX_DESCRIPTION)));
        }
        if let Some(action) = annotation(a, "action") {
            lines.push(format!("🛠 {}", clip(action, MAX_ACTION)));
        }
    }
    let mut time = format!("🕒 <code>{}</code>", local_datetime(a.starts_at));
    if a.status == "resolved"
        && let Some(end) = a.ends_at
    {
        time.push_str(&format!(" → 🏁 <code>{}</code>", local_datetime(end)));
    }
    lines.push(time);
    let links: Vec<String> = [
        ("📊", "Dashboard", annotation(a, "dashboard_url")),
        ("📖", "Runbook", annotation(a, "runbook_url")),
        ("🔗", "Alert", a.generator_url.as_deref()),
    ]
    .into_iter()
    .filter_map(|(icon, label, url)| {
        url.and_then(safe_url)
            .map(|u| format!("{icon} <a href=\"{u}\">{label}</a>"))
    })
    .collect();
    if !links.is_empty() {
        lines.push(links.join(" · "));
    }
    lines.join("\n")
}

/// Một dòng ngắn cho alert không đủ chỗ hiện khối đầy đủ.
fn alert_line(a: &AlertView) -> String {
    let mut line = format!("• <code>{}</code>", escape(&a.alertname));
    for (key, _) in SHOWN_LABELS
        .iter()
        .filter(|(k, _)| ["namespace", "pod", "instance"].contains(k))
    {
        if let Some(value) = a.labels.get(*key).filter(|v| !v.is_empty()) {
            line.push_str(&format!(" {key}={}", clip(value, 80)));
        }
    }
    line
}

/// Tin gốc của một Alert Group, bố cục theo template Telegram của đội vận hành (đã rút gọn).
/// `alerts`: alert đang firing; nhóm đã resolve thì là các alert của lần firing cuối.
pub fn render_root(g: &GroupView, alerts: &[AlertView], public_url: Option<&str>) -> String {
    let mut lines = vec![header_line(g), status_line(g)];
    let mut names: Vec<&str> = alerts.iter().map(|a| a.alertname.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let alertname = match names.as_slice() {
        [one] => escape(one),
        _ => escape(&g.title.chars().take(200).collect::<String>()),
    };
    let total = if g.status == "resolved" {
        alerts.len()
    } else {
        g.firing_count.max(0) as usize
    };
    lines.push(format!(
        "<b>Alert:</b> <code>{alertname}</code> · <b>Total:</b> <code>{total}</code>"
    ));

    let footer = public_url.map(|url| {
        format!(
            "🔎 <a href=\"{}/dashboard/alerts/{}/\">Xem chi tiết</a>",
            escape(url),
            g.id
        )
    });
    // Chừa chỗ cho chân tin và dòng "… và N alert khác".
    let reserve = footer.as_ref().map_or(0, |f| f.len() + 1) + 60;
    let mut used: usize = lines.iter().map(|l| l.len() + 1).sum::<usize>() + reserve;

    let mut shown = 0;
    for a in alerts.iter().take(MAX_FULL_ALERTS) {
        let block = alert_block(a);
        if used + block.len() + 1 > MAX_LEN {
            break;
        }
        used += block.len() + 1;
        lines.push(block);
        shown += 1;
    }
    let mut compact = false;
    for a in alerts.iter().skip(shown).take(MAX_ALERT_LINES) {
        let line = alert_line(a);
        let extra = if compact { 0 } else { SEPARATOR.len() + 1 };
        if used + extra + line.len() + 1 > MAX_LEN {
            break;
        }
        if !compact {
            lines.push(SEPARATOR.to_owned());
            compact = true;
        }
        used += extra + line.len() + 1;
        lines.push(line);
        shown += 1;
    }
    if alerts.len() > shown {
        lines.push(format!("… và {} alert khác", alerts.len() - shown));
    }
    if let Some(footer) = footer {
        lines.push(String::new());
        lines.push(footer);
    }
    lines.join("\n")
}

fn entry_line(e: &EntryView) -> String {
    let text = |key: &str| e.detail.get(key).and_then(Value::as_str).unwrap_or("?").to_owned();
    match e.kind.as_str() {
        "created" => "🆕 Nhóm mới".to_owned(),
        "reopened" => format!("🔁 Mở lại: <code>{}</code> firing lại", escape(&text("alertname"))),
        "resolved" if e.detail.get("by").and_then(Value::as_str) == Some("user") => {
            "✅ Đã resolve bởi người dùng".to_owned()
        }
        "resolved" => "✅ Đã resolve (hệ thống)".to_owned(),
        "snooze_ended" => "⏰ Hết snooze, nhóm firing lại".to_owned(),
        "ack_timeout" => format!(
            "⌛ Quá {} phút sau khi ack chưa xong, nhóm firing lại",
            e.detail.get("minutes").and_then(Value::as_i64).unwrap_or(0)
        ),
        "reminder" => format!(
            "🔔 Nhắc lại ({}/{}): nhóm vẫn firing, chưa ai nhận",
            e.detail.get("count").and_then(Value::as_i64).unwrap_or(0),
            e.detail.get("max").and_then(Value::as_i64).unwrap_or(0)
        ),
        "severity_raised" => format!(
            "⬆️ Mức độ tăng: {} → <b>{}</b>",
            escape(&text("from").to_uppercase()),
            escape(&text("to").to_uppercase())
        ),
        other => format!("• {}", escape(other)),
    }
}

/// Reply cho các sự kiện loud chưa gửi: mỗi sự kiện một reply, quá `MAX_SEPARATE_REPLIES` thì gộp làm một.
/// Trả về (nội dung, id sự kiện cuối cùng mà reply đó phủ).
pub fn render_replies(entries: &[EntryView]) -> Vec<(String, i64)> {
    let Some(last) = entries.last() else {
        return Vec::new();
    };
    if entries.len() <= MAX_SEPARATE_REPLIES {
        return entries.iter().map(|e| (entry_line(e), e.id)).collect();
    }
    let mut lines = vec![format!("<b>{} sự kiện:</b>", entries.len())];
    let skipped = entries.len().saturating_sub(MAX_SUMMARY_LINES);
    if skipped > 0 {
        lines.push(format!("… {skipped} sự kiện cũ hơn"));
    }
    lines.extend(entries.iter().skip(skipped).map(entry_line));
    vec![(lines.join("\n"), last.id)]
}

/// Hash nội dung tin gốc: trùng với lần gửi trước thì không cần sửa tin.
pub fn content_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Việc cần làm với Telegram cho một nhóm, theo thứ tự.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// `up_to`: sự kiện loud cuối cùng đã có trước tin gốc — tin gốc thể hiện trạng thái hiện tại nên không reply chúng.
    SendRoot {
        up_to: Option<i64>,
    },
    EditRoot,
    Reply {
        text: String,
        up_to: i64,
    },
}

pub fn plan(has_root: bool, new_hash: &str, sent_hash: Option<&str>, replies: Vec<(String, i64)>) -> Vec<Action> {
    if !has_root {
        let up_to = replies.last().map(|(_, id)| *id);
        return vec![Action::SendRoot { up_to }];
    }
    let mut actions = Vec::new();
    if sent_hash != Some(new_hash) {
        actions.push(Action::EditRoot);
    }
    actions.extend(replies.into_iter().map(|(text, up_to)| Action::Reply { text, up_to }));
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn group(status: &str) -> GroupView {
        GroupView {
            id: Uuid::nil(),
            number: 42,
            title: "KubePodCrashLooping".to_owned(),
            status: status.to_owned(),
            severity: "critical".to_owned(),
            resolved_by: None,
            snoozed_until: None,
            firing_count: 2,
            route_name: Some("ocp-prod".to_owned()),
            owner_name: None,
        }
    }

    fn alert(name: &str, pairs: &[(&str, &str)]) -> AlertView {
        AlertView {
            alertname: name.to_owned(),
            status: "firing".to_owned(),
            labels: pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            annotations: BTreeMap::new(),
            generator_url: None,
            starts_at: "2026-12-15T03:04:05Z".parse().unwrap(),
            ends_at: None,
        }
    }

    fn annotated(name: &str, notes: &[(&str, &str)]) -> AlertView {
        let mut a = alert(name, &[("namespace", "prod"), ("pod", "api-1")]);
        a.annotations = notes.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        a
    }

    fn entry(id: i64, kind: &str, detail: Value) -> EntryView {
        EntryView {
            id,
            kind: kind.to_owned(),
            detail,
        }
    }

    #[test]
    fn escapes_html_in_values() {
        let mut g = group("firing");
        g.title = "<b>x</b> & \"y\"".to_owned();
        let mut a = annotated("A<1>", &[("summary", "p&q <script>")]);
        a.labels.insert("pod".to_owned(), "p&q".to_owned());
        let text = render_root(&g, &[a], None);
        assert!(text.contains("#42 &lt;b&gt;x&lt;/b&gt; &amp; &quot;y&quot;"));
        assert!(text.contains("<code>A&lt;1&gt;</code>"));
        assert!(text.contains("Pod: <code>p&amp;q</code>"));
        assert!(text.contains("💡 p&amp;q &lt;script&gt;"));
        assert!(!text.contains("<b>x</b>"));
    }

    #[test]
    fn root_follows_ops_template() {
        let mut a = annotated(
            "KubePodCrashLooping",
            &[
                ("summary", "Pod restart liên tục"),
                ("description", "Pod api-1 restart 5 lần"),
                ("action", "Xem log"),
                ("impact", "API chậm"),
                ("command", "oc logs api-1"),
                ("owner", "team-a"),
                ("runbook_url", "https://wiki/rb"),
                ("dashboard_url", "javascript:alert(1)"),
            ],
        );
        a.generator_url = Some("http://prom/graph?g0.expr=up".to_owned());
        let text = render_root(&group("firing"), &[a], Some("https://alert.local"));
        assert!(
            text.starts_with("🔥 <b>CRITICAL</b> · <b>#42 KubePodCrashLooping</b>\n🔴 Đang firing · Route: ocp-prod")
        );
        assert!(text.contains("<b>Alert:</b> <code>KubePodCrashLooping</code> · <b>Total:</b> <code>2</code>"));
        assert!(text.contains("🏷 Namespace: <code>prod</code> · Pod: <code>api-1</code>"));
        assert!(text.contains("👥 Owner: <code>team-a</code>"));
        assert!(text.contains("💡 Pod restart liên tục\n📝 Pod api-1 restart 5 lần\n🛠 Xem log"));
        // Giờ Việt Nam.
        assert!(text.contains("🕒 <code>2026-12-15 10:04:05 (GMT+7)</code>"));
        // Phần rút gọn: không có Impact, Quick checks.
        assert!(!text.contains("API chậm") && !text.contains("oc logs"));
        // Link lạ bị bỏ, link http(s) giữ.
        assert!(text.contains(
            "📖 <a href=\"https://wiki/rb\">Runbook</a> · 🔗 <a href=\"http://prom/graph?g0.expr=up\">Alert</a>"
        ));
        assert!(!text.contains("javascript:") && !text.contains("Dashboard"));
        assert!(text.ends_with("/\">Xem chi tiết</a>"));
    }

    #[test]
    fn root_severity_and_status_variants() {
        let mut g = group("acknowledged");
        g.severity = "warning".to_owned();
        g.owner_name = Some("Nguyễn A".to_owned());
        assert!(render_root(&g, &[], None)
            .starts_with("⚠️ <b>WARNING</b> · <b>#42 KubePodCrashLooping</b>\n🟡 Đã ack bởi Nguyễn A"));
        g.severity = "info".to_owned();
        g.status = "snoozed".to_owned();
        let text = render_root(&g, &[], None);
        assert!(text.starts_with("ℹ️ <b>INFO</b>") && text.contains("💤 Snooze không hạn"));
        g.snoozed_until = Some("2026-12-14T03:00:00Z".parse().unwrap());
        assert!(render_root(&g, &[], None).contains("Snooze đến 14/12 10:00"));
        g.severity = "page".to_owned();
        g.status = "firing".to_owned();
        assert!(render_root(&g, &[], None).starts_with("🚨 <b>PAGE</b>"));
    }

    #[test]
    fn root_resolved_shows_recovery_times_only() {
        let mut g = group("resolved");
        let mut a = annotated("A", &[("summary", "s"), ("description", "chi tiết dài")]);
        a.status = "resolved".to_owned();
        a.ends_at = Some("2026-12-15T04:00:00Z".parse().unwrap());
        let text = render_root(&g, &[a], None);
        assert!(text.starts_with("✅ <b>RESOLVED</b> · <b>#42 KubePodCrashLooping</b>\nĐã resolve (hệ thống) · Route"));
        assert!(text.contains("<b>Total:</b> <code>1</code>"));
        assert!(text.contains("✅ <code>A</code>"));
        assert!(text.contains("💡 s") && !text.contains("chi tiết dài"));
        assert!(
            text.contains("🕒 <code>2026-12-15 10:04:05 (GMT+7)</code> → 🏁 <code>2026-12-15 11:00:00 (GMT+7)</code>")
        );
        g.resolved_by = Some("user".to_owned());
        assert!(render_root(&g, &[], None).contains("Đã resolve bởi người dùng"));
    }

    #[test]
    fn root_without_public_url_has_no_link() {
        assert!(!render_root(&group("firing"), &[], None).contains("href"));
    }

    #[test]
    fn root_full_blocks_then_compact_lines() {
        let alerts: Vec<AlertView> = (0..20)
            .map(|i| annotated(&format!("A{i}"), &[("summary", "s")]))
            .collect();
        let text = render_root(&group("firing"), &alerts, None);
        assert_eq!(text.matches("💡 s").count(), MAX_FULL_ALERTS);
        assert_eq!(text.matches("• ").count(), MAX_ALERT_LINES);
        assert!(text.contains("… và 7 alert khác"));
        assert!(text.contains("<b>Alert:</b> <code>KubePodCrashLooping</code>"));
    }

    #[test]
    fn root_clips_long_annotations() {
        let long = "x".repeat(2000);
        let text = render_root(&group("firing"), &[annotated("A", &[("description", &long)])], None);
        assert!(text.contains(&format!("📝 {}…", "x".repeat(MAX_DESCRIPTION))));
        assert!(!text.contains(&"x".repeat(MAX_DESCRIPTION + 1)));
    }

    #[test]
    fn root_stays_under_telegram_limit() {
        let long = "<&>".repeat(1000);
        let notes = [
            ("summary", long.as_str()),
            ("description", long.as_str()),
            ("action", long.as_str()),
        ];
        let alerts: Vec<AlertView> = (0..30)
            .map(|_| {
                let mut a = annotated("A", &notes);
                a.labels.insert("instance".to_owned(), long.clone());
                a
            })
            .collect();
        let text = render_root(&group("firing"), &alerts, Some("https://alert.local"));
        assert!(text.chars().count() <= 4096, "{}", text.chars().count());
        assert!(text.contains("alert khác"));
        assert!(text.contains("Xem chi tiết"));
    }

    #[test]
    fn replies_one_per_event_up_to_limit() {
        let entries: Vec<EntryView> = (1..=5).map(|i| entry(i, "snooze_ended", json!({}))).collect();
        let replies = render_replies(&entries);
        assert_eq!(replies.len(), 5);
        assert_eq!(replies[4].1, 5);
    }

    #[test]
    fn replies_merge_when_too_many() {
        let entries: Vec<EntryView> = (1..=25)
            .map(|i| entry(i, "severity_raised", json!({ "from": "warning", "to": "critical" })))
            .collect();
        let replies = render_replies(&entries);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].1, 25);
        assert!(replies[0].0.starts_with("<b>25 sự kiện:</b>\n… 5 sự kiện cũ hơn"));
        assert!(replies[0].0.contains("WARNING → <b>CRITICAL</b>"));
    }

    #[test]
    fn replies_for_act_events() {
        let entries = vec![
            entry(1, "ack_timeout", json!({ "minutes": 30 })),
            entry(2, "reminder", json!({ "count": 2, "max": 3, "minutes": 15 })),
        ];
        let replies = render_replies(&entries);
        assert_eq!(replies[0].0, "⌛ Quá 30 phút sau khi ack chưa xong, nhóm firing lại");
        assert_eq!(replies[1].0, "🔔 Nhắc lại (2/3): nhóm vẫn firing, chưa ai nhận");
    }

    #[test]
    fn replies_empty() {
        assert!(render_replies(&[]).is_empty());
    }

    #[test]
    fn plan_actions() {
        let r = vec![("x".to_owned(), 7)];
        assert_eq!(plan(false, "h", None, vec![]), vec![Action::SendRoot { up_to: None }]);
        // Tin gốc mới đã thể hiện trạng thái hiện tại: không reply các sự kiện trước nó (vd. severity_raised
        // ghi cùng transaction tạo nhóm), chỉ đưa con trỏ tới sự kiện cuối.
        assert_eq!(
            plan(false, "h", None, vec![("a".to_owned(), 3), ("b".to_owned(), 5)]),
            vec![Action::SendRoot { up_to: Some(5) }]
        );
        assert_eq!(plan(true, "h", Some("h"), vec![]), vec![]);
        assert_eq!(
            plan(true, "h2", Some("h"), r),
            vec![
                Action::EditRoot,
                Action::Reply {
                    text: "x".to_owned(),
                    up_to: 7
                }
            ]
        );
    }
}
