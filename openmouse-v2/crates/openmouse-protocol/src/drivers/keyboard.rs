use crate::drivers::{f64_of, i64_of, json, u64_of};
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

pub const MAX_PROFILE_JSON_BYTES: usize = 1_000_000;
pub const CMD_GET_POLLING: u8 = 0x40;
pub const CMD_GET_ACTUATION: u8 = 0x41;
pub const CMD_GET_PROFILE_COUNT: u8 = 0x42;
pub const CMD_GET_DEBOUNCE: u8 = 0x43;
pub const CMD_SET_POLLING: u8 = 0x50;
pub const CMD_SET_ACTUATION: u8 = 0x51;
pub const CMD_SET_PROFILE: u8 = 0x52;
pub const CMD_SET_DEBOUNCE: u8 = 0x53;
pub const POLLING_RATES: [u64; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn validate_keyboard_profile_name(name: &str) -> Result<(), String> {
    if name.is_empty() { return Err("profile name is empty".into()); }
    if name.chars().count() > 40 { return Err("profile name longer than 40 chars".into()); }
    if name.starts_with(' ') { return Err("profile name must not start with a space".into()); }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_') {
        return Err("profile name may only contain letters, digits, space, '-' and '_'".into());
    }
    Ok(())
}

pub fn validate_profile_json(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_PROFILE_JSON_BYTES { return Err(format!("profile JSON exceeds {MAX_PROFILE_JSON_BYTES} bytes")); }
    serde_json::from_slice::<Value>(bytes).map_err(|e| format!("invalid profile JSON: {e}"))?;
    Ok(())
}

fn frame(cmd: u8, args: &[u8]) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = cmd;
    let n = args.len().min(31);
    f[1..1 + n].copy_from_slice(&args[..n]);
    f
}

fn custom_readout(t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo, brand: &str, driver: &str) -> ProtocolResult<DeviceReadout> {
    let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
        info.product.clone().unwrap_or_else(|| format!("{brand} keyboard")), brand, driver, true);
    let polling = t.feature(&frame(CMD_GET_POLLING, &[])).ok()
        .and_then(|rep| rep.get(1).and_then(|c| POLLING_RATES.get(*c as usize).copied()));
    let actuation = t.feature(&frame(CMD_GET_ACTUATION, &[])).ok()
        .and_then(|rep| if rep.len() >= 3 { Some(u16::from_be_bytes([rep[1], rep[2]]) as f64 / 10.0) } else { None });
    let debounce = t.feature(&frame(CMD_GET_DEBOUNCE, &[])).ok()
        .and_then(|rep| rep.get(1).map(|b| *b as f64));
    r.values_verified = polling.is_some();
    let profile_options: Vec<(Value, String)> = vec![
        (json!(0), "Profile 1".into()), (json!(1), "Profile 2".into()),
        (json!(2), "Profile 3".into()), (json!(-1), "Deleted".into()),
    ];
    r.controls = vec![
        ControlSpec::choice("polling_rate", "Polling rate", "Device", json!(polling.unwrap_or(1000)),
            POLLING_RATES.iter().map(|v| (json!(v), format!("{v} Hz"))).collect()),
        ControlSpec::number("actuation", "Actuation", "Switches", actuation.unwrap_or(1.2), 0.1, 4.0, 0.1).with_unit("mm"),
        ControlSpec::number("debounce", "Debounce", "Switches", debounce.unwrap_or(5.0), 0.0, 20.0, 1.0).with_unit("ms"),
        ControlSpec::choice("profile", "Onboard profile", "Profiles", json!(0), profile_options),
        ControlSpec::text("profile_name", "Profile name", "Profiles", ""),
    ];
    Ok(r.finish())
}

