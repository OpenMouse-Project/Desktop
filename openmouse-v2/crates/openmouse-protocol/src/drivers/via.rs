use crate::drivers::json;
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

pub const FRAME_LEN: usize = 32;
pub const CMD_GET_PROTOCOL_VERSION: u8 = 0x01;
pub const CMD_GET_KEYCODE: u8 = 0x02;
pub const CMD_SET_KEYCODE: u8 = 0x03;
pub const CMD_RESET_EEPROM: u8 = 0x04;
pub const CMD_GET_KEYMAP_BUFFER: u8 = 0x05;
pub const CMD_SET_KEYMAP_BUFFER: u8 = 0x06;

pub fn build_frame(cmd: u8, args: &[u8]) -> [u8; FRAME_LEN] {
    let mut f = [0u8; FRAME_LEN];
    f[0] = cmd;
    let n = args.len().min(FRAME_LEN - 1);
    f[1..1 + n].copy_from_slice(&args[..n]);
    f
}

/// Reply to GetProtocolVersion: [cmd, major_hi, major_lo, minor_hi, minor_lo, ...]
pub fn parse_version(reply: &[u8]) -> ProtocolResult<(u16, u16)> {
    if reply.len() < 5 { return Err(ProtocolError::Protocol("short VIA version reply".into())); }
    Ok((u16::from_be_bytes([reply[1], reply[2]]), u16::from_be_bytes([reply[3], reply[4]])))
}

pub fn get_protocol_version(t: &mut dyn HidTransport) -> ProtocolResult<(u16, u16)> {
    let reply = t.feature(&build_frame(CMD_GET_PROTOCOL_VERSION, &[]))?;
    parse_version(&reply)
}

pub fn get_keycode(t: &mut dyn HidTransport, layer: u8, row: u8, col: u8) -> ProtocolResult<u16> {
    let reply = t.feature(&build_frame(CMD_GET_KEYCODE, &[layer, row, col]))?;
    if reply.len() < 3 { return Err(ProtocolError::Protocol("short keycode reply".into())); }
    Ok(u16::from_be_bytes([reply[1], reply[2]]))
}

pub fn set_keycode(t: &mut dyn HidTransport, layer: u8, row: u8, col: u8, keycode: u16) -> ProtocolResult<()> {
    let [hi, lo] = keycode.to_be_bytes();
    t.feature(&build_frame(CMD_SET_KEYCODE, &[layer, row, col, hi, lo]))?;
    Ok(())
}

#[derive(Debug, Default)]
pub struct ViaKeyboardDriver;

impl DeviceDriver for ViaKeyboardDriver {
    fn name(&self) -> &str { "via-keyboard" }
    fn brand(&self) -> &str { "Generic" }
    fn is_keyboard(&self) -> bool { true }
    fn score(&self, vid: u16, _pid: u16, product: &str) -> Option<u32> {
        if vid == 0xFEED { Some(70) }
        else if product.to_ascii_lowercase().contains("via") { Some(65) }
        else { None }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "VIA keyboard".into()), "Generic", "via-keyboard", true);
        let version = get_protocol_version(t).ok();
        r.values_verified = version.is_some();
        let v = version.map(|(a, b)| format!("{a}.{b}")).unwrap_or_else(|| "unknown".into());
        r.controls = vec![
            ControlSpec::info("protocol_version", "Protocol version", "Device", json!(v)),
            ControlSpec::choice("polling_rate", "Polling rate", "Device", json!(1000),
                [125u64, 250, 500, 1000].iter().map(|x| (json!(x), format!("{x} Hz"))).collect()).with_write_only(),
            ControlSpec::button("reset_eeprom", "Reset EEPROM", "Device"),
        ];
        Ok(r.finish())
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, _value: &Value) -> ProtocolResult<()> {
        match control_id {
            "reset_eeprom" => { t.feature(&build_frame(CMD_RESET_EEPROM, &[]))?; Ok(()) }
            other => Err(ProtocolError::Unsupported(format!("via cannot write {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;
    #[test]
    fn frame_is_32_bytes() {
        let f = build_frame(CMD_GET_KEYCODE, &[1, 2, 3]);
        assert_eq!(f.len(), 32);
        assert_eq!(&f[..4], &[0x02, 1, 2, 3]);
    }
    #[test]
    fn reads_protocol_version() {
        let mut reply = vec![0u8; 32];
        reply[0] = 1; reply[2] = 1;
        let mut t = ScriptedTransport::new(vec![(vec![0x01], reply)]);
        let mut d = ViaKeyboardDriver;
        let info = openmouse_hid::DeviceInfo { vid: 0xFEED, pid: 1, product: Some("KB".into()), path: "p".into(), usage_page: 1, usage: 6 };
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert_eq!(r.value("protocol_version"), Some(&json!("1.0")));
        assert!(r.is_keyboard);
    }
    #[test]
    fn keycode_roundtrip_scripted() {
        let mut t = ScriptedTransport::new(vec![(vec![0x02, 0, 1, 2], vec![0x02, 0x00, 0x04])]);
        assert_eq!(get_keycode(&mut t, 0, 1, 2).expect("kc"), 4);
    }
}
