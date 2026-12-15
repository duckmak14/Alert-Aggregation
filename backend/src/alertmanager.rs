//! Payload webhook chuẩn của Alertmanager (version "4") và cách chuẩn hoá một alert.
//! https://prometheus.io/docs/alerting/latest/configuration/#webhook_config
use crate::auth::hash_token;
use chrono::{DateTime, Datelike, Utc};
use serde::Deserialize;
use std::collections::BTreeMap;

pub type Labels = BTreeMap<String, String>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPayload {
    /// `firing` nếu còn ít nhất một alert firing; `resolved` = "all alerts resolved".
    pub status: Option<String>,
    #[serde(default)]
    pub alerts: Vec<AmAlert>,
    pub group_key: Option<String>,
    /// Số alert bị cắt bớt (`max_alerts`): snapshot không đầy đủ.
    #[serde(default)]
    pub truncated_alerts: u64,
}

impl WebhookPayload {
    pub fn all_resolved(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("resolved"))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmAlert {
    pub status: String,
    #[serde(default)]
    pub labels: Labels,
    #[serde(default)]
    pub annotations: Labels,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(rename = "generatorURL")]
    pub generator_url: Option<String>,
    pub fingerprint: Option<String>,
}

/// Alert đã chuẩn hoá, sẵn sàng lưu / định tuyến.
#[derive(Debug)]
pub struct Incoming {
    pub fingerprint: String,
    pub firing: bool,
    /// Label gốc + static labels của Integration.
    pub labels: Labels,
    pub annotations: Labels,
    pub alertname: String,
    pub severity: Option<String>,
    pub namespace: Option<String>,
    pub instance: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub generator_url: Option<String>,
}

impl AmAlert {
    /// Static labels chỉ bổ sung label còn thiếu, không ghi đè label của alert.
    pub fn into_incoming(self, static_labels: &Labels) -> Incoming {
        // Alertmanager gửi sẵn fingerprint (tính trên label gốc); thiếu thì tự tính.
        let fingerprint = self
            .fingerprint
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| fingerprint_of(&self.labels));
        let mut labels = self.labels;
        for (k, v) in static_labels {
            labels.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let label = |key: &str| labels.get(key).filter(|v| !v.is_empty()).cloned();
        let firing = !self.status.eq_ignore_ascii_case("resolved");

        Incoming {
            fingerprint,
            firing,
            alertname: label("alertname").unwrap_or_else(|| "unknown".to_owned()),
            severity: label("severity").map(|s| s.to_lowercase()),
            namespace: label("namespace"),
            // OpenShift: pod / node; VM (node_exporter...): instance.
            instance: label("instance").or_else(|| label("pod")).or_else(|| label("node")),
            // Alert đang firing có endsAt = "0001-01-01T00:00:00Z" hoặc thời điểm hết hạn dự kiến: bỏ qua.
            ends_at: self.ends_at.filter(|t| !firing && t.year() > 1),
            starts_at: self.starts_at,
            generator_url: self.generator_url,
            annotations: self.annotations,
            labels,
        }
    }
}

/// Alert luôn firing dùng làm Heartbeat (kube-prometheus-stack, VM: "Watchdog").
pub fn is_heartbeat(alertname: &str) -> bool {
    alertname == "Watchdog"
}

/// Không nhận Watchdog trong chừng này phút → Integration mất Heartbeat. API (`integrations.rs`,
/// `alert_groups.rs`) viết cứng cùng giá trị trong SQL: đổi ở đây thì đổi cả hai nơi đó.
pub const HEARTBEAT_LOST_MINUTES: i32 = 5;
/// Alert nội bộ khi mất Heartbeat: mỗi Integration tối đa một dòng (`UNIQUE (integration_id, fingerprint)`).
pub const HEARTBEAT_LOST_ALERTNAME: &str = "HeartbeatLost";
pub const HEARTBEAT_LOST_FINGERPRINT: &str = "internal:heartbeat";

