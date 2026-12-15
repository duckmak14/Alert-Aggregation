//! Dựng nội dung tin Telegram (HTML) từ trạng thái Alert Group. Hàm thuần, không đụng DB / mạng.
use chrono::{DateTime, FixedOffset, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Telegram giới hạn 4096 ký tự; chừa chỗ cho phần cuối tin.
const MAX_LEN: usize = 3800;
const MAX_ALERT_LINES: usize = 5;
/// Quá chừng này sự kiện loud dồn lại thì gộp thành một reply.
pub const MAX_SEPARATE_REPLIES: usize = 5;
const MAX_SUMMARY_LINES: usize = 20;
/// Label hiện cạnh tên alert, theo thứ tự.
const SHOWN_LABELS: [&str; 4] = ["namespace", "pod", "instance", "job"];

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
    pub labels: BTreeMap<String, String>,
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
    let vn = FixedOffset::east_opt(7 * 3600).expect("offset hợp lệ");
    t.with_timezone(&vn).format("%d/%m %H:%M").to_string()
}

fn status_line(g: &GroupView) -> String {
    let (emoji, text) = match g.status.as_str() {
        "acknowledged" => (
            "🟡",
            match &g.owner_name {
                Some(owner) => format!("Đã ack bởi {}", escape(owner)),
                None => "Đã ack".to_owned(),
            },
        ),
        "snoozed" => (
            "💤",
            match g.snoozed_until {
                Some(t) => format!("Snooze đến {}", local_time(t)),
                None => "Snooze không hạn".to_owned(),
            },
        ),
        "resolved" => (
            "✅",
            if g.resolved_by.as_deref() == Some("user") {
                match &g.owner_name {
                    Some(owner) => format!("Đã resolve bởi {}", escape(owner)),
                    None => "Đã resolve bởi người dùng".to_owned(),
                }
            } else {
                "Đã resolve (hệ thống)".to_owned()
            },
        ),
        _ => ("🔴", "Đang firing".to_owned()),
    };
    format!("{emoji} <b>{}</b> · {text}", escape(&g.severity.to_uppercase()))
}

fn alert_line(a: &AlertView) -> String {
    let mut line = format!("• <code>{}</code>", escape(&a.alertname));
    for key in SHOWN_LABELS {
        if let Some(value) = a.labels.get(key).filter(|v| !v.is_empty()) {
            line.push_str(&format!(" {key}={}", escape(value)));
        }
    }
    line
}

/// Tin gốc của một Alert Group. `alerts` là các alert đang firing.
pub fn render_root(g: &GroupView, alerts: &[AlertView], public_url: Option<&str>) -> String {
    let title: String = g.title.chars().take(256).collect();
    let mut lines = vec![status_line(g), format!("<b>#{} {}</b>", g.number, escape(&title))];

    let mut meta = Vec::new();
    if let Some(route) = &g.route_name {
        meta.push(format!("Route: {}", escape(route)));
    }
    meta.push(format!("{} alert đang firing", g.firing_count));
    if g.status != "acknowledged"
        && g.status != "resolved"
        && let Some(owner) = &g.owner_name
    {
        meta.push(format!("Owner: {}", escape(owner)));
    }
    lines.push(meta.join(" · "));

    let footer = public_url.map(|url| {
        format!(
            "<a href=\"{}/dashboard/alerts/{}/\">Xem chi tiết</a>",
            escape(url),
            g.id
        )
    });
    let footer_len = footer.as_ref().map_or(0, |f| f.len() + 1);

    let mut used: usize = lines.iter().map(|l| l.len() + 1).sum::<usize>() + footer_len;
    let mut shown = 0;
    for a in alerts.iter().take(MAX_ALERT_LINES) {
        let line = alert_line(a);
        if used + line.len() + 1 + 40 > MAX_LEN {
            break;
        }
        used += line.len() + 1;
        lines.push(line);
        shown += 1;
    }
    if alerts.len() > shown {
        lines.push(format!("… và {} alert khác", alerts.len() - shown));
    }
    if let Some(footer) = footer {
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
            labels: pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        }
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
        let text = render_root(&g, &[alert("A<1>", &[("pod", "p&q")])], None);
        assert!(text.contains("#42 &lt;b&gt;x&lt;/b&gt; &amp; &quot;y&quot;"));
        assert!(text.contains("<code>A&lt;1&gt;</code> pod=p&amp;q"));
        assert!(!text.contains("<b>x</b>"));
    }

    #[test]
    fn root_shows_status_route_and_link() {
        let mut g = group("acknowledged");
        g.owner_name = Some("Nguyễn A".to_owned());
        let text = render_root(&g, &[], Some("https://alert.local"));
        assert!(text.starts_with("🟡 <b>CRITICAL</b> · Đã ack bởi Nguyễn A"));
        assert!(text.contains("Route: ocp-prod · 2 alert đang firing"));
        assert!(!text.contains("Owner:"));
        assert!(text.ends_with(
            "<a href=\"https://alert.local/dashboard/alerts/00000000-0000-0000-0000-000000000000/\">Xem chi tiết</a>"
        ));
    }

    #[test]
    fn root_without_public_url_has_no_link() {
        assert!(!render_root(&group("firing"), &[], None).contains("href"));
    }

    #[test]
    fn root_status_variants() {
        let mut g = group("resolved");
        assert!(render_root(&g, &[], None).starts_with("✅ <b>CRITICAL</b> · Đã resolve (hệ thống)"));
        g.resolved_by = Some("user".to_owned());
        assert!(render_root(&g, &[], None).contains("Đã resolve bởi người dùng"));
        let mut g = group("snoozed");
        assert!(render_root(&g, &[], None).contains("💤 <b>CRITICAL</b> · Snooze không hạn"));
        g.snoozed_until = Some("2026-12-14T03:00:00Z".parse().unwrap());
        assert!(render_root(&g, &[], None).contains("Snooze đến 14/12 10:00"));
    }

    #[test]
    fn root_caps_alert_lines() {
        let alerts: Vec<AlertView> = (0..8).map(|i| alert(&format!("A{i}"), &[])).collect();
        let text = render_root(&group("firing"), &alerts, None);
        assert_eq!(text.matches("• ").count(), 5);
        assert!(text.contains("… và 3 alert khác"));
    }

    #[test]
    fn root_stays_under_telegram_limit() {
        let long = "x".repeat(3000);
        let alerts: Vec<AlertView> = (0..5).map(|_| alert("A", &[("pod", &long)])).collect();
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
