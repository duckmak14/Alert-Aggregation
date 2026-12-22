//! Nút thao tác dưới tin gốc (giai đoạn 3 "Act"): dựng `inline_keyboard` và đọc lại `callback_data`. Hàm thuần.
//!
//! `callback_data` (Telegram giới hạn 64 byte): `v1:<lệnh>:<id>[:<phút>]`; `id` là `group_messages.id`, riêng `join` là
//! `direct_messages.id` (tin riêng báo người hỗ trợ Incident). Không tin dữ liệu này: nơi xử lý phải kiểm `id` khớp đúng
//! chat + message đã gửi callback.
use serde_json::{json, Value};

/// Lựa chọn snooze (phút) trong menu `Snooze ▾`.
pub const SNOOZE_CHOICES: [(i64, &str); 3] = [(60, "1 giờ"), (240, "4 giờ"), (1440, "24 giờ")];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Callback {
    Ack,
    Unack,
    /// Mở menu chọn thời gian snooze (chỉ đổi bàn phím).
    SnoozeMenu,
    Snooze(i64),
    Unsnooze,
    Resolve,
    /// Đóng menu (snooze / khai báo Incident), về bàn phím thường.
    Back,
    /// Mở bước xác nhận khai báo Incident cho nhóm (L3).
    IncidentMenu,
    /// Xác nhận khai báo Incident.
    Declare,
    /// Người hỗ trợ bấm Tham gia trên tin riêng (`id` = `direct_messages.id`).
    Join,
}

/// Menu đang mở dưới tin gốc nhóm.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Menu {
    None,
    Snooze,
    Incident,
}

impl Callback {
    fn code(self) -> String {
        match self {
            Callback::Ack => "ack".to_owned(),
            Callback::Unack => "unack".to_owned(),
            Callback::SnoozeMenu => "snzm".to_owned(),
            Callback::Snooze(m) => format!("snz:{m}"),
            Callback::Unsnooze => "unsnz".to_owned(),
            Callback::Resolve => "res".to_owned(),
            Callback::Back => "back".to_owned(),
            Callback::IncidentMenu => "incm".to_owned(),
            Callback::Declare => "inc".to_owned(),
            Callback::Join => "join".to_owned(),
        }
    }

    pub fn data(self, group_message_id: i64) -> String {
        let code = self.code();
        match code.split_once(':') {
            Some((name, arg)) => format!("v1:{name}:{group_message_id}:{arg}"),
            None => format!("v1:{code}:{group_message_id}"),
        }
    }
}

/// Đọc `callback_data`. Trả `(group_messages.id, lệnh)`; dữ liệu lạ / phiên bản khác → `None`.
pub fn parse(data: &str) -> Option<(i64, Callback)> {
    let mut parts = data.split(':');
    if parts.next()? != "v1" {
        return None;
    }
    let name = parts.next()?;
    let id: i64 = parts.next()?.parse().ok()?;
    let arg = parts.next();
    if parts.next().is_some() || id <= 0 {
        return None;
    }
    let callback = match (name, arg) {
        ("ack", None) => Callback::Ack,
        ("unack", None) => Callback::Unack,
        ("snzm", None) => Callback::SnoozeMenu,
        ("snz", Some(m)) => {
            let minutes: i64 = m.parse().ok()?;
            SNOOZE_CHOICES.iter().find(|(c, _)| *c == minutes)?;
            Callback::Snooze(minutes)
        }
        ("unsnz", None) => Callback::Unsnooze,
        ("res", None) => Callback::Resolve,
        ("back", None) => Callback::Back,
        ("incm", None) => Callback::IncidentMenu,
        ("inc", None) => Callback::Declare,
        ("join", None) => Callback::Join,
        _ => return None,
    };
    Some((id, callback))
}

fn button(label: &str, callback: Callback, id: i64) -> Value {
    json!({ "text": label, "callback_data": callback.data(id) })
}