/// Dựng alert nội bộ `HeartbeatLost` cho một Integration, đi qua đúng đường chuẩn hoá của alert Alertmanager:
/// Static labels chỉ bổ sung, không ghi đè `alertname` / `severity` / `integration`.
pub fn heartbeat_lost_alert(
    integration: &str,
    static_labels: &Labels,
    last_heartbeat_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Incoming {
    let labels: Labels = [
        ("alertname", HEARTBEAT_LOST_ALERTNAME),
        ("severity", "critical"),
        ("integration", integration),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let annotations: Labels = [
        (
            "summary".to_owned(),
            format!("Không nhận Watchdog từ Integration {integration} trong {HEARTBEAT_LOST_MINUTES} phút"),
        ),
        (
            "description".to_owned(),
            format!(
                "Lần cuối nhận Heartbeat: {}. Kiểm Alertmanager, mạng tới Alert Aggregation và route Watchdog.",
                crate::messenger::render::local_datetime(last_heartbeat_at)
            ),
        ),
    ]
    .into_iter()
    .collect();
    AmAlert {
        status: "firing".to_owned(),
        labels,
        annotations,
        starts_at: now,
        ends_at: None,
        generator_url: None,
        fingerprint: Some(HEARTBEAT_LOST_FINGERPRINT.to_owned()),
    }
    .into_incoming(static_labels)
}

/// Mức độ của Alert Group: critical / warning / info; giá trị lạ tính là warning.
pub fn severity_level(severity: Option<&str>) -> &'static str {
    match severity.map(str::to_lowercase).as_deref() {
        Some("critical") | Some("page") | Some("emergency") => "critical",
        Some("info") | Some("none") | Some("informational") => "info",
        _ => "warning",
    }
}

pub fn severity_rank(level: &str) -> u8 {
    match level {
        "critical" => 3,
        "warning" => 2,
        _ => 1,
    }
}

fn fingerprint_of(labels: &Labels) -> String {
    let joined: String = labels.iter().map(|(k, v)| format!("{k}={v}\u{1f}")).collect();
    hash_token(&joined)[..16].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_lost_alert_keeps_own_labels_over_static_labels() {
        let statics: Labels = [
            ("cluster", "ocp-prod"),
            ("severity", "info"),
            ("alertname", "X"),
            ("integration", "Y"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let last = "2026-12-15T03:00:00Z".parse().unwrap();
        let now = "2026-12-15T03:06:00Z".parse().unwrap();
        let a = heartbeat_lost_alert("k8s-vicmetrics", &statics, last, now);

        assert!(a.firing);
        assert_eq!(a.fingerprint, HEARTBEAT_LOST_FINGERPRINT);
        assert_eq!(a.alertname, "HeartbeatLost");
        assert_eq!(a.severity.as_deref(), Some("critical"));
        assert_eq!(a.labels["integration"], "k8s-vicmetrics");
        assert_eq!(a.labels["cluster"], "ocp-prod");
        assert_eq!(a.starts_at, now);
        assert_eq!(a.ends_at, None);
        assert_eq!(a.generator_url, None);
        assert!(a.annotations["summary"].contains("k8s-vicmetrics"));
        // Giờ Việt Nam: 03:00 UTC → 10:00 GMT+7.
        assert!(a.annotations["description"].contains("2026-12-15 10:00:00 (GMT+7)"));
    }

    #[test]
    fn heartbeat_lost_alert_without_static_labels() {
        let t = "2026-12-15T03:00:00Z".parse().unwrap();
        let a = heartbeat_lost_alert("vm-prod", &Labels::new(), t, t);
        assert_eq!(a.labels.len(), 3);
        assert_eq!(a.namespace, None);
        assert_eq!(a.instance, None);
    }

    fn payload(json: &str) -> WebhookPayload {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn parses_alertmanager_v4_payload() {
        let p = payload(
            r#"{
              "version": "4", "groupKey": "{}:{alertname=\"KubePodCrashLooping\"}", "truncatedAlerts": 0,
              "status": "firing", "receiver": "alert-aggregation",
              "alerts": [{
                "status": "firing",
                "labels": {"alertname": "KubePodCrashLooping", "severity": "Warning", "namespace": "app", "pod": "api-1"},
                "annotations": {"summary": "crash"},
                "startsAt": "2026-12-10T01:00:00Z", "endsAt": "0001-01-01T00:00:00Z",
                "generatorURL": "http://prometheus/graph", "fingerprint": "abc123"
              }]
            }"#,
        );
        assert!(!p.all_resolved());
        let static_labels = Labels::from([("cluster".to_owned(), "ocp-prod".to_owned())]);
        let a = p.alerts.into_iter().next().unwrap().into_incoming(&static_labels);
        assert!(a.firing);
        assert_eq!(a.fingerprint, "abc123");
        assert_eq!(a.severity.as_deref(), Some("warning"));
        assert_eq!(a.instance.as_deref(), Some("api-1"));
        assert_eq!(a.labels.get("cluster").map(String::as_str), Some("ocp-prod"));
        assert_eq!(a.ends_at, None);
    }

    #[test]
    fn static_labels_do_not_override() {
        let p = payload(
            r#"{"status":"resolved","alerts":[{"status":"resolved","labels":{"alertname":"X","cluster":"a"},
               "startsAt":"2026-12-10T01:00:00Z","endsAt":"2026-12-10T02:00:00Z"}]}"#,
        );
        assert!(p.all_resolved());
        let static_labels = Labels::from([("cluster".to_owned(), "b".to_owned())]);
        let a = p.alerts.into_iter().next().unwrap().into_incoming(&static_labels);
        assert!(!a.firing);
        assert_eq!(a.labels["cluster"], "a");
        assert!(a.ends_at.is_some());
        assert_eq!(a.fingerprint.len(), 16);
    }

    #[test]
    fn severity_levels() {
        assert_eq!(severity_level(Some("CRITICAL")), "critical");
        assert_eq!(severity_level(Some("none")), "info");
        assert_eq!(severity_level(Some("major")), "warning");
        assert_eq!(severity_level(None), "warning");
        assert!(severity_rank("critical") > severity_rank("warning"));
    }
}
