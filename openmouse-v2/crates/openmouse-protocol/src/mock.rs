use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError};
use crate::HidTransport;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MockSpec { pub tokens: Vec<String>, pub suppress_real_hid: bool }

pub fn parse_mock_env(raw: &str) -> MockSpec {
    let filtered: String = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ',' || *c == '!').collect();
    let mut spec = MockSpec::default();
    for tok in filtered.split(',') {
        if tok.is_empty() { continue; }
        if let Some(stripped) = tok.strip_suffix('!') {
            spec.suppress_real_hid = true;
            if !stripped.is_empty() { spec.tokens.push(stripped.to_string()); }
        } else {
            spec.tokens.push(tok.to_string());
        }
    }
    spec
}

pub fn mock_devices_from_env() -> (Vec<DeviceReadout>, bool) {
    let raw = std::env::var("OPENMOUSE_MOCK").unwrap_or_default();
    let spec = parse_mock_env(&raw);
    let suppress = spec.suppress_real_hid;
    (mock_readouts(&spec), suppress)
}

fn polling_choice(current: u64) -> ControlSpec {
    ControlSpec::choice("polling_rate", "Polling rate", "Sensor", json!(current),
        [125u64, 250, 500, 1000, 2000, 4000, 8000].iter().map(|v| (json!(v), format!("{v} Hz"))).collect())
}
fn dpi_number(current: f64) -> ControlSpec {
    ControlSpec::number("dpi", "DPI", "Sensor", current, 50.0, 25600.0, 50.0).with_unit("DPI")
}

pub fn mock_readouts(spec: &MockSpec) -> Vec<DeviceReadout> {
    let mut out = Vec::new();
    for tok in &spec.tokens {
        let mut r = match tok.as_str() {
            "slx" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0x046d, 0xc547), "Logitech G Pro X Superlight", "Logitech", "logitech", false);
                r.battery_pct = Some(82); r.is_charging = Some(false); r.values_verified = true;
                r.controls = vec![
                    ControlSpec::dpi_stages(
                        // X/Y split exposed on stages from S3 up so the X/Y toggle renders (S-Class §5.1).
                        [400u32, 800, 1600, 3200, 6400, 22000].iter().enumerate().map(|(i, d)| crate::types::DpiStage {
                            dpi: *d,
                            x: (i >= 2).then_some(*d),
                            y: (i >= 2).then_some((*d as f32 * 0.94) as u32),
                            lod: None,
                        }).collect(),
                        2, 50, 22000, 50,
                    ),
                    polling_choice(1000),
                    ControlSpec::choice("button.0", "Left button", "Buttons", json!("Left click"),
                        [("Left click", "Left click"), ("Right click", "Right click"), ("Middle click", "Middle click"), ("DPI cycle", "DPI cycle")]
                            .iter().map(|(v, l)| (json!(v), l.to_string())).collect()),
                    ControlSpec::info("battery", "Battery", "Device", json!("82%")),
                ];
                r
            }
            "ulx" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0x046d, 0xc53a), "Logitech G Pro Ultralight", "Logitech", "logitech", false);
                r.battery_pct = Some(47); r.values_verified = true;
                r.controls = vec![dpi_number(1600.0), polling_choice(500)];
                r
            }
            "mag" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0x373b, 0x0104), "MCHOSE GX87 Magnetic", "MCHOSE", "mchose-keyboard", true);
                r.values_verified = true;
                r.controls = vec![
                    polling_choice(1000),
                    ControlSpec::number("actuation", "Actuation", "Switches", 1.2, 0.1, 4.0, 0.1).with_unit("mm"),
                    ControlSpec::choice("profile", "Onboard profile", "Profiles", json!(0),
                        [(json!(0), "Profile 1".into()), (json!(1), "Profile 2".into()), (json!(2), "Profile 3".into()), (json!(-1), "Deleted".into())].to_vec()),
                ];
                r
            }
            "kb" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0xfeed, 0x0001), "VIA Keyboard", "Generic", "via-keyboard", true);
                r.values_verified = true;
                r.controls = vec![
                    polling_choice(1000),
                    ControlSpec::info("protocol_version", "Protocol version", "Device", json!("1.0")),
                ];
                r
            }
            "mchose" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0x373b, 0x0105), "MCHOSE K99", "MCHOSE", "mchose-keyboard", true);
                r.values_verified = true;
                r.controls = vec![polling_choice(1000), ControlSpec::number("debounce", "Debounce", "Switches", 5.0, 0.0, 20.0, 1.0).with_unit("ms")];
                r
            }
            "x3" => {
                let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(0x1532, 0x0091), "Razer Viper 8K", "Razer", "razer", false);
                r.values_verified = true;
                r.controls = vec![dpi_number(800.0), polling_choice(1000),
                    ControlSpec::toggle("led", "LED", "Lighting", true)];
                r
            }
            _ => continue,
        };
        for c in &r.controls { r.values.insert(c.id.clone(), c.current.clone()); }
        r.tabs = { let mut t: Vec<String> = Vec::new(); for c in &r.controls { if !t.contains(&c.tab) { t.push(c.tab.clone()); } } t };
        out.push(r);
    }
    out
}