fn custom_write(t: &mut dyn HidTransport, control_id: &str, value: &Value) -> ProtocolResult<()> {
    match control_id {
        "polling_rate" => {
            let hz = u64_of(value).ok_or_else(|| ProtocolError::Protocol("polling not numeric".into()))?;
            let pos = POLLING_RATES.iter().position(|r| *r == hz)
                .ok_or_else(|| ProtocolError::Unsupported(format!("polling {hz}")))?;
            t.feature(&frame(CMD_SET_POLLING, &[pos as u8]))?; Ok(())
        }
        "actuation" => {
            let mm = f64_of(value).ok_or_else(|| ProtocolError::Protocol("actuation not numeric".into()))?;
            let [hi, lo] = ((mm * 10.0).max(0.0) as u16).to_be_bytes();
            t.feature(&frame(CMD_SET_ACTUATION, &[hi, lo]))?; Ok(())
        }
        "debounce" => {
            let ms = f64_of(value).ok_or_else(|| ProtocolError::Protocol("debounce not numeric".into()))?;
            t.feature(&frame(CMD_SET_DEBOUNCE, &[(ms.max(0.0) as u8)]))?; Ok(())
        }
        "profile" => {
            let p = i64_of(value).ok_or_else(|| ProtocolError::Protocol("profile not numeric".into()))?;
            // -1 sentinel travels as 0xFF.
            t.feature(&frame(CMD_SET_PROFILE, &[p as u8]))?; Ok(())
        }
        "profile_name" => {
            let name = value.as_str().ok_or_else(|| ProtocolError::Protocol("profile_name not text".into()))?;
            validate_keyboard_profile_name(name).map_err(ProtocolError::Protocol)?;
            Ok(())
        }
        other => Err(ProtocolError::Unsupported(format!("keyboard cannot write {other}"))),
    }
}

#[derive(Debug, Default)]
pub struct MchoseKeyboardDriver;
impl DeviceDriver for MchoseKeyboardDriver {
    fn name(&self) -> &str { "mchose-keyboard" }
    fn brand(&self) -> &str { "MCHOSE" }
    fn is_keyboard(&self) -> bool { true }
    fn score(&self, vid: u16, _pid: u16, product: &str) -> Option<u32> {
        if vid == 0x373B || product.to_ascii_lowercase().contains("mchose") { Some(80) } else { None }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        custom_readout(t, info, "MCHOSE", "mchose-keyboard")
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, value: &Value) -> ProtocolResult<()> {
        custom_write(t, control_id, value)
    }
}

#[derive(Debug, Default)]
pub struct WuqueKeyboardDriver;
impl DeviceDriver for WuqueKeyboardDriver {
    fn name(&self) -> &str { "wuque-keyboard" }
    fn brand(&self) -> &str { "Wuque" }
    fn is_keyboard(&self) -> bool { true }
    fn score(&self, vid: u16, _pid: u16, product: &str) -> Option<u32> {
        if vid == 0x4653 || product.to_ascii_lowercase().contains("wuque") { Some(80) } else { None }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        custom_readout(t, info, "Wuque", "wuque-keyboard")
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, value: &Value) -> ProtocolResult<()> {
        custom_write(t, control_id, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;
    #[test]
    fn profile_name_validation() {
        assert!(validate_keyboard_profile_name("My Profile-1_ok").is_ok());
        assert!(validate_keyboard_profile_name("").is_err());
        assert!(validate_keyboard_profile_name(" leading").is_err());
        assert!(validate_keyboard_profile_name(&"x".repeat(41)).is_err());
        assert!(validate_keyboard_profile_name("bad!name").is_err());
        assert!(validate_keyboard_profile_name(&"x".repeat(40)).is_ok());
    }
    #[test]
    fn profile_json_limit() {
        assert!(validate_profile_json(br#"{"a":1}"#).is_ok());
        assert!(validate_profile_json(b"not json").is_err());
        let big = vec![b' '; MAX_PROFILE_JSON_BYTES + 1];
        assert!(validate_profile_json(&big).is_err());
    }
    #[test]
    fn mchose_read_and_sentinel_write() {
        let mut t = ScriptedTransport::new(vec![
            (vec![CMD_GET_POLLING], vec![CMD_GET_POLLING, 3]),
            (vec![CMD_GET_ACTUATION], vec![CMD_GET_ACTUATION, 0, 12]),
            (vec![CMD_GET_DEBOUNCE], vec![CMD_GET_DEBOUNCE, 5]),
            (vec![CMD_SET_PROFILE, 0xFF], vec![CMD_SET_PROFILE, 0xFF]),
        ]);
        let info = openmouse_hid::DeviceInfo { vid: 0x373B, pid: 0x0104, product: Some("MCHOSE GX87".into()), path: "p".into(), usage_page: 1, usage: 6 };
        let mut d = MchoseKeyboardDriver;
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert!(r.is_keyboard);
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
        assert_eq!(r.value("actuation"), Some(&json!(1.2)));
        d.write_control(&mut t, "profile", &json!(-1)).expect("sentinel write");
    }
    #[test]
    fn scores_by_product_name() {
        let m = MchoseKeyboardDriver;
        let w = WuqueKeyboardDriver;
        assert_eq!(m.score(0x9999, 0, "MCHOSE K99"), Some(80));
        assert_eq!(w.score(0x9999, 0, "Wuque Studio"), Some(80));
        assert_eq!(m.score(0x9999, 0, "Other"), None);
    }
}
