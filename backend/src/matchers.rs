//! Matcher kiểu Alertmanager (`name="v"`, `name!="v"`, `name=~"re"`, `name!~"re"`) và Route.
use crate::alertmanager::Labels;
use crate::auth::hash_token;
use regex::Regex;
use std::collections::BTreeMap;
use std::fmt;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Re,
    Nre,
}

#[derive(Debug, Clone)]
pub struct Matcher {
    name: String,
    op: Op,
    value: String,
    regex: Option<Regex>,
}

impl Matcher {
    pub fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        let name_end = input
            .char_indices()
            .find(|(i, c)| {
                !(c.is_ascii_alphanumeric() || *c == '_') || (*i == 0 && c.is_ascii_digit())
            })
            .map(|(i, _)| i)
            .unwrap_or(input.len());
        let name = &input[..name_end];
        if name.is_empty() {
            return Err(format!("Matcher `{input}`: thiếu tên label."));
        }
        let rest = input[name_end..].trim_start();
        let (op, rest) = [
            ("=~", Op::Re),
            ("!~", Op::Nre),
            ("!=", Op::Ne),
            ("=", Op::Eq),
        ]
        .into_iter()
        .find_map(|(token, op)| rest.strip_prefix(token).map(|r| (op, r)))
        .ok_or_else(|| format!("Matcher `{input}`: cần một toán tử =, !=, =~ hoặc !~."))?;
        let raw = rest.trim();
        let value = match raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            Some(quoted) => quoted.replace("\\\"", "\"").replace("\\\\", "\\"),
            None if raw.contains('"') => {
                return Err(format!("Matcher `{input}`: dấu nháy không khớp."))
            }
            None => raw.to_owned(),
        };
        let regex = match op {
            Op::Re | Op::Nre => Some(
                // Alertmanager neo regex ở cả hai đầu.
                Regex::new(&format!("^(?:{value})$"))
                    .map_err(|e| format!("Matcher `{input}`: regex không hợp lệ ({e})."))?,
            ),
            _ => None,
        };
        Ok(Self {
            name: name.to_owned(),
            op,
            value,
            regex,
        })
    }

    pub fn matches(&self, labels: &Labels) -> bool {
        let actual = labels.get(&self.name).map(String::as_str).unwrap_or("");
        match self.op {
            Op::Eq => actual == self.value,
            Op::Ne => actual != self.value,
            Op::Re => self.regex.as_ref().is_some_and(|r| r.is_match(actual)),
            Op::Nre => !self.regex.as_ref().is_some_and(|r| r.is_match(actual)),
        }
    }
}

impl fmt::Display for Matcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = match self.op {
            Op::Eq => "=",
            Op::Ne => "!=",
            Op::Re => "=~",
            Op::Nre => "!~",
        };
        let value = self.value.replace('\\', "\\\\").replace('"', "\\\"");
        write!(f, "{}{}\"{}\"", self.name, op, value)
    }
}

pub fn parse_all(matchers: &[String]) -> Result<Vec<Matcher>, String> {
    matchers
        .iter()
        .filter(|m| !m.trim().is_empty())
        .map(|m| Matcher::parse(m))
        .collect()
}

pub fn valid_label_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// ----------------------------------------------------------------------

/// Route đã nạp từ DB, sẵn sàng khớp alert.
#[derive(Debug, Clone)]
pub struct Route {
    pub id: Uuid,
    pub name: String,
    pub matchers: Vec<Matcher>,
    pub group_by: Vec<String>,
    pub reopen_window_minutes: i32,
}

/// Kết quả định tuyến một alert.
pub struct GroupKey {
    pub values: BTreeMap<String, String>,
    pub hash: String,
}

impl Route {
    pub fn matches(&self, labels: &Labels) -> bool {
        self.matchers.iter().all(|m| m.matches(labels))
    }

    pub fn group_key(&self, labels: &Labels) -> GroupKey {
        let values: BTreeMap<String, String> = self
            .group_by
            .iter()
            .map(|l| (l.clone(), labels.get(l).cloned().unwrap_or_default()))
            .collect();
        let hash = hash_token(&serde_json::to_string(&values).unwrap_or_default());
        GroupKey { values, hash }
    }

