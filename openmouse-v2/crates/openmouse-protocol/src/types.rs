use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceKey(pub String);

impl DeviceKey {
    pub fn from_vid_pid(vid: u16, pid: u16) -> Self { Self(format!("{vid:04x}:{pid:04x}")) }
    pub fn as_str(&self) -> &str { &self.0 }
    pub fn parse(s: &str) -> Option<(u16, u16)> {
        let (a, b) = s.split_once(':')?;
        Some((u16::from_str_radix(a, 16).ok()?, u16::from_str_radix(b, 16).ok()?))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChoiceOption { pub value: Value, pub label: String }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    Choice,
    Toggle,
    Number,
    Stepped,
    Info,
    Text,
    Button,
    OpenImage,
    DpiStages { stages: Vec<DpiStage>, active: usize, min: u32, max: u32, step: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiStage {
    pub dpi: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlSpec {
    pub id: String, pub label: String, pub tab: String, pub kind: ControlKind,
    pub current: Value, pub options: Vec<ChoiceOption>,
    pub min: Option<f64>, pub max: Option<f64>, pub step: Option<f64>,
    pub stepped_values: Vec<f64>, pub unit: Option<String>, pub write_only: bool,
}

impl ControlSpec {
    fn base(id: &str, label: &str, tab: &str, kind: ControlKind, current: Value) -> Self {
        Self { id: id.into(), label: label.into(), tab: tab.into(), kind, current,
               options: Vec::new(), min: None, max: None, step: None, stepped_values: Vec::new(),
               unit: None, write_only: false }
    }
    pub fn choice(id: &str, label: &str, tab: &str, current: Value, options: Vec<(Value, String)>) -> Self {
        Self { options: options.into_iter().map(|(value, label)| ChoiceOption { value, label }).collect(),
               ..Self::base(id, label, tab, ControlKind::Choice, current) }
    }
    pub fn toggle(id: &str, label: &str, tab: &str, current: bool) -> Self {
        Self::base(id, label, tab, ControlKind::Toggle, Value::Bool(current))
    }
    pub fn dpi_stages(stages: Vec<DpiStage>, active: usize, min: u32, max: u32, step: u32) -> Self {
        let current = stages.get(active).map(|s| s.dpi).unwrap_or(0);
        Self::base("dpi", "DPI stages", "Sensor", ControlKind::DpiStages { stages, active, min, max, step }, Value::from(current))
    }
    pub fn number(id: &str, label: &str, tab: &str, current: f64, min: f64, max: f64, step: f64) -> Self {
        let mut s = Self::base(id, label, tab, ControlKind::Number, Value::from(current));
        s.min = Some(min); s.max = Some(max); s.step = Some(step); s
    }
    pub fn stepped(id: &str, label: &str, tab: &str, current: f64, values: &[f64]) -> Self {
        let mut s = Self::base(id, label, tab, ControlKind::Stepped, Value::from(current));
        s.stepped_values = values.to_vec(); s
    }
    pub fn info(id: &str, label: &str, tab: &str, current: Value) -> Self {
        Self::base(id, label, tab, ControlKind::Info, current)
    }
    pub fn text(id: &str, label: &str, tab: &str, current: &str) -> Self {
        Self::base(id, label, tab, ControlKind::Text, Value::String(current.into()))
    }
    pub fn button(id: &str, label: &str, tab: &str) -> Self {
        Self::base(id, label, tab, ControlKind::Button, Value::Null).with_write_only()
    }
    pub fn with_unit(mut self, unit: &str) -> Self { self.unit = Some(unit.into()); self }
    pub fn with_write_only(mut self) -> Self { self.write_only = true; self }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceReadout {
    pub key: DeviceKey, pub name: String, pub brand: String, pub driver: String,
    pub is_keyboard: bool, pub battery_pct: Option<u8>, pub is_charging: Option<bool>,
    pub values_verified: bool, pub controls: Vec<ControlSpec>, pub tabs: Vec<String>,
    pub values: BTreeMap<String, Value>, pub written: BTreeMap<String, Value>,
    #[serde(default)] pub is_wireless: bool,
    #[serde(default)] pub read_at_ms: Option<u64>,
    #[serde(default)] pub battery_at_ms: Option<u64>,
    #[serde(default)] pub battery_stale: bool,
}

impl DeviceReadout {
    pub fn new(key: DeviceKey, name: impl Into<String>, brand: &str, driver: &str, is_keyboard: bool) -> Self {
        Self { key, name: name.into(), brand: brand.into(), driver: driver.into(), is_keyboard,
               battery_pct: None, is_charging: None, values_verified: false,
               controls: Vec::new(), tabs: Vec::new(), values: BTreeMap::new(), written: BTreeMap::new(),
               is_wireless: false, read_at_ms: None, battery_at_ms: None, battery_stale: false }
    }
    pub fn finish(mut self) -> Self {
        let mut tabs: Vec<String> = Vec::new();
        for c in &self.controls {
            if !tabs.contains(&c.tab) { tabs.push(c.tab.clone()); }
            self.values.entry(c.id.clone()).or_insert_with(|| c.current.clone());
        }
        self.tabs = tabs;
        self
    }
    pub fn control(&self, id: &str) -> Option<&ControlSpec> { self.controls.iter().find(|c| c.id == id) }
    pub fn value(&self, id: &str) -> Option<&Value> { self.values.get(id).or_else(|| self.control(id).map(|c| &c.current)) }
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("device busy: {0}")] Busy(String),
    #[error("device disconnected or not open: {0}")] Disconnected(String),
    #[error("permission denied: {0}")] PermissionDenied(String),
    #[error("device asleep or unreachable: {0}")] Asleep(String),
    #[error("timeout: {0}")] Timeout(String),
    #[error("unsupported: {0}")] Unsupported(String),
    #[error("transport error: {0}")] Transport(String),
    #[error("protocol parse/state error: {0}")] Protocol(String),
}

pub type ProtocolResult<T> = Result<T, ProtocolError>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_key_roundtrip() {
        let k = DeviceKey::from_vid_pid(0x046d, 0xc547);
        assert_eq!(k.as_str(), "046d:c547");
        assert_eq!(DeviceKey::parse(k.as_str()), Some((0x046d, 0xc547)));
        assert_eq!(DeviceKey::parse("nope"), None);
    }
    #[test]
    fn readout_finish_collects_tabs_and_values() {
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(1, 2), "Mouse", "Brand", "drv", false);
        r.controls = vec![ControlSpec::number("dpi", "DPI", "Sensor", 800.0, 100.0, 25600.0, 50.0),
                          ControlSpec::toggle("led", "LED", "Lighting", true)];
        let r = r.finish();
        assert_eq!(r.tabs, vec!["Sensor".to_string(), "Lighting".to_string()]);
        assert_eq!(r.value("dpi"), Some(&Value::from(800.0)));
    }
}