#[derive(Default)]
pub struct ScriptedTransport {
    pub responders: VecDeque<(Vec<u8>, Vec<u8>)>,
    pub written: Vec<Vec<u8>>,
    pub features: Vec<Vec<u8>>,
    pub fail_feature: bool,
    pub inputs: VecDeque<Vec<u8>>,
    pub declared_feature_lens: HashMap<u8, usize>,
}

impl ScriptedTransport {
    pub fn new(responders: Vec<(Vec<u8>, Vec<u8>)>) -> Self {
        Self { responders: responders.into(), written: Vec::new(), features: Vec::new(), fail_feature: false, inputs: VecDeque::new(), declared_feature_lens: HashMap::new() }
    }
    pub fn add_output(&mut self, req: impl AsRef<[u8]>, reply: Option<Vec<u8>>) {
        self.written.push(req.as_ref().to_vec());
        if let Some(rep) = reply {
            self.inputs.push_back(rep);
        }
    }
    pub fn add_get_feature(&mut self, report_id: u8, _len: usize, reply: Vec<u8>) {
        self.responders.push_back((vec![report_id], reply));
    }
    pub fn add_set_feature(&mut self, req: impl AsRef<[u8]>) {
        self.features.push(req.as_ref().to_vec());
    }
}

impl HidTransport for ScriptedTransport {
    fn feature(&mut self, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
        self.features.push(payload.to_vec());
        if self.fail_feature { return Err(ProtocolError::Transport("scripted failure".into())); }
        if let Some(pos) = self.responders.iter().position(|(pre, _)| payload.starts_with(pre)) {
            let (_, reply) = self.responders.remove(pos).expect("pos from iterator");
            Ok(reply)
        } else {
            Err(ProtocolError::Transport(format!("no scripted reply for {payload:02x?}")))
        }
    }
    fn get_feature(&mut self, report_id: u8, _len: usize) -> Result<Vec<u8>, ProtocolError> {
        if self.fail_feature { return Err(ProtocolError::Transport("scripted failure".into())); }
        if let Some(pos) = self.responders.iter().position(|(pre, _)| pre.first() == Some(&report_id)) {
            let (_, reply) = self.responders.remove(pos).expect("pos from iterator");
            Ok(reply)
        } else {
            Err(ProtocolError::Transport(format!("no scripted get_feature reply for report {report_id:#04x}")))
        }
    }
    fn set_feature(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        self.features.push(payload.to_vec());
        if self.fail_feature { return Err(ProtocolError::Transport("scripted failure".into())); }
        if let Some(pos) = self.responders.iter().position(|(pre, _)| pre.len() > 1 && payload.starts_with(pre)) {
            self.responders.remove(pos).expect("pos from iterator");
        }
        Ok(())
    }
    fn output(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        self.written.push(payload.to_vec());
        Ok(())
    }
    fn declared_feature_len(&self, report_id: u8) -> Option<usize> {
        self.declared_feature_lens.get(&report_id).copied()
    }
    fn input(&mut self, _timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError> { Ok(self.inputs.pop_front()) }
}

pub fn value_f64(v: &Value) -> Option<f64> { v.as_f64() }
pub fn value_u64(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_filters_and_suppresses() {
        let s = parse_mock_env(" slx, kb! ,@@mag");
        assert_eq!(s.tokens, vec!["slx", "kb", "mag"]);
        assert!(s.suppress_real_hid);
        let s2 = parse_mock_env("slx");
        assert!(!s2.suppress_real_hid);
        assert!(parse_mock_env("").tokens.is_empty());
    }
    #[test]
    fn each_token_produces_readout() {
        for tok in ["slx", "ulx", "mag", "kb", "mchose", "x3"] {
            let out = mock_readouts(&parse_mock_env(tok));
            assert_eq!(out.len(), 1, "{tok}");
            assert!(!out[0].controls.is_empty(), "{tok} controls");
        }
        assert!(mock_readouts(&parse_mock_env("bogus")).is_empty());
    }
    #[test]
    fn slx_is_logitech_mouse_with_dpi() {
        let out = mock_readouts(&parse_mock_env("slx"));
        assert_eq!(out[0].key.as_str(), "046d:c547");
        assert_eq!(out[0].driver, "logitech");
        assert!(!out[0].is_keyboard);
        assert!(out[0].control("dpi").is_some());
        assert_eq!(out[0].battery_pct, Some(82));
    }
    #[test]
    fn scripted_transport_matches_prefix() {
        let mut t = ScriptedTransport::new(vec![(vec![0x11, 0x01], vec![9, 9])]);
        assert_eq!(t.feature(&[0x11, 0x01, 0x02]).expect("reply"), vec![9, 9]);
        assert!(t.feature(&[0x11, 0x01]).is_err());
    }
}
