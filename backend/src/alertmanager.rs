//! Payload webhook chuẩn của Alertmanager (version "4") và cách chuẩn hoá một alert trước khi lưu.
//! https://prometheus.io/docs/alerting/latest/configuration/#webhook_config
use crate::auth::hash_token;
use chrono::{DateTime, Datelike, Utc};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // Giữ đủ trường của payload; chưa dùng hết.
pub struct WebhookPayload {
    pub version: Option<String>,
    pub receiver: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub alerts: Vec<AmAlert>,
    pub group_key: Option<String>,
    #[serde(rename = "externalURL")]
    pub external_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmAlert {
    pub status: String,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub annotations: BTreeMap<String, String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(rename = "generatorURL")]
    pub generator_url: Option<String>,
    pub fingerprint: Option<String>,
}

/// Các cột tách ra từ một alert (phần còn lại lưu nguyên trong labels / annotations).
pub struct Normalized<'a> {
    pub fingerprint: String,
    pub alertname: String,
    pub severity: Option<String>,
    pub namespace: Option<String>,
    pub instance: Option<String>,
    pub status: &'static str,
    pub ends_at: Option<DateTime<Utc>>,
    pub alert: &'a AmAlert,
}

impl AmAlert {
    pub fn normalize(&self) -> Normalized<'_> {
        let label = |key: &str| self.labels.get(key).filter(|v| !v.is_empty()).cloned();
        let status = if self.status.eq_ignore_ascii_case("resolved") {
            "resolved"
        } else {
            "firing"
        };

        Normalized {
            // Alertmanager >= 0.20 gửi sẵn fingerprint; thiếu thì tự tính từ bộ label (đã sắp xếp).
            fingerprint: self
                .fingerprint
                .clone()
                .filter(|f| !f.is_empty())
                .unwrap_or_else(|| fingerprint_of(&self.labels)),
            alertname: label("alertname").unwrap_or_else(|| "unknown".to_owned()),
            severity: label("severity").map(|s| s.to_lowercase()),
            namespace: label("namespace"),
            // OpenShift: pod / node; VM (node_exporter...): instance.
            instance: label("instance").or_else(|| label("pod")).or_else(|| label("node")),
            status,
            // Alert đang firing có endsAt = "0001-01-01T00:00:00Z": bỏ qua.
            ends_at: self
                .ends_at
                .filter(|t| status == "resolved" && t.year() > 1),
            alert: self,
        }
    }
}

fn fingerprint_of(labels: &BTreeMap<String, String>) -> String {
    let joined: String = labels
        .iter()
        .map(|(k, v)| format!("{k}={v}\u{1f}"))
        .collect();
    hash_token(&joined)[..16].to_owned()
}
