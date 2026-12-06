use crate::engine::{OmarchyThemeSeed, StatusSnapshot, TileState};
use crate::profiles::Profiles;
use crate::write_safety::PendingWarning;
use serde::{Deserialize, Serialize};

/// Wire protocol version exchanged via `Hello`/`Welcome` (and `Ping`/`Pong`) on (re)connect.
pub const RPC_PROTOCOL_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RpcRequest {
    Hello { version: u32 },
    Ping,
    ListDevices,
    GetState,
    Write { device_key: String, control_id: String, value: serde_json::Value, #[serde(default)] confirmed: bool },
    WriteBatch { device_key: String, edits: Vec<(String, serde_json::Value)>, #[serde(default)] confirmed: bool },
    Refresh { #[serde(default)] quiet: bool, #[serde(default)] force: bool },
    Rescan,
    ApplyProfile { game: String },
    SetOverride { device_key: String, game: Option<String> },
    SaveSettings { settings: crate::settings::AppSettings },
    Subscribe,
    SubscribeStatus,
    Sniff { device_key: String },
    Select { device_key: String },
    SetProfile { game: String, device_key: String, profile: crate::profiles::GameProfile },
    DeleteProfile { game: String, device_key: String },
    SetProfileOverride { game: String, device_key: String, overridden: bool },
    ReleaseProfile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceSummary {
    pub key: String,
    pub name: String,
    pub brand: String,
    pub driver: String,
    pub is_keyboard: bool,
    pub battery_pct: Option<u8>,
    pub dpi: Option<u32>,
    pub polling_hz: Option<u32>,
}

impl DeviceSummary {
    pub fn from_readout(ro: &openmouse_protocol::DeviceReadout) -> Self {
        Self {
            key: ro.key.as_str().to_string(),
            name: ro.name.clone(),
            brand: ro.brand.clone(),
            driver: ro.driver.clone(),
            is_keyboard: ro.is_keyboard,
            battery_pct: ro.battery_pct,
            dpi: ro.value("dpi").and_then(|v| v.as_f64()).map(|f| f as u32),
            polling_hz: ro.value("polling_rate").and_then(|v| v.as_f64()).map(|f| f as u32),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RpcEvent {
    Welcome { version: u32 },
    VersionMismatch { daemon_version: u32, client_version: u32 },
    Pong { #[serde(default)] version: u32 },
    Ok,
    Devices { devices: Vec<DeviceSummary> },
    State { snapshot: StatusSnapshot },
    Snapshot {
        tiles: Vec<(String, TileState)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected: Option<String>,
    },
    Warning { warning: PendingWarning },
    WriteResult { status: String, #[serde(default, skip_serializing_if = "Option::is_none")] message: Option<String> },
    WriteFinished { key: String, control_id: String, ok: bool, message: String },
    Toast { message: String },
    ProfilesChanged { profiles: Profiles },
    OmarchyThemeChanged { seed: Option<OmarchyThemeSeed> },
    ActiveGameChanged { game: Option<String> },
    Error { message: String },
    PacketDiff { device_key: String, lines: Vec<String> },
    LabSample { interval_ms: f64, switch_intervals: Vec<f64>, motion_counts: u32 },
    UsbTopologyChanged,
}

impl RpcEvent {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"op\":\"error\",\"message\":\"serialize\"}".to_string())
    }
}

pub fn format_packet_diff(before: &[u8], after: &[u8]) -> String {
    let mut changed: Vec<String> = Vec::new();
    let max = before.len().max(after.len());
    for i in 0..max {
        let b = before.get(i).copied();
        let a = after.get(i).copied();
        if b != a {
            changed.push(format!(
                "[{}] {:02x}->{:02x}",
                i,
                b.unwrap_or(0),
                a.unwrap_or(0)
            ));
        }
    }
    if changed.is_empty() {
        "no changes".to_string()
    } else {
        changed.join(" ")
    }
}

#[cfg(test)]
mod rpc_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rpc_request_roundtrip() {
        let cases = vec![
            RpcRequest::Ping,
            RpcRequest::ListDevices,
            RpcRequest::GetState,
            RpcRequest::Write { device_key: "046d:c547".into(), control_id: "dpi".into(), value: json!(1600), confirmed: false },
            RpcRequest::WriteBatch { device_key: "k".into(), edits: vec![("dpi".into(), json!(800))], confirmed: true },
            RpcRequest::Rescan,
            RpcRequest::ApplyProfile { game: "VALORANT".into() },
            RpcRequest::SetOverride { device_key: "k".into(), game: None },
            RpcRequest::Subscribe,
            RpcRequest::Sniff { device_key: "k".into() },
        ];
        for req in cases {
            let line = serde_json::to_string(&req).expect("serialize");
            assert!(line.contains("\"op\":"), "{line}");
            let back: RpcRequest = serde_json::from_str(&line).expect("parse");
            let line2 = serde_json::to_string(&back).expect("reserialize");
            assert_eq!(line, line2);
        }
        let bad: Result<RpcRequest, _> = serde_json::from_str("{\"op\":\"bogus\"}");
        assert!(bad.is_err());
    }

    #[test]
    fn rpc_event_roundtrip_and_diff() {
        let ev = RpcEvent::PacketDiff {
            device_key: "046d:c547".into(),
            lines: vec![format_packet_diff(&[0x11, 0, 0x21, 0x05, 0x03, 0x20], &[0x11, 0, 0x21, 0x05, 0x06, 0x40])],
        };
        let line = ev.to_line();
        assert!(line.contains("packet_diff"), "{line}");
        assert!(line.contains("[4]"), "{line}");
        assert!(line.contains("[5]"), "{line}");
        assert_eq!(format_packet_diff(&[1, 2], &[1, 2]), "no changes");
    }
}
