use crate::drivers::json;
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

pub const FRAME_LEN: usize = 33;
pub const CMD_GET_PROTOCOL_VERSION: u8 = 0x01;
pub const CMD_GET_KEYCODE: u8 = 0x02;
pub const CMD_SET_KEYCODE: u8 = 0x03;
pub const CMD_RESET_EEPROM: u8 = 0x04;
pub const CMD_GET_KEYMAP_BUFFER: u8 = 0x05;
pub const CMD_SET_KEYMAP_BUFFER: u8 = 0x06;

pub fn build_frame(cmd: u8, args: &[u8]) -> [u8; FRAME_LEN] {
    let mut f = [0u8; FRAME_LEN];
    f[0] = 0x00;
    f[1] = cmd;
    let n = args.len().min(FRAME_LEN - 2);
    f[2..2 + n].copy_from_slice(&args[..n]);
    f
}

pub fn parse_version(reply: &[u8]) -> ProtocolResult<(u16, u16)> {
    if reply.len() < 5 { return Err(ProtocolError::Protocol("short VIA version reply".into())); }
    Ok((u16::from_be_bytes([reply[1], reply[2]]), u16::from_be_bytes([reply[3], reply[4]])))
}

fn transact(t: &mut dyn HidTransport, cmd: u8, args: &[u8]) -> ProtocolResult<Vec<u8>> {
    let frame = build_frame(cmd, args);
    t.output(&frame)?;
    let Some(raw) = t.input(250)? else {
        return Err(ProtocolError::Timeout("via no reply".into()));
    };
    let reply = if raw.first() == Some(&0x00) && raw.len() > 1 {
        raw[1..].to_vec()
    } else {
        raw
    };
    Ok(reply)
}

pub fn get_protocol_version(t: &mut dyn HidTransport) -> ProtocolResult<(u16, u16)> {
    let reply = transact(t, CMD_GET_PROTOCOL_VERSION, &[])?;
    parse_version(&reply)
}

pub fn get_keycode(t: &mut dyn HidTransport, layer: u8, row: u8, col: u8) -> ProtocolResult<u16> {
    let reply = transact(t, CMD_GET_KEYCODE, &[layer, row, col])?;
    if reply.len() < 3 { return Err(ProtocolError::Protocol("short keycode reply".into())); }
    Ok(u16::from_be_bytes([reply[1], reply[2]]))
}

pub fn set_keycode(t: &mut dyn HidTransport, layer: u8, row: u8, col: u8, keycode: u16) -> ProtocolResult<()> {
    let [hi, lo] = keycode.to_be_bytes();
    transact(t, CMD_SET_KEYCODE, &[layer, row, col, hi, lo])?;
    Ok(())
}

#[derive(Debug, Default)]
pub struct ViaKeyboardDriver;

impl DeviceDriver for ViaKeyboardDriver {
    fn name(&self) -> &str { "via-keyboard" }
    fn brand(&self) -> &str { "Generic" }
    fn is_keyboard(&self) -> bool { true }
    fn score(&self, vid: u16, _pid: u16, _product: &str) -> Option<u32> {
        if vid == 0xFEED { Some(70) } else { None }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "VIA keyboard".into()), "Generic", "via-keyboard", true);
        match get_protocol_version(t) {
            Ok((a, b)) => {
                r.values_verified = true;
                r.controls.push(ControlSpec::info("protocol_version", "Protocol version", "Device", json!(format!("{a}.{b}"))));
            }
            Err(ProtocolError::Disconnected(msg)) => return Err(ProtocolError::Disconnected(msg)),
            Err(ProtocolError::PermissionDenied(msg)) => return Err(ProtocolError::PermissionDenied(msg)),
            Err(_) => {
                r.controls.push(ControlSpec::info("protocol_version", "Protocol version", "Device", json!("unknown")));
            }
        }
        r.controls.push(ControlSpec::button("reset_eeprom", "Reset EEPROM", "Device"));
        Ok(r.finish())
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, _value: &Value) -> ProtocolResult<()> {
        if std::env::var("OPENMOUSE_ALLOW_PROVISIONAL").as_deref() != Ok("1") {
            return Err(ProtocolError::Unsupported("Provisional protocol: writes disabled (override with OPENMOUSE_ALLOW_PROVISIONAL=1)".into()));
        }
        match control_id {
            "reset_eeprom" => { transact(t, CMD_RESET_EEPROM, &[])?; Ok(()) }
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
        assert_eq!(f.len(), 33);
        assert_eq!(f[0], 0x00);
        assert_eq!(&f[1..5], &[0x02, 1, 2, 3]);
    }
    #[test]
    fn reads_protocol_version() {
        let mut reply = vec![0u8; 32];
        reply[0] = 1; reply[2] = 1;
        let mut t = ScriptedTransport::default();
        t.add_output(build_frame(CMD_GET_PROTOCOL_VERSION, &[]), Some(reply));
        let mut d = ViaKeyboardDriver;
        let info = openmouse_hid::DeviceInfo { vid: 0xFEED, pid: 1, product: Some("KB".into()), path: "p".into(), usage_page: 1, usage: 6 };
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert_eq!(r.value("protocol_version"), Some(&json!("1.0")));
        assert!(r.is_keyboard);
    }
    #[test]
    fn keycode_roundtrip_scripted() {
        let mut t = ScriptedTransport::default();
        t.add_output(build_frame(CMD_GET_KEYCODE, &[0, 1, 2]), Some(vec![0x02, 0x00, 0x04]));
        assert_eq!(get_keycode(&mut t, 0, 1, 2).expect("kc"), 4);
    }
}