    /// Tiêu đề nhóm (đặt một lần khi tạo): alertname nếu Group key có alertname, không thì giá trị Group key.
    pub fn title(&self, key: &GroupKey, alertname: &str) -> String {
        if self.group_by.is_empty() || key.values.contains_key("alertname") {
            return alertname.to_owned();
        }
        let joined = key
            .values
            .values()
            .filter(|v| !v.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        if joined.is_empty() {
            alertname.to_owned()
        } else {
            joined
        }
    }
}

/// Route đầu tiên khớp thắng; danh sách đã xếp theo thứ tự, Route mặc định (không matcher) đứng cuối.
pub fn select<'a>(routes: &'a [Route], labels: &Labels) -> Option<&'a Route> {
    routes.iter().find(|r| r.matches(labels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parses_and_matches() {
        let l = labels(&[
            ("severity", "critical"),
            ("namespace", "openshift-monitoring"),
        ]);
        assert!(Matcher::parse(r#"severity="critical""#)
            .unwrap()
            .matches(&l));
        assert!(Matcher::parse("severity = critical").unwrap().matches(&l));
        assert!(!Matcher::parse(r#"severity!="critical""#)
            .unwrap()
            .matches(&l));
        assert!(Matcher::parse(r#"namespace=~"openshift-.*""#)
            .unwrap()
            .matches(&l));
        assert!(!Matcher::parse(r#"namespace=~"openshift""#)
            .unwrap()
            .matches(&l)); // regex neo hai đầu
        assert!(Matcher::parse(r#"team!~"db|infra""#).unwrap().matches(&l));
        assert!(Matcher::parse(r#"team="""#).unwrap().matches(&l)); // label thiếu = chuỗi rỗng
    }

    #[test]
    fn rejects_bad_matchers() {
        assert!(Matcher::parse(r#"="x""#).is_err());
        assert!(Matcher::parse("severity critical").is_err());
        assert!(Matcher::parse(r#"x=~"(""#).is_err());
        assert!(Matcher::parse(r#"x="abc"#).is_err());
    }

    #[test]
    fn display_round_trips() {
        let m = Matcher::parse(r#"summary="say \"hi\"""#).unwrap();
        assert_eq!(m.value, r#"say "hi""#);
        let again = Matcher::parse(&m.to_string()).unwrap();
        assert_eq!(again.value, m.value);
    }

    #[test]
    fn first_matching_route_wins_and_groups() {
        let route = |name: &str, matchers: &[&str], group_by: &[&str]| Route {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            matchers: matchers
                .iter()
                .map(|m| Matcher::parse(m).unwrap())
                .collect(),
            group_by: group_by.iter().map(|s| s.to_string()).collect(),
            reopen_window_minutes: 60,
        };
        let routes = vec![
            route("db", &[r#"team="db""#], &["cluster", "namespace"]),
            route("default", &[], &["alertname"]),
        ];
        let a = labels(&[
            ("alertname", "PgDown"),
            ("team", "db"),
            ("cluster", "prod"),
            ("namespace", "pg"),
        ]);
        let b = labels(&[
            ("alertname", "PgLag"),
            ("team", "db"),
            ("cluster", "prod"),
            ("namespace", "pg"),
        ]);
        let r = select(&routes, &a).unwrap();
        assert_eq!(r.name, "db");
        let (ka, kb) = (r.group_key(&a), r.group_key(&b));
        assert_eq!(
            ka.hash, kb.hash,
            "khác alertname vẫn cùng nhóm vì Group key là cluster + namespace"
        );
        assert_eq!(r.title(&ka, "PgDown"), "prod · pg");

        let c = labels(&[("alertname", "NodeDown")]);
        let d = select(&routes, &c).unwrap();
        assert_eq!(d.name, "default");
        assert_eq!(d.title(&d.group_key(&c), "NodeDown"), "NodeDown");
    }

    #[test]
    fn label_names() {
        assert!(valid_label_name("alertname"));
        assert!(valid_label_name("_x1"));
        assert!(!valid_label_name("1x"));
        assert!(!valid_label_name("a-b"));
        assert!(!valid_label_name(""));
    }
}
