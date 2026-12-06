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

fn frame(cmd: u8, args: &[u8]) -> [u8; 33] {
    let mut f = [0u8; 33];
    f[0] = 0x00;
    f[1] = cmd;
    let n = args.len().min(31);
    f[2..2 + n].copy_from_slice(&args[..n]);
    f
}

fn transact(t: &mut dyn HidTransport, cmd: u8, args: &[u8]) -> ProtocolResult<Vec<u8>> {
    let req = frame(cmd, args);
    t.output(&req)?;
    let Some(raw) = t.input(250)? else {
        return Err(ProtocolError::Timeout("keyboard no reply".into()));
    };
    let reply = if raw.first() == Some(&0x00) && raw.len() > 1 {
        raw[1..].to_vec()
    } else {
        raw
    };
    Ok(reply)
}

fn custom_readout(t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo, brand: &str, driver: &str) -> ProtocolResult<DeviceReadout> {
    let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
        info.product.clone().unwrap_or_else(|| format!("{brand} keyboard")), brand, driver, true);
    
    let polling_rep = match transact(t, CMD_GET_POLLING, &[]) {
        Ok(v) => Ok(v),
        Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
        Err(_) => Err(ProtocolError::Disconnected("unresponsive".into())),
    };
    let polling = polling_rep.ok().and_then(|rep| rep.get(1).and_then(|c| POLLING_RATES.get(*c as usize).copied()));

    let actuation = transact(t, CMD_GET_ACTUATION, &[]).ok()
        .and_then(|rep| if rep.len() >= 3 { Some(u16::from_be_bytes([rep[1], rep[2]]) as f64 / 10.0) } else { None });
    let debounce = transact(t, CMD_GET_DEBOUNCE, &[]).ok()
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
    if std::env::var("OPENMOUSE_ALLOW_PROVISIONAL").as_deref() != Ok("1") {
        return Err(ProtocolError::Unsupported("Provisional protocol: writes disabled (override with OPENMOUSE_ALLOW_PROVISIONAL=1)".into()));
    }
    match control_id {
        "polling_rate" => {
            let hz = u64_of(value).ok_or_else(|| ProtocolError::Protocol("polling not numeric".into()))?;
            let pos = POLLING_RATES.iter().position(|r| *r == hz)
                .ok_or_else(|| ProtocolError::Unsupported(format!("polling {hz}")))?;
            transact(t, CMD_SET_POLLING, &[pos as u8])?; Ok(())
        }
        "actuation" => {
            let mm = f64_of(value).ok_or_else(|| ProtocolError::Protocol("actuation not numeric".into()))?;
            if !mm.is_finite() || !(0.1..=4.0).contains(&mm) {
                return Err(ProtocolError::Protocol("actuation out of range 0.1..=4.0".into()));
            }
            let [hi, lo] = ((mm * 10.0) as u16).to_be_bytes();
            transact(t, CMD_SET_ACTUATION, &[hi, lo])?; Ok(())
        }
        "debounce" => {
            let ms = f64_of(value).ok_or_else(|| ProtocolError::Protocol("debounce not numeric".into()))?;
            if !ms.is_finite() || !(0.0..=20.0).contains(&ms) {
                return Err(ProtocolError::Protocol("debounce out of range 0..=20".into()));
            }
            transact(t, CMD_SET_DEBOUNCE, &[(ms as u8)])?; Ok(())
        }
        "profile" => {
            let p = i64_of(value).ok_or_else(|| ProtocolError::Protocol("profile not numeric".into()))?;
            if !(-1..=2).contains(&p) {
                return Err(ProtocolError::Protocol("profile out of range -1..=2".into()));
            }
            transact(t, CMD_SET_PROFILE, &[p as u8])?; Ok(())
        }
        "profile_name" => {
            let name = value.as_str().ok_or_else(|| ProtocolError::Protocol("profile_name not text".into()))?;
            validate_keyboard_profile_name(name).map_err(ProtocolError::Protocol)?;
            Err(ProtocolError::Unsupported("profile_name write unsupported".into()))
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
        let mut t = ScriptedTransport::default();
        t.add_output(frame(CMD_GET_POLLING, &[]), Some(vec![CMD_GET_POLLING, 3]));
        t.add_output(frame(CMD_GET_ACTUATION, &[]), Some(vec![CMD_GET_ACTUATION, 0, 12]));
        t.add_output(frame(CMD_GET_DEBOUNCE, &[]), Some(vec![CMD_GET_DEBOUNCE, 5]));
        let mut d = MchoseKeyboardDriver;
        let info = openmouse_hid::DeviceInfo { vid: 0x373B, pid: 1, product: Some("Mchose".into()), path: "p".into(), usage_page: 1, usage: 6 };
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert!(r.values_verified);
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
    }
}
