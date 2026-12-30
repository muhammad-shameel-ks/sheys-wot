use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Remote access for paired phones (`Op::GetRemote`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct RemoteInfo {
    pub enabled: bool,
    /// `false` while enabled means the port could not be opened (usually: already in use).
    pub listening: bool,
    /// Public address phones connect to.
    #[serde(default)]
    pub url: Option<String>,
    /// Local port the tunnel must forward to.
    pub port: u16,
    #[serde(default)]
    pub devices: Vec<DeviceInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    #[ts(type = "number")]
    pub paired_at_ms: i64,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub last_seen_ms: Option<i64>,
    #[serde(default)]
    pub connected: bool,
}
