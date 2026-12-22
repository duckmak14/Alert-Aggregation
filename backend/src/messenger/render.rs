//! Dựng nội dung tin Telegram (HTML) từ trạng thái Alert Group. Hàm thuần, không đụng DB / mạng.
use chrono::{DateTime, FixedOffset, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Telegram giới hạn 4096 ký tự; chừa chỗ cho phần cuối tin.
const MAX_LEN: usize = 3800;
/// Số alert hiện khối đầy đủ; alert sau đó mỗi cái một dòng (tối đa `MAX_ALERT_LINES`).
const MAX_FULL_ALERTS: usize = 3;
const MAX_ALERT_LINES: usize = 10;
const MAX_SUMMARY: usize = 300;
const MAX_DESCRIPTION: usize = 300;
const MAX_ACTION: usize = 200;
pub(super) const SEPARATOR: &str = "━━━━━━━━━━━━━━━━━━━━";
/// Quá chừng này sự kiện loud dồn lại thì gộp thành một reply.
pub const MAX_SEPARATE_REPLIES: usize = 5;
const MAX_SUMMARY_LINES: usize = 20;

pub struct GroupView {
    pub number: i64,
    pub title: String,
    pub status: String,
    pub severity: String,
    pub resolved_by: Option<String>,
    pub snoozed_until: Option<DateTime<Utc>>,
    pub firing_count: i32,
    pub route_name: Option<String>,
    pub owner_name: Option<String>,
    /// Người bấm Resolve gần nhất (timeline `resolved`), có thể khác Owner.
    pub resolver_name: Option<String>,
    /// Người đang trực theo lịch của Route (L2). Chỉ hiện khi nhóm chưa resolve.
    pub oncall_name: Option<String>,
    /// Số Incident (L3) nhóm đang thuộc: thêm "Thuộc INC-N" vào dòng trạng thái.
    pub incident_number: Option<i64>,
}

pub struct AlertView {
    pub alertname: String,
    /// `firing` / `resolved`.
    pub status: String,
    pub labels: BTreeMap<String, String>,
    pub annotations: BTreeMap<String, String>,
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
pub(super) fn local_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&vn()).format("%d/%m %H:%M").to_string()
}

/// Giờ Việt Nam đầy đủ, dạng `2026-12-15 10:04:05 (GMT+7)`.
pub(crate) fn local_datetime(t: DateTime<Utc>) -> String {
    format!("{} (GMT+7)", t.with_timezone(&vn()).format("%Y-%m-%d %H:%M:%S"))
}

fn vn() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("offset hợp lệ")
}

