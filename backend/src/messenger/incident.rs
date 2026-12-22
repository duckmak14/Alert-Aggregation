//! Dựng tin Telegram của Incident (L3): tin gốc thể hiện trạng thái hiện tại, reply cho sự kiện loud. Hàm thuần.
use super::render::{clip, escape, local_time, mention, EntryView, MAX_SEPARATE_REPLIES};
use chrono::{DateTime, Utc};
use serde_json::Value;

/// Số nhóm liệt kê trên tin gốc; còn lại "+N".
const MAX_GROUPS: usize = 10;
const MAX_SUMMARY: usize = 500;
const MAX_UPDATE: usize = 1500;
const MAX_SUMMARY_LINES: usize = 20;
/// Số người hỗ trợ liệt kê trên tin gốc; còn lại "+N".
const MAX_RESPONDERS: usize = 10;

pub struct IncidentView {
    pub number: i64,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub summary: String,
    pub commander_name: Option<String>,
    pub declared_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    /// Người hỗ trợ: (tên, đã tham gia).
    pub responders: Vec<(String, bool)>,
}

pub struct IncidentGroupView {
    pub number: i64,
    pub status: String,
}

pub fn status_text(status: &str) -> &'static str {
    match status {
        "investigating" => "Đang điều tra",
        "identified" => "Đã xác định nguyên nhân",
        "monitoring" => "Đang theo dõi",
        "resolved" => "Đã xử lý",
        _ => "?",
    }
}

/// "40 phút", "1 giờ 20 phút", "2 ngày 3 giờ".
pub fn human_duration(from: DateTime<Utc>, to: DateTime<Utc>) -> String {
    let minutes = (to - from).num_minutes().max(0);
    let (days, hours, mins) = (minutes / 1440, minutes % 1440 / 60, minutes % 60);
    match (days, hours, mins) {
        (0, 0, m) => format!("{m} phút"),
        (0, h, 0) => format!("{h} giờ"),
        (0, h, m) => format!("{h} giờ {m} phút"),
        (d, 0, _) => format!("{d} ngày"),
        (d, h, _) => format!("{d} ngày {h} giờ"),
    }
}

fn sev(severity: &str) -> String {
    escape(&severity.to_uppercase())
}

/// Tin gốc. Không có thời lượng "đến bây giờ" để nội dung chỉ đổi khi Incident đổi.
pub fn render_root(i: &IncidentView, groups: &[IncidentGroupView]) -> String {
    let head = match (i.status.as_str(), i.resolved_at) {
        ("resolved", Some(at)) => format!(
            "✅ <b>INC-{} · {} · Đã xử lý sau {}</b>",
            i.number,
            sev(&i.severity),
            human_duration(i.declared_at, at)
        ),
        (status, _) => format!(
            "🚨 <b>INC-{} · {} · {}</b>",
            i.number,
            sev(&i.severity),
            status_text(status)
        ),
    };
    let mut lines = vec![head, format!("<b>{}</b>", clip(&i.title, 200))];
    lines.push(match &i.commander_name {
        Some(name) => format!("🎖 Chỉ huy: {}", escape(name)),
        None => "🎖 Chỉ huy: chưa có".to_owned(),
    });
    if !groups.is_empty() {
        let mut numbers: Vec<String> = groups
            .iter()
            .take(MAX_GROUPS)
            .map(|g| format!("#{}", g.number))
            .collect();
        if groups.len() > MAX_GROUPS {
            numbers.push(format!("+{}", groups.len() - MAX_GROUPS));
        }
        let firing = groups.iter().filter(|g| g.status == "firing").count();
        let open = groups.iter().filter(|g| g.status != "resolved").count();
        let state = if firing > 0 {
            format!(" ({firing} firing)")
        } else if open == 0 {
            " (đã resolve hết)".to_owned()
        } else {
            String::new()
        };
        lines.push(format!("🔗 Nhóm: {}{state}", numbers.join(", ")));
    }
    if !i.responders.is_empty() {
        let mut names: Vec<String> = i
            .responders
            .iter()
            .take(MAX_RESPONDERS)
            .map(|(name, joined)| {
                if *joined {
                    format!("{} ✓", escape(name))
                } else {
                    escape(name)
                }
            })
            .collect();
        if i.responders.len() > MAX_RESPONDERS {
            names.push(format!("+{}", i.responders.len() - MAX_RESPONDERS));
        }
        lines.push(format!("👥 Hỗ trợ: {}", names.join(", ")));
    }
    if !i.summary.trim().is_empty() {
        lines.push(format!("📝 {}", clip(&i.summary, MAX_SUMMARY)));
    }
    lines.push(format!("🕒 Khai báo {}", local_time(i.declared_at)));
    lines.join("\n")
}