/// Bàn phím theo trạng thái nhóm. `None` = không có nút (nhóm đã resolve, hoặc trạng thái lạ).
/// `can_declare`: nhóm chưa thuộc Incident đang mở → thêm hàng nút `🚨 Incident` (L3).
pub fn keyboard(status: &str, group_message_id: i64, menu: Menu, can_declare: bool) -> Option<Value> {
    let id = group_message_id;
    let open = matches!(status, "firing" | "acknowledged" | "snoozed");
    if menu == Menu::Incident && open && can_declare {
        let row = vec![
            button("✅ Khai báo Incident", Callback::Declare, id),
            button("Huỷ", Callback::Back, id),
        ];
        return Some(json!({ "inline_keyboard": [row] }));
    }
    if menu == Menu::Snooze && matches!(status, "firing" | "acknowledged") {
        let mut row: Vec<Value> = SNOOZE_CHOICES
            .iter()
            .map(|(m, label)| button(label, Callback::Snooze(*m), id))
            .collect();
        row.push(button("Huỷ", Callback::Back, id));
        return Some(json!({ "inline_keyboard": [row] }));
    }
    let row = match status {
        "firing" => vec![
            button("Ack", Callback::Ack, id),
            button("Snooze ▾", Callback::SnoozeMenu, id),
            button("Resolve", Callback::Resolve, id),
        ],
        "acknowledged" => vec![
            button("Unack", Callback::Unack, id),
            button("Snooze ▾", Callback::SnoozeMenu, id),
            button("Resolve", Callback::Resolve, id),
        ],
        "snoozed" => vec![
            button("Unsnooze", Callback::Unsnooze, id),
            button("Resolve", Callback::Resolve, id),
        ],
        _ => return None,
    };
    if can_declare {
        let incident = vec![button("🚨 Incident", Callback::IncidentMenu, id)];
        return Some(json!({ "inline_keyboard": [row, incident] }));
    }
    Some(json!({ "inline_keyboard": [row] }))
}

/// Nút dưới tin riêng báo người hỗ trợ.
pub fn join_keyboard(direct_message_id: i64) -> Value {
    json!({ "inline_keyboard": [[button("🙋 Tham gia", Callback::Join, direct_message_id)]] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(k: &Value) -> Vec<String> {
        k["inline_keyboard"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["text"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn keyboard_by_status() {
        assert_eq!(
            labels(&keyboard("firing", 7, Menu::None, false).unwrap()),
            ["Ack", "Snooze ▾", "Resolve"]
        );
        assert_eq!(
            labels(&keyboard("acknowledged", 7, Menu::None, false).unwrap()),
            ["Unack", "Snooze ▾", "Resolve"]
        );
        assert_eq!(
            labels(&keyboard("snoozed", 7, Menu::None, false).unwrap()),
            ["Unsnooze", "Resolve"]
        );
        assert_eq!(keyboard("resolved", 7, Menu::None, false), None);
        assert_eq!(
            labels(&keyboard("firing", 7, Menu::Snooze, false).unwrap()),
            ["1 giờ", "4 giờ", "24 giờ", "Huỷ"]
        );
        // Nhóm snoozed không mở menu snooze nữa.
        assert_eq!(
            labels(&keyboard("snoozed", 7, Menu::Snooze, false).unwrap()),
            ["Unsnooze", "Resolve"]
        );
    }

    #[test]
    fn incident_button_and_confirm_menu() {
        let k = keyboard("acknowledged", 7, Menu::None, true).unwrap();
        assert_eq!(labels(&k), ["Unack", "Snooze ▾", "Resolve"]);
        assert_eq!(k["inline_keyboard"][1][0]["text"], "🚨 Incident");
        assert_eq!(k["inline_keyboard"][1][0]["callback_data"], "v1:incm:7");
        assert_eq!(
            labels(&keyboard("firing", 7, Menu::Incident, true).unwrap()),
            ["✅ Khai báo Incident", "Huỷ"]
        );
        // Đã thuộc Incident mở: không có nút, menu cũ quay về bàn phím thường.
        let k = keyboard("firing", 7, Menu::Incident, false).unwrap();
        assert_eq!(labels(&k), ["Ack", "Snooze ▾", "Resolve"]);
        assert!(k["inline_keyboard"].get(1).is_none());
        assert_eq!(keyboard("resolved", 7, Menu::None, true), None);
        assert_eq!(join_keyboard(9)["inline_keyboard"][0][0]["callback_data"], "v1:join:9");
    }

    #[test]
    fn callback_data_round_trip_and_size() {
        let id = i64::MAX;
        for cb in [
            Callback::Ack,
            Callback::Unack,
            Callback::SnoozeMenu,
            Callback::Snooze(1440),
            Callback::Unsnooze,
            Callback::Resolve,
            Callback::Back,
            Callback::IncidentMenu,
            Callback::Declare,
            Callback::Join,
        ] {
            let data = cb.data(id);
            assert!(data.len() <= 64, "{data} quá 64 byte");
            assert_eq!(parse(&data), Some((id, cb)));
        }
    }

    #[test]
    fn parse_rejects_garbage() {
        for bad in [
            "",
            "v2:ack:1",
            "v1:ack",
            "v1:ack:x",
            "v1:ack:0",
            "v1:ack:-5",
            "v1:ack:1:2",
            "v1:snz:1",
            "v1:snz:1:15",
            "v1:snz:1:abc",
            "v1:drop:1",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