/// Cắt chuỗi tối đa `max` ký tự (thêm "…"), rồi escape.
pub(super) fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return escape(text);
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}…", escape(cut.trim_end()))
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
                match &g.resolver_name {
                    Some(name) => format!("Đã resolve bởi {}", escape(name)),
                    None => "Đã resolve bởi người dùng".to_owned(),
                }
            } else {
                "Đã resolve (hệ thống)".to_owned()
            }
        }
        _ => "🔴 Đang firing".to_owned(),
    };
    let mut line = match &g.route_name {
        Some(route) => format!("{status} · Route: {}", escape(route)),
        None => status,
    };
    if g.status != "resolved"
        && let Some(name) = &g.oncall_name
    {
        line.push_str(&format!(" · Trực: {}", escape(name)));
    }
    if let Some(number) = g.incident_number {
        line.push_str(&format!(" · Thuộc INC-{number}"));
    }
    line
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
    let label = |key: &str| a.labels.get(key).filter(|v| !v.is_empty());
    let parts: Vec<String> = SHOWN_LABELS
        .iter()
        .filter_map(|(key, name)| {
            // Cluster: OpenShift gắn `ocp_cluster`; Static label của Integration (gợi ý trên web) là `cluster`.
            let value = match *key {
                "ocp_cluster" => label("ocp_cluster").or_else(|| label("cluster")),
                _ => label(key),
            };
            value.map(|v| format!("{name}: <code>{}</code>", clip(v, 120)))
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
pub fn render_root(g: &GroupView, alerts: &[AlertView]) -> String {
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

    // Chừa chỗ cho dòng "… và N alert khác".
    let mut used: usize = lines.iter().map(|l| l.len() + 1).sum::<usize>() + 60;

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
        "escalation" => escalation_line(&e.detail),
        "escalation_exhausted" => format!(
            "🚨 Escalation <b>{}</b> đã báo hết các bước, nhóm vẫn chưa ai nhận",
            escape(&text("policy"))
        ),
        "silenced" => {
            let until = e
                .detail
                .get("until")
                .and_then(Value::as_str)
                .and_then(|t| t.parse::<DateTime<Utc>>().ok())
                .map(local_time)
                .unwrap_or_else(|| "?".to_owned());
            let count = e.detail.get("silences").and_then(Value::as_array).map_or(0, Vec::len);
            format!("🔕 Đã silence trên Alertmanager ({count}) đến {until}")
        }
        "silence_expired" => "🔔 Silence trên Alertmanager đã bị gỡ, nhóm firing lại".to_owned(),
        "severity_raised" => format!(
            "⬆️ Mức độ tăng: {} → <b>{}</b>",
            escape(&text("from").to_uppercase()),
            escape(&text("to").to_uppercase())
        ),
        other => format!("• {}", escape(other)),
    }
}

/// Người cần báo ở một bước escalation: mention (đã liên kết Telegram) hoặc tên dạng chữ.
pub(super) fn mention(detail: &Value) -> Option<String> {
    let name = escape(detail.get("userName").and_then(Value::as_str)?);
    Some(match detail.get("telegramUserId").and_then(Value::as_i64) {
        Some(id) => format!("<a href=\"tg://user?id={id}\">{name}</a>"),
        None => format!("<b>{name}</b>"),
    })
}

/// "🔔 Escalation bước 2/3 (lượt 1/2): báo @An — lịch Ops".
fn escalation_line(detail: &Value) -> String {
    let int = |key: &str| detail.get(key).and_then(Value::as_i64).unwrap_or(0);
    let mut head = format!("🔔 Escalation bước {}/{}", int("step"), int("steps"));
    if int("rounds") > 1 {
        head.push_str(&format!(" (lượt {}/{})", int("round"), int("rounds")));
    }
    let schedule = detail
        .get("scheduleName")
        .and_then(Value::as_str)
        .map(|s| format!(" — lịch {}", escape(s)))
        .unwrap_or_default();
    match (detail.get("reason").and_then(Value::as_str), mention(detail)) {
        (Some("no_oncall"), _) | (_, None) => format!("{head}: không có ai đang trực{schedule}"),
        (Some("disabled"), Some(who)) => format!("{head}: {who} đã bị khoá, không báo được{schedule}"),
        (_, Some(who)) => format!("{head}: báo {who}{schedule}"),
    }
}

/// Nhóm cần báo riêng cho một người (tin riêng từ bot).
pub struct DirectView {
    pub number: i64,
    pub title: String,
    pub severity: String,
    pub firing_count: i32,
    pub route_name: Option<String>,
    pub destination_name: Option<String>,
}

/// Tin riêng của một bước escalation. `detail`: nội dung timeline `escalation`.
pub fn render_direct(g: &DirectView, detail: &Value) -> String {
    let int = |key: &str| detail.get(key).and_then(Value::as_i64).unwrap_or(0);
    let mut lines = vec![
        format!("🔔 <b>Cần xử lý</b> — nhóm #{}", g.number),
        format!("<b>{}</b>", clip(&g.title, MAX_SUMMARY)),
        format!(
            "Mức độ: <b>{}</b> · {} alert đang firing",
            escape(&g.severity.to_uppercase()),
            g.firing_count
        ),
    ];
    if let Some(route) = &g.route_name {
        lines.push(format!("Route: {}", escape(route)));
    }
    let policy = detail.get("policy").and_then(Value::as_str).unwrap_or("?");
    lines.push(format!(
        "Escalation {}: bước {}/{}",
        escape(policy),
        int("step"),
        int("steps")
    ));
    lines.push(match &g.destination_name {
        Some(d) => format!("Ack trong group <b>{}</b> hoặc trên web.", escape(d)),
        None => "Ack trên web.".to_owned(),
    });
    lines.join("\n")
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

/// Cơn bão (tin tóm tắt) cần dựng.
pub struct StormView {
    pub destination_name: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// Một nhóm trong bão.
pub struct StormGroupView {
    pub number: i64,
    pub title: String,
    pub status: String,
    pub severity: String,
    pub firing_count: i32,
    pub snoozed_until: Option<DateTime<Utc>>,
    pub owner_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Số dòng nhóm tối đa trong tin tóm tắt bão; còn lại "… và N nhóm khác".
pub const MAX_STORM_LINES: usize = 20;

/// Giờ Việt Nam, dạng `HH:mm`.
fn local_clock(t: DateTime<Utc>) -> String {
    t.with_timezone(&vn()).format("%H:%M").to_string()
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "critical" => 0,
        "warning" => 1,
        "info" => 2,
        _ => 1,
    }
}

fn severity_icon(severity: &str) -> &'static str {
    match severity {
        "critical" => "🔥",
        "warning" => "⚠️",
        "info" => "ℹ️",
        _ => "🚨",
    }
}

fn storm_line(g: &StormGroupView) -> String {
    let title: String = g.title.chars().take(80).collect();
    let state = match g.status.as_str() {
        "acknowledged" => match &g.owner_name {
            Some(owner) => format!("ack bởi {}", escape(owner)),
            None => "đã ack".to_owned(),
        },
        "snoozed" => match g.snoozed_until {
            Some(t) => format!("snooze đến {}", local_clock(t)),
            None => "snooze không hạn".to_owned(),
        },
        "resolved" => "đã resolve".to_owned(),
        _ => format!("firing {}", g.firing_count.max(0)),
    };
    let icon = if g.status == "resolved" {
        "✅"
    } else {
        severity_icon(&g.severity)
    };
    format!("{icon} <b>#{}</b> {} · {state}", g.number, escape(&title))
}

/// Tin tóm tắt bão: tiêu đề theo giai đoạn (đang bão / đã qua / xử lý xong), số nhóm, rồi tối đa `MAX_STORM_LINES` nhóm:
/// nhóm đang mở trước (critical → warning → info, mới trước), sau đó nhóm đã resolve (mới trước).
pub fn render_storm(s: &StormView, groups: &[StormGroupView]) -> String {
    let open: Vec<&StormGroupView> = groups.iter().filter(|g| g.status != "resolved").collect();
    let resolved = groups.len() - open.len();
    let name = escape(&s.destination_name.chars().take(100).collect::<String>());
    let header = match s.ended_at {
        None => format!("🌪 <b>BÃO CẢNH BÁO</b> · {name}"),
        Some(end) => {
            let span = format!("{}–{}", local_clock(s.started_at), local_clock(end));
            if open.is_empty() {
                format!("✅ <b>BÃO ĐÃ XỬ LÝ XONG</b> · {name} · {span}")
            } else {
                format!("🌪 <b>BÃO ĐÃ QUA</b> · {name} · {span}")
            }
        }
    };
    let mut by_severity: Vec<String> = Vec::new();
    for (sev, icon) in [("critical", "🔥"), ("warning", "⚠️"), ("info", "ℹ️")] {
        let n = open
            .iter()
            .filter(|g| severity_rank(&g.severity) == severity_rank(sev))
            .count();
        if n > 0 {
            by_severity.push(format!("{icon} {n}"));
        }
    }
    let mut summary = format!(
        "Từ {} · <b>{}</b> nhóm · đang mở <b>{}</b>",
        local_time(s.started_at),
        groups.len(),
        open.len()
    );
    if !by_severity.is_empty() {
        summary.push_str(&format!(" ({})", by_severity.join(" · ")));
    }
    if resolved > 0 {
        summary.push_str(&format!(" · đã resolve {resolved}"));
    }

    let mut sorted: Vec<&StormGroupView> = groups.iter().collect();
    sorted.sort_by(|a, b| {
        let key = |g: &StormGroupView| {
            (
                g.status == "resolved",
                if g.status == "resolved" {
                    0
                } else {
                    severity_rank(&g.severity)
                },
            )
        };
        key(a)
            .cmp(&key(b))
            .then(b.created_at.cmp(&a.created_at))
            .then(b.number.cmp(&a.number))
    });

    let mut lines = vec![header, summary, SEPARATOR.to_owned()];
    // Chừa chỗ cho hai dòng cuối.
    let mut used: usize = lines.iter().map(|l| l.len() + 1).sum::<usize>() + 160;
    let mut shown = 0;
    for g in sorted.iter().take(MAX_STORM_LINES) {
        let line = storm_line(g);
        if used + line.len() + 1 > MAX_LEN {
            break;
        }
        used += line.len() + 1;
        lines.push(line);
        shown += 1;
    }
    if groups.len() > shown {
        lines.push(format!("… và {} nhóm khác", groups.len() - shown));
    }
    lines.push("Các nhóm trong bão không có tin riêng: xem và thao tác trên web.".to_owned());
    lines.join("\n")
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
            number: 42,
            title: "KubePodCrashLooping".to_owned(),
            status: status.to_owned(),
            severity: "critical".to_owned(),
            resolved_by: None,
            snoozed_until: None,
            firing_count: 2,
            route_name: Some("ocp-prod".to_owned()),
            owner_name: None,
            resolver_name: None,
            oncall_name: None,
            incident_number: None,
        }
    }

    #[test]
    fn status_line_shows_oncall_only_while_open() {
        let mut g = group("firing");
        g.oncall_name = Some("Nguyễn <A>".to_owned());
        assert_eq!(
            status_line(&g),
            "🔴 Đang firing · Route: ocp-prod · Trực: Nguyễn &lt;A&gt;"
        );
        g.status = "resolved".to_owned();
        assert!(!status_line(&g).contains("Trực"));
    }

    #[test]
    fn status_line_shows_incident() {
        let mut g = group("acknowledged");
        g.incident_number = Some(12);
        assert_eq!(status_line(&g), "🟡 Đã ack · Route: ocp-prod · Thuộc INC-12");
    }

    fn alert(name: &str, pairs: &[(&str, &str)]) -> AlertView {
        AlertView {
            alertname: name.to_owned(),
            status: "firing".to_owned(),
            labels: pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            annotations: BTreeMap::new(),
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
        let text = render_root(&g, &[a]);
        assert!(text.contains("#42 &lt;b&gt;x&lt;/b&gt; &amp; &quot;y&quot;"));
        assert!(text.contains("<code>A&lt;1&gt;</code>"));
        assert!(text.contains("Pod: <code>p&amp;q</code>"));
        assert!(text.contains("💡 p&amp;q &lt;script&gt;"));
        assert!(!text.contains("<b>x</b>"));
    }

    #[test]
    fn root_follows_ops_template() {
        let a = annotated(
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
        let text = render_root(&group("firing"), &[a]);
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
        // Không có link: các ứng dụng đều ở mạng nội bộ, mở từ Telegram không được.
        assert!(!text.contains("href") && !text.contains("wiki/rb"));
        assert!(text.ends_with("(GMT+7)</code>"));
    }

    #[test]
    fn root_severity_and_status_variants() {
        let mut g = group("acknowledged");
        g.severity = "warning".to_owned();
        g.owner_name = Some("Nguyễn A".to_owned());
        assert!(render_root(&g, &[])
            .starts_with("⚠️ <b>WARNING</b> · <b>#42 KubePodCrashLooping</b>\n🟡 Đã ack bởi Nguyễn A"));
        g.severity = "info".to_owned();
        g.status = "snoozed".to_owned();
        let text = render_root(&g, &[]);
        assert!(text.starts_with("ℹ️ <b>INFO</b>") && text.contains("💤 Snooze không hạn"));
        g.snoozed_until = Some("2026-12-14T03:00:00Z".parse().unwrap());
        assert!(render_root(&g, &[]).contains("Snooze đến 14/12 10:00"));
        g.severity = "page".to_owned();
        g.status = "firing".to_owned();
        assert!(render_root(&g, &[]).starts_with("🚨 <b>PAGE</b>"));
    }

    #[test]
    fn root_resolved_shows_recovery_times_only() {
        let mut g = group("resolved");
        let mut a = annotated("A", &[("summary", "s"), ("description", "chi tiết dài")]);
        a.status = "resolved".to_owned();
        a.ends_at = Some("2026-12-15T04:00:00Z".parse().unwrap());
        let text = render_root(&g, &[a]);
        assert!(text.starts_with("✅ <b>RESOLVED</b> · <b>#42 KubePodCrashLooping</b>\nĐã resolve (hệ thống) · Route"));
        assert!(text.contains("<b>Total:</b> <code>1</code>"));
        assert!(text.contains("✅ <code>A</code>"));
        assert!(text.contains("💡 s") && !text.contains("chi tiết dài"));
        assert!(
            text.contains("🕒 <code>2026-12-15 10:04:05 (GMT+7)</code> → 🏁 <code>2026-12-15 11:00:00 (GMT+7)</code>")
        );
        g.resolved_by = Some("user".to_owned());
        assert!(render_root(&g, &[]).contains("Đã resolve bởi người dùng"));
        // Người resolve là người bấm Resolve, không phải Owner (người đã ack).
        g.owner_name = Some("Nguyễn A".to_owned());
        g.resolver_name = Some("Trần B".to_owned());
        let text = render_root(&g, &[]);
        assert!(text.contains("Đã resolve bởi Trần B") && !text.contains("Nguyễn A"));
    }

    #[test]
    fn root_cluster_from_ocp_cluster_or_cluster() {
        let g = group("firing");
        let a = alert("A", &[("cluster", "vm-prod"), ("namespace", "prod")]);
        assert!(render_root(&g, &[a]).contains("🏷 Cluster: <code>vm-prod</code> · Namespace: <code>prod</code>"));
        // Có cả hai: ưu tiên `ocp_cluster` của OpenShift.
        let b = alert("B", &[("cluster", "static"), ("ocp_cluster", "ocp-prod")]);
        let text = render_root(&g, &[b]);
        assert!(text.contains("Cluster: <code>ocp-prod</code>") && !text.contains("static"));
    }

    #[test]
    fn root_full_blocks_then_compact_lines() {
        let alerts: Vec<AlertView> = (0..20)
            .map(|i| annotated(&format!("A{i}"), &[("summary", "s")]))
            .collect();
        let text = render_root(&group("firing"), &alerts);
        assert_eq!(text.matches("💡 s").count(), MAX_FULL_ALERTS);
        assert_eq!(text.matches("• ").count(), MAX_ALERT_LINES);
        assert!(text.contains("… và 7 alert khác"));
        assert!(text.contains("<b>Alert:</b> <code>KubePodCrashLooping</code>"));
    }

    #[test]
    fn root_clips_long_annotations() {
        let long = "x".repeat(2000);
        let text = render_root(&group("firing"), &[annotated("A", &[("description", &long)])]);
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
        let text = render_root(&group("firing"), &alerts);
        assert!(text.chars().count() <= 4096, "{}", text.chars().count());
        assert!(text.contains("alert khác"));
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

    fn storm_group(number: i64, status: &str, severity: &str, minute: u32) -> StormGroupView {
        StormGroupView {
            number,
            title: format!("Alert{number}"),
            status: status.to_owned(),
            severity: severity.to_owned(),
            firing_count: 1,
            snoozed_until: None,
            owner_name: None,
            created_at: format!("2026-12-15T07:{minute:02}:00Z").parse().unwrap(),
        }
    }

    fn storm(ended: bool) -> StormView {
        StormView {
            destination_name: "ops <chat>".to_owned(),
            started_at: "2026-12-15T07:02:00Z".parse().unwrap(),
            ended_at: ended.then(|| "2026-12-15T07:31:00Z".parse().unwrap()),
        }
    }

    #[test]
    fn storm_orders_open_by_severity_then_newest_and_resolved_last() {
        let groups = vec![
            storm_group(1, "firing", "warning", 1),
            storm_group(2, "resolved", "critical", 2),
            storm_group(3, "firing", "critical", 3),
            storm_group(4, "acknowledged", "critical", 5),
            storm_group(5, "firing", "info", 6),
        ];
        let text = render_storm(&storm(false), &groups);
        let order: Vec<usize> = ["#4</b>", "#3</b>", "#1</b>", "#5</b>", "#2</b>"]
            .iter()
            .map(|n| text.find(n).unwrap_or_else(|| panic!("thiếu {n}")))
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "thứ tự sai:\n{text}");
        assert!(text.starts_with("🌪 <b>BÃO CẢNH BÁO</b> · ops &lt;chat&gt;"));
        assert!(text.contains("<b>5</b> nhóm · đang mở <b>4</b> (🔥 2 · ⚠️ 1 · ℹ️ 1) · đã resolve 1"));
        assert!(text.contains("Từ 15/12 14:02"));
        assert!(text.contains("✅ <b>#2</b> Alert2 · đã resolve"));
        assert!(text.contains("🔥 <b>#4</b> Alert4 · đã ack"));
    }

    #[test]
    fn storm_headers_by_phase() {
        let open = vec![storm_group(1, "firing", "critical", 1)];
        let done = vec![storm_group(1, "resolved", "critical", 1)];
        assert!(render_storm(&storm(true), &open).starts_with("🌪 <b>BÃO ĐÃ QUA</b> · ops &lt;chat&gt; · 14:02–14:31"));
        assert!(render_storm(&storm(true), &done).starts_with("✅ <b>BÃO ĐÃ XỬ LÝ XONG</b>"));
        // Chưa hết bão thì dù mọi nhóm đã resolve vẫn là "đang bão".
        assert!(render_storm(&storm(false), &done).starts_with("🌪 <b>BÃO CẢNH BÁO</b>"));
    }

    #[test]
    fn storm_caps_lines_and_length() {
        let many: Vec<StormGroupView> = (1..=45)
            .map(|n| storm_group(n, "firing", "critical", (n % 60) as u32))
            .collect();
        let text = render_storm(&storm(false), &many);
        assert_eq!(text.matches("🔥 <b>#").count(), MAX_STORM_LINES);
        assert!(text.contains("… và 25 nhóm khác"));

        let mut long = storm_group(1, "firing", "critical", 1);
        long.title = "x".repeat(5000);
        let big: Vec<StormGroupView> = (0..20)
            .map(|n| StormGroupView {
                number: n,
                ..storm_group(n, "firing", "critical", 1)
            })
            .collect();
        let mut with_long = big;
        with_long.push(long);
        let text = render_storm(&storm(false), &with_long);
        assert!(
            text.chars().count() <= 4096 && text.len() <= MAX_LEN + 200,
            "quá dài: {}",
            text.len()
        );
    }

    #[test]
    fn replies_for_escalation() {
        let step = json!({ "policy": "P", "step": 2, "steps": 3, "round": 1, "rounds": 2, "scheduleName": "Ops <1>",
            "userName": "An & Bình", "telegramUserId": 42, "reason": null });
        let line = entry_line(&entry(1, "escalation", step));
        assert_eq!(
            line,
            "🔔 Escalation bước 2/3 (lượt 1/2): báo <a href=\"tg://user?id=42\">An &amp; Bình</a> — lịch Ops &lt;1&gt;"
        );

        let plain = json!({ "policy": "P", "step": 1, "steps": 1, "round": 1, "rounds": 1, "userName": "An",
            "telegramUserId": null, "reason": null });
        assert_eq!(
            entry_line(&entry(2, "escalation", plain)),
            "🔔 Escalation bước 1/1: báo <b>An</b>"
        );

        let nobody = json!({ "policy": "P", "step": 1, "steps": 2, "round": 1, "rounds": 1, "scheduleName": "Ops",
            "userName": null, "reason": "no_oncall" });
        assert_eq!(
            entry_line(&entry(3, "escalation", nobody)),
            "🔔 Escalation bước 1/2: không có ai đang trực — lịch Ops"
        );

        let locked = json!({ "policy": "P", "step": 1, "steps": 1, "round": 1, "rounds": 1, "userName": "An",
            "reason": "disabled" });
        assert!(entry_line(&entry(4, "escalation", locked)).contains("<b>An</b> đã bị khoá"));

        let done = entry_line(&entry(5, "escalation_exhausted", json!({ "policy": "P" })));
        assert!(done.contains("đã báo hết các bước"));
    }

    #[test]
    fn replies_for_silence() {
        let silenced = json!({ "until": "2026-12-21T03:00:00Z", "silences": [{}, {}] });
        assert_eq!(
            entry_line(&entry(1, "silenced", silenced)),
            "🔕 Đã silence trên Alertmanager (2) đến 21/12 10:00"
        );
        assert!(entry_line(&entry(2, "silence_expired", json!({}))).contains("đã bị gỡ"));
    }

    #[test]
    fn direct_message_content() {
        let view = DirectView {
            number: 12,
            title: "Disk <full>".to_owned(),
            severity: "critical".to_owned(),
            firing_count: 3,
            route_name: Some("Ops".to_owned()),
            destination_name: Some("Group A".to_owned()),
        };
        let text = render_direct(&view, &json!({ "policy": "P1", "step": 2, "steps": 3 }));
        assert!(text.starts_with("🔔 <b>Cần xử lý</b> — nhóm #12"));
        assert!(text.contains("<b>Disk &lt;full&gt;</b>"));
        assert!(text.contains("<b>CRITICAL</b> · 3 alert đang firing"));
        assert!(text.contains("Escalation P1: bước 2/3"));
        assert!(text.contains("Ack trong group <b>Group A</b>"));
        let none = DirectView {
            destination_name: None,
            route_name: None,
            ..view
        };
        assert!(render_direct(&none, &json!({})).ends_with("Ack trên web."));
    }
}
