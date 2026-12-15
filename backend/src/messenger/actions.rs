//! Nút thao tác dưới tin gốc (giai đoạn 3 "Act"): dựng `inline_keyboard` và đọc lại `callback_data`. Hàm thuần.
//!
//! `callback_data` (Telegram giới hạn 64 byte): `v1:<lệnh>:<group_messages.id>[:<phút>]`. Không tin dữ liệu này:
//! nơi xử lý phải kiểm `group_messages.id` khớp đúng chat + message đã gửi callback.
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
    /// Đóng menu snooze, về bàn phím thường.
    Back,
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
        _ => return None,
    };
    Some((id, callback))
}

fn button(label: &str, callback: Callback, id: i64) -> Value {
    json!({ "text": label, "callback_data": callback.data(id) })
}

/// Bàn phím theo trạng thái nhóm. `None` = không có nút (nhóm đã resolve, hoặc trạng thái lạ).
/// `snooze_menu`: đang mở menu chọn thời gian snooze.
pub fn keyboard(status: &str, group_message_id: i64, snooze_menu: bool) -> Option<Value> {
    let id = group_message_id;
    if snooze_menu && matches!(status, "firing" | "acknowledged") {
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
    Some(json!({ "inline_keyboard": [row] }))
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
            labels(&keyboard("firing", 7, false).unwrap()),
            ["Ack", "Snooze ▾", "Resolve"]
        );
        assert_eq!(
            labels(&keyboard("acknowledged", 7, false).unwrap()),
            ["Unack", "Snooze ▾", "Resolve"]
        );
        assert_eq!(labels(&keyboard("snoozed", 7, false).unwrap()), ["Unsnooze", "Resolve"]);
        assert_eq!(keyboard("resolved", 7, false), None);
        assert_eq!(
            labels(&keyboard("firing", 7, true).unwrap()),
            ["1 giờ", "4 giờ", "24 giờ", "Huỷ"]
        );
        // Nhóm snoozed không mở menu snooze nữa.
        assert_eq!(labels(&keyboard("snoozed", 7, true).unwrap()), ["Unsnooze", "Resolve"]);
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
