//! Lệnh gõ trong group Telegram (L3 giai đoạn 2): `/update [trạng thái] <nội dung>`. Hàm thuần.
use crate::incidents::STATUSES;

#[derive(Debug, PartialEq, Eq)]
pub struct UpdateCommand {
    /// Trạng thái mới khi từ đầu tiên là một trạng thái Incident.
    pub status: Option<&'static str>,
    pub text: String,
}

/// Đọc `/update` (hoặc `/update@bot`). `None`: không phải lệnh `/update` gửi cho bot này (`bot`: username của bot,
/// không có `@`; lệnh gọi bot khác thì bỏ qua). Nội dung rỗng → `Some` với `text` rỗng, nơi gọi báo lỗi.
pub fn parse_update(text: &str, bot: Option<&str>) -> Option<UpdateCommand> {
    let text = text.trim_start();
    let (command, rest) = match text.find(char::is_whitespace) {
        Some(at) => (&text[..at], &text[at..]),
        None => (text, ""),
    };
    let target = match command.split_once('@') {
        Some((name, target)) => {
            if let Some(bot) = bot
                && !target.eq_ignore_ascii_case(bot)
            {
                return None;
            }
            name
        }
        None => command,
    };
    if !target.eq_ignore_ascii_case("/update") {
        return None;
    }
    let rest = rest.trim();
    let (first, after) = match rest.find(char::is_whitespace) {
        Some(at) => (&rest[..at], rest[at..].trim()),
        None => (rest, ""),
    };
    let status = STATUSES.iter().copied().find(|s| s.eq_ignore_ascii_case(first));
    Some(match status {
        Some(status) => UpdateCommand {
            status: Some(status),
            text: after.to_owned(),
        },
        None => UpdateCommand {
            status: None,
            text: rest.to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(status: Option<&'static str>, text: &str) -> Option<UpdateCommand> {
        Some(UpdateCommand {
            status,
            text: text.to_owned(),
        })
    }

    #[test]
    fn parses_text_and_optional_status() {
        assert_eq!(parse_update("/update đã rollback", None), cmd(None, "đã rollback"));
        assert_eq!(
            parse_update("/update Monitoring  đã rollback\nđang theo dõi", None),
            cmd(Some("monitoring"), "đã rollback\nđang theo dõi")
        );
        assert_eq!(parse_update("/update resolved", None), cmd(Some("resolved"), ""));
        assert_eq!(parse_update("/update", None), cmd(None, ""));
        assert_eq!(parse_update("  /UPDATE  ok ", None), cmd(None, "ok"));
    }

    #[test]
    fn respects_bot_mention() {
        assert_eq!(
            parse_update("/update@AlertBot xong", Some("alertbot")),
            cmd(None, "xong")
        );
        assert_eq!(parse_update("/update@OtherBot xong", Some("alertbot")), None);
        assert_eq!(parse_update("/update@AnyBot xong", None), cmd(None, "xong"));
    }

    #[test]
    fn ignores_other_text() {
        for text in ["", "update xong", "/updates xong", "/link ABC", "xin chào /update"] {
            assert_eq!(parse_update(text, Some("alertbot")), None, "{text}");
        }
    }
}