/// Một dòng reply cho sự kiện loud.
pub fn entry_line(e: &EntryView) -> String {
    let text = |key: &str| e.detail.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    match e.kind.as_str() {
        "declared" => format!("🚨 Khai báo Incident, mức {}", sev(&text("severity"))),
        "status_changed" => format!(
            "📌 {} → <b>{}</b>",
            status_text(&text("from")),
            status_text(&text("to"))
        ),
        "severity_changed" => {
            let arrow = if text("to") < text("from") { "⬆️" } else { "⬇️" };
            format!("{arrow} Mức: {} → <b>{}</b>", sev(&text("from")), sev(&text("to")))
        }
        "commander_changed" => match mention(&e.detail) {
            Some(who) => format!("🎖 Chỉ huy mới: {who}"),
            None => "🎖 Bỏ người chỉ huy".to_owned(),
        },
        "update" => {
            let status = match e.detail.get("to").and_then(Value::as_str) {
                Some(to) => format!(" · <b>{}</b>", status_text(to)),
                None => String::new(),
            };
            format!("📣 <b>Cập nhật</b>{status}\n{}", clip(&text("text"), MAX_UPDATE))
        }
        "responder_added" => {
            let who = mention(&e.detail).unwrap_or_else(|| "?".to_owned());
            match e.detail.get("scheduleName").and_then(Value::as_str) {
                Some(schedule) => format!("🙋 Mời hỗ trợ: {who} (đang trực lịch {})", escape(schedule)),
                None => format!("🙋 Mời hỗ trợ: {who}"),
            }
        }
        "postmortem_published" => {
            let summary = text("summary");
            let summary = if summary.trim().is_empty() {
                String::new()
            } else {
                format!("\n{}", clip(&summary, MAX_UPDATE))
            };
            format!("📝 <b>Đã công bố postmortem</b>{summary}\nXem đầy đủ trên web, mục Postmortem của Incident.")
        }
        "group_attached" => format!(
            "🔗 Gắn nhóm <b>#{}</b> {}",
            e.detail.get("number").and_then(Value::as_i64).unwrap_or(0),
            clip(&text("title"), 120)
        ),
        other => format!("• {}", escape(other)),
    }
}

pub struct ResponderDirectView {
    pub number: i64,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub commander_name: Option<String>,
    pub destination_name: Option<String>,
}

/// Tin riêng mời người hỗ trợ. `detail`: sự kiện `responder_added`.
pub fn render_responder_direct(i: &ResponderDirectView, detail: &Value) -> String {
    let mut lines = vec![
        format!(
            "🙋 <b>Mời hỗ trợ INC-{} · {} · {}</b>",
            i.number,
            sev(&i.severity),
            status_text(&i.status)
        ),
        format!("<b>{}</b>", clip(&i.title, 200)),
    ];
    if let Some(name) = &i.commander_name {
        lines.push(format!("🎖 Chỉ huy: {}", escape(name)));
    }
    if let Some(schedule) = detail.get("scheduleName").and_then(Value::as_str) {
        lines.push(format!("Bạn đang trực lịch {}.", escape(schedule)));
    }
    lines.push(match &i.destination_name {
        Some(d) => format!("Theo dõi trong group <b>{}</b> hoặc trên web.", escape(d)),
        None => "Theo dõi trên web.".to_owned(),
    });
    lines.join("\n")
}

