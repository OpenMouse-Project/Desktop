use crate::drivers::{f64_of, hidpp_long, json, u64_of};
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;
use std::collections::HashMap;

const FEATURE_DPI: u16 = 0x2201;
const FEATURE_REPORT_RATE: u16 = 0x8060;
const FEATURE_REMAP: u16 = 0x1B04;
const FEATURE_BATTERY: u16 = 0x1000;
pub const POLLING_RATES: [u64; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
const BUTTON_CODES: [(u8, &str); 4] = [(0x80, "Left click"), (0x81, "Right click"), (0x82, "Middle click"), (0xD9, "DPI cycle")];

#[derive(Debug, Clone)]
pub struct LogitechDriver {
    pub dev_idx: u8,
    pub receiver: bool,
    feature_cache: HashMap<u16, u8>,
}

impl Default for LogitechDriver {
    fn default() -> Self {
        Self { dev_idx: 0x01, receiver: false, feature_cache: HashMap::new() }
    }
}

impl LogitechDriver {
    pub fn for_pid(pid: u16) -> Self {
        let receiver = (0xC500..=0xC5FF).contains(&pid);
        let dev_idx = if receiver { 0x01 } else { 0xFF };
        Self { dev_idx, receiver, feature_cache: HashMap::new() }
    }

    fn check_error(reply: &[u8]) -> ProtocolResult<()> {
        if reply.len() >= 5 && (reply[2] == 0x8F || reply[2] == 0xFF) {
            return Err(match reply[4] {
                0x05 => ProtocolError::Busy("device busy (HID++ error 5)".into()),
                c => ProtocolError::Protocol(format!("HID++ error {c}")),
            });
        }
        Ok(())
    }

    fn call(&mut self, t: &mut dyn HidTransport, feature_idx: u8, function: u8, params: &[u8]) -> ProtocolResult<Vec<u8>> {
        let sub_id = (function << 4) | 0x01;
        let pkt = hidpp_long(self.dev_idx, sub_id, feature_idx, params);
        t.output(&pkt)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < deadline {
            if let Some(reply) = t.input(50)? {
                if reply.len() >= 4 && reply[0] == 0x11 && (reply[1] == self.dev_idx || self.dev_idx == 0xFF) {
                    if reply[2] == 0x8F || reply[2] == 0xFF {
                        Self::check_error(&reply)?;
                    }
                    if reply[2] == sub_id && reply[3] == feature_idx {
                        Self::check_error(&reply)?;
                        return Ok(reply);
                    }
                }
            }
        }
        Err(ProtocolError::Timeout("hid++ reply timeout".into()))
    }

    fn resolve(&mut self, t: &mut dyn HidTransport, feature: u16) -> ProtocolResult<u8> {
        if let Some(&idx) = self.feature_cache.get(&feature) {
            return Ok(idx);
        }
        let params = [(feature >> 8) as u8, (feature & 0xFF) as u8];
        let reply = self.call(t, 0x00, 0x00, &params)?;
        if reply.len() < 5 || reply[4] == 0 {
            return Err(ProtocolError::Unsupported(format!("feature {feature:04x} absent")));
        }
        let idx = reply[4];
        self.feature_cache.insert(feature, idx);
        Ok(idx)
    }

    fn read_dpi(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<f64> {
        let idx = self.resolve(t, FEATURE_DPI)?;
        let r = self.call(t, idx, 1, &[])?;
        if r.len() < 6 { return Err(ProtocolError::Protocol("short DPI reply".into())); }
        let dpi = u16::from_be_bytes([r[4], r[5]]) as f64;
        if dpi == 0.0 { return Err(ProtocolError::Protocol("zero DPI".into())); }
        Ok(dpi)
    }
    fn read_polling(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<u64> {
        let idx = self.resolve(t, FEATURE_REPORT_RATE)?;
        let r = self.call(t, idx, 1, &[])?;
        let i = *r.get(4).ok_or_else(|| ProtocolError::Protocol("short rate reply".into()))? as usize;
        POLLING_RATES.get(i).copied().ok_or_else(|| ProtocolError::Protocol("rate index out of range".into()))
    }
    fn read_battery(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<(u8, bool)> {
        let idx = self.resolve(t, FEATURE_BATTERY)?;
        let r = self.call(t, idx, 0, &[])?;
        let pct = *r.get(4).ok_or_else(|| ProtocolError::Protocol("short battery reply".into()))?;
        let charging = r.get(5).copied().unwrap_or(0) != 0;
        Ok((pct.min(100), charging))
    }
    fn read_button0(&mut self, t: &mut dyn HidTransport) -> ProtocolResult<String> {
        let idx = self.resolve(t, FEATURE_REMAP)?;
        let r = self.call(t, idx, 0, &[0x80])?;
        let code = r.first().copied().unwrap_or(0x80);
        let code = if r.len() > 4 && r[4] != 0 { r[4] } else { code };
        Ok(BUTTON_CODES.iter().find(|(c, _)| *c == code).map(|(_, l)| l.to_string())
            .unwrap_or_else(|| format!("code {code:#04x}")))
    }
}

impl DeviceDriver for LogitechDriver {
    fn name(&self) -> &str { "logitech" }
    fn brand(&self) -> &str { "Logitech" }
    fn score(&self, vid: u16, pid: u16, _product: &str) -> Option<u32> {
        if vid != 0x046D { return None; }
        if (0xC500..=0xC5FF).contains(&pid) { Some(70) }
        else if (0xC000..=0xFFFF).contains(&pid) { Some(60) }
        else { Some(30) }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        *self = Self::for_pid(info.pid);
        let slots = if self.receiver { vec![1, 2, 3, 4, 5, 6] } else { vec![0xFF] };
        let mut success = false;
        let mut dpi = Err(ProtocolError::Disconnected("not connected".into()));
        let mut polling = Err(ProtocolError::Disconnected("not connected".into()));
        let mut battery = Err(ProtocolError::Disconnected("not connected".into()));
        let mut button = Err(ProtocolError::Disconnected("not connected".into()));

        for slot in slots {
            self.dev_idx = slot;
            self.feature_cache.clear();
            match self.read_dpi(t) {
                Ok(d) => {
                    dpi = Ok(d);
                    polling = self.read_polling(t);
                    battery = self.read_battery(t);
                    button = self.read_button0(t);
                    success = true;
                    break;
                }
                Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_) | ProtocolError::Busy(_))) => {
                    return Err(e);
                }
                Err(_) => continue,
            }
        }

        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "Logitech device".into()), "Logitech", "logitech", false);
        r.values_verified = success;
        if let Ok((pct, charging)) = battery { r.battery_pct = Some(pct); r.is_charging = Some(charging); }
        r.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", dpi.unwrap_or(800.0), 50.0, 25600.0, 50.0).with_unit("DPI"),
            ControlSpec::choice("polling_rate", "Polling rate", "Sensor", json!(polling.unwrap_or(1000)),
                POLLING_RATES.iter().map(|v| (json!(v), format!("{v} Hz"))).collect()),
            ControlSpec::choice("button.0", "Left button", "Buttons", json!(button.unwrap_or_else(|_| "Left click".into())),
                BUTTON_CODES.iter().map(|(_, l)| (json!(l), l.to_string())).collect()),
        ];
        Ok(r.finish())
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, value: &Value) -> ProtocolResult<()> {
        if std::env::var("OPENMOUSE_ALLOW_PROVISIONAL").as_deref() != Ok("1") {
            return Err(ProtocolError::Unsupported("Provisional protocol: writes disabled (override with OPENMOUSE_ALLOW_PROVISIONAL=1)".into()));
        }
        match control_id {
            "dpi" => {
                let dpi = f64_of(value).ok_or_else(|| ProtocolError::Protocol("dpi not numeric".into()))?;
                if !dpi.is_finite() || dpi < 0.0 {
                    return Err(ProtocolError::Protocol("invalid DPI".into()));
                }
                let idx = self.resolve(t, FEATURE_DPI)?;
                let v = (dpi as u16).to_be_bytes();
                self.call(t, idx, 2, &v)?;
                Ok(())
            }
            "polling_rate" => {
                let hz = u64_of(value).ok_or_else(|| ProtocolError::Protocol("polling not numeric".into()))?;
                let pos = POLLING_RATES.iter().position(|r| *r == hz)
                    .ok_or_else(|| ProtocolError::Unsupported(format!("polling {hz} not supported")))?;
                let idx = self.resolve(t, FEATURE_REPORT_RATE)?;
                self.call(t, idx, 2, &[pos as u8])?;
                Ok(())
            }
            "button.0" | "logi.remap.80" => {
                let label = value.as_str().ok_or_else(|| ProtocolError::Protocol("button label not text".into()))?;
                let code = BUTTON_CODES.iter().find(|(_, l)| *l == label).map(|(c, _)| *c)
                    .ok_or_else(|| ProtocolError::Unsupported(format!("unknown button label {label}")))?;
                let idx = self.resolve(t, FEATURE_REMAP)?;
                self.call(t, idx, 1, &[0x80, code])?;
                Ok(())
            }
            other => Err(ProtocolError::Unsupported(format!("logitech cannot write {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;

    fn make_reply(dev_idx: u8, sub_id: u8, feature_idx: u8, data: &[u8]) -> Vec<u8> {
        let mut r = vec![0x11, dev_idx, sub_id, feature_idx];
        r.extend_from_slice(data);
        while r.len() < 20 { r.push(0); }
        r
    }

    #[test]
    fn score_ranges() {
        let d = LogitechDriver::default();
        assert_eq!(d.score(0x046d, 0xC547, "Receiver"), Some(70));
        assert_eq!(d.score(0x046d, 0xC07D, "Mouse"), Some(60));
        assert_eq!(d.score(0x046D, 0x1234, "Other"), Some(30));
        assert_eq!(d.score(0x1234, 0xC07D, "Mouse"), None);
    }

    #[test]
    fn read_dpi_and_polling() {
        let mut t = ScriptedTransport::default();
        // Resolve DPI feature (idx 1)
        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x22, 0x01]), Some(make_reply(0xFF, 0x01, 0x00, &[1])));
        // Read DPI (idx 1, function 1 -> sub_id 0x11)
        t.add_output(hidpp_long(0xFF, 0x11, 0x01, &[]), Some(make_reply(0xFF, 0x11, 0x01, &[0x03, 0x20])));
        // Resolve Report Rate feature (idx 2)
        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x80, 0x60]), Some(make_reply(0xFF, 0x01, 0x00, &[2])));
        // Read Report Rate (idx 2, function 1 -> sub_id 0x11)
        t.add_output(hidpp_long(0xFF, 0x11, 0x02, &[]), Some(make_reply(0xFF, 0x11, 0x02, &[3]))); // 1000 Hz
        // Resolve Battery feature (idx 3)
        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x10, 0x00]), Some(make_reply(0xFF, 0x01, 0x00, &[3])));
        // Read Battery (idx 3, function 0 -> sub_id 0x01)
        t.add_output(hidpp_long(0xFF, 0x01, 0x03, &[]), Some(make_reply(0xFF, 0x01, 0x03, &[85, 0])));
        // Resolve Remap feature (idx 4)
        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x1B, 0x04]), Some(make_reply(0xFF, 0x01, 0x00, &[4])));
        // Read Button 0 (idx 4, function 0 -> sub_id 0x01)
        t.add_output(hidpp_long(0xFF, 0x01, 0x04, &[0x80]), Some(make_reply(0xFF, 0x01, 0x04, &[0x80])));

        let mut d = LogitechDriver::for_pid(0xC07D);
        let info = openmouse_hid::DeviceInfo { vid: 0x046D, pid: 0xC07D, product: Some("G Pro".into()), path: "p".into(), usage_page: 1, usage: 2 };
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert!(r.values_verified);
        assert_eq!(r.value("dpi"), Some(&json!(800.0)));
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
        assert_eq!(r.battery_pct, Some(85));
    }

    #[test]
    fn error_frame_busy_maps() {
        let mut t = ScriptedTransport::default();
        let err_reply = make_reply(0xFF, 0x8F, 0x01, &[0x05]); // reply[4] == 0x05 (busy)

        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x22, 0x01]), Some(err_reply));
        let mut d = LogitechDriver::for_pid(0xC07D);
        let info = openmouse_hid::DeviceInfo { vid: 0x046D, pid: 0xC07D, product: Some("G Pro".into()), path: "p".into(), usage_page: 1, usage: 2 };
        let res = d.connect_and_read(&mut t, &info);
        assert!(matches!(res, Err(ProtocolError::Busy(_))), "got {res:?}");
    }

    #[test]
    fn unknown_button_rejected() {
        let mut t = ScriptedTransport::default();
        t.add_output(hidpp_long(0xFF, 0x01, 0x00, &[0x1B, 0x04]), Some(make_reply(0xFF, 0x01, 0x00, &[4])));
        let mut d = LogitechDriver::for_pid(0x4088);
        let _info = openmouse_hid::DeviceInfo { vid: 0x046D, pid: 0x4088, product: Some("G Pro".into()), path: "p".into(), usage_page: 1, usage: 2 };
        // Preload cache so resolve works
        d.feature_cache.insert(FEATURE_REMAP, 4);

        let res = d.write_control(&mut t, "button.0", &json!("Nonexistent Button"));
        assert!(matches!(res, Err(ProtocolError::Unsupported(_))));
    }
}