/// Như `render::render_replies`, với dòng của Incident.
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, h, m, 0).unwrap()
    }

    fn incident(status: &str) -> IncidentView {
        IncidentView {
            number: 12,
            title: "DB <prod> chậm".to_owned(),
            severity: "sev2".to_owned(),
            status: status.to_owned(),
            summary: "Thanh toán lỗi 30%".to_owned(),
            commander_name: Some("An".to_owned()),
            declared_at: at(7, 5),
            resolved_at: (status == "resolved").then(|| at(8, 25)),
            responders: Vec::new(),
        }
    }

    fn groups() -> Vec<IncidentGroupView> {
        vec![
            IncidentGroupView {
                number: 31,
                status: "firing".to_owned(),
            },
            IncidentGroupView {
                number: 33,
                status: "acknowledged".to_owned(),
            },
        ]
    }

    #[test]
    fn root_shows_state_commander_groups_and_summary() {
        assert_eq!(
            render_root(&incident("investigating"), &groups()),
            "🚨 <b>INC-12 · SEV2 · Đang điều tra</b>\n<b>DB &lt;prod&gt; chậm</b>\n🎖 Chỉ huy: An\n\
             🔗 Nhóm: #31, #33 (1 firing)\n📝 Thanh toán lỗi 30%\n🕒 Khai báo 22/12 14:05"
        );
    }

    #[test]
    fn resolved_root_shows_duration() {
        let text = render_root(&incident("resolved"), &[]);
        assert!(
            text.starts_with("✅ <b>INC-12 · SEV2 · Đã xử lý sau 1 giờ 20 phút</b>"),
            "{text}"
        );
        assert!(!text.contains("Nhóm:"));
    }

    #[test]
    fn many_groups_are_cut() {
        let many: Vec<IncidentGroupView> = (1..=12)
            .map(|n| IncidentGroupView {
                number: n,
                status: "resolved".to_owned(),
            })
            .collect();
        let text = render_root(&incident("monitoring"), &many);
        assert!(
            text.contains("🔗 Nhóm: #1, #2, #3, #4, #5, #6, #7, #8, #9, #10, +2 (đã resolve hết)"),
            "{text}"
        );
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(human_duration(at(1, 0), at(1, 40)), "40 phút");
        assert_eq!(human_duration(at(1, 0), at(3, 0)), "2 giờ");
        assert_eq!(human_duration(at(1, 0), at(2, 20)), "1 giờ 20 phút");
        assert_eq!(
            human_duration(at(1, 0), at(1, 0) + chrono::Duration::hours(51)),
            "2 ngày 3 giờ"
        );
    }

    #[test]
    fn event_lines() {
        let line = |kind: &str, detail: Value| {
            entry_line(&EntryView {
                id: 1,
                kind: kind.to_owned(),
                detail,
            })
        };
        assert_eq!(
            line("severity_changed", json!({ "from": "sev3", "to": "sev1" })),
            "⬆️ Mức: SEV3 → <b>SEV1</b>"
        );
        assert_eq!(
            line("status_changed", json!({ "from": "investigating", "to": "monitoring" })),
            "📌 Đang điều tra → <b>Đang theo dõi</b>"
        );
        assert_eq!(
            line("commander_changed", json!({ "userName": "Bình", "telegramUserId": 7 })),
            "🎖 Chỉ huy mới: <a href=\"tg://user?id=7\">Bình</a>"
        );
        assert_eq!(
            line("update", json!({ "text": "Đã rollback <v2>", "to": "monitoring" })),
            "📣 <b>Cập nhật</b> · <b>Đang theo dõi</b>\nĐã rollback &lt;v2&gt;"
        );
        assert_eq!(
            line(
                "group_attached",
                json!({ "number": 31, "title": "KubePodCrashLooping" })
            ),
            "🔗 Gắn nhóm <b>#31</b> KubePodCrashLooping"
        );
        assert_eq!(
            line("postmortem_published", json!({ "summary": "Pool <cạn>" })),
            "📝 <b>Đã công bố postmortem</b>\nPool &lt;cạn&gt;\nXem đầy đủ trên web, mục Postmortem của Incident."
        );
        assert_eq!(
            line("postmortem_published", json!({ "summary": " " })),
            "📝 <b>Đã công bố postmortem</b>\nXem đầy đủ trên web, mục Postmortem của Incident."
        );
    }

    #[test]
    fn root_lists_responders_with_joined_mark() {
        let mut i = incident("identified");
        i.responders = vec![("Bình".to_owned(), true), ("<Cường>".to_owned(), false)];
        let text = render_root(&i, &[]);
        assert!(text.contains("\n👥 Hỗ trợ: Bình ✓, &lt;Cường&gt;\n"), "{text}");
    }

    #[test]
    fn responder_reply_and_direct_message() {
        let e = EntryView {
            id: 1,
            kind: "responder_added".to_owned(),
            detail: json!({ "userName": "Bình", "telegramUserId": 42, "scheduleName": "Ops" }),
        };
        assert_eq!(
            entry_line(&e),
            "🙋 Mời hỗ trợ: <a href=\"tg://user?id=42\">Bình</a> (đang trực lịch Ops)"
        );
        let view = ResponderDirectView {
            number: 12,
            title: "DB chậm".to_owned(),
            severity: "sev2".to_owned(),
            status: "investigating".to_owned(),
            commander_name: Some("An".to_owned()),
            destination_name: Some("Ops".to_owned()),
        };
        assert_eq!(
            render_responder_direct(&view, &json!({})),
            "🙋 <b>Mời hỗ trợ INC-12 · SEV2 · Đang điều tra</b>\n<b>DB chậm</b>\n🎖 Chỉ huy: An\n\
             Theo dõi trong group <b>Ops</b> hoặc trên web."
        );
    }
}
