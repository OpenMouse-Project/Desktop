use crate::drivers::{f64_of, hidpp_long, json, u64_of};
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

const FEATURE_DPI: u16 = 0x2201;
const FEATURE_REPORT_RATE: u16 = 0x8060;
const FEATURE_REMAP: u16 = 0x1B04;
const FEATURE_BATTERY: u16 = 0x1000;
pub const POLLING_RATES: [u64; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
const BUTTON_CODES: [(u8, &str); 4] = [(0x80, "Left click"), (0x81, "Right click"), (0x82, "Middle click"), (0xD9, "DPI cycle")];

#[derive(Debug, Clone)]
pub struct LogitechDriver { pub dev_idx: u8, pub receiver: bool }

impl Default for LogitechDriver {
    fn default() -> Self { Self { dev_idx: 0x01, receiver: false } }
}

impl LogitechDriver {
    pub fn for_pid(pid: u16) -> Self {
        if (0xC500..=0xC5FF).contains(&pid) { Self { dev_idx: 0xFF, receiver: true } }
        else { Self { dev_idx: 0x01, receiver: false } }
    }

    fn wrap(&self, pkt: Vec<u8>) -> Vec<u8> {
        if self.receiver { let mut v = vec![0x20]; v.extend(pkt); v } else { pkt }
    }
    fn unwrap<'a>(&self, reply: &'a [u8]) -> &'a [u8] {
        if self.receiver && reply.first() == Some(&0x20) { &reply[1..] } else { reply }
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

    fn call(&self, t: &mut dyn HidTransport, feature_idx: u8, function: u8, params: &[u8]) -> ProtocolResult<Vec<u8>> {
        let sub_id = (function << 4) | 0x01;
        let reply = t.feature(&self.wrap(hidpp_long(self.dev_idx, sub_id, feature_idx, params)))?;
        let reply = self.unwrap(&reply).to_vec();
        Self::check_error(&reply)?;
        Ok(reply)
    }

    fn resolve(&self, t: &mut dyn HidTransport, feature: u16) -> ProtocolResult<u8> {
        let params = [(feature >> 8) as u8, (feature & 0xFF) as u8];
        let reply = t.feature(&self.wrap(hidpp_long(self.dev_idx, 0x00, 0x00, &params)))?;
        let reply = self.unwrap(&reply);
        Self::check_error(reply)?;
        if reply.len() < 5 || reply[4] == 0 { return Err(ProtocolError::Unsupported(format!("feature {feature:04x} absent"))); }
        Ok(reply[4])
    }

    fn read_dpi(&self, t: &mut dyn HidTransport) -> ProtocolResult<f64> {
        let idx = self.resolve(t, FEATURE_DPI)?;
        let r = self.call(t, idx, 1, &[])?;
        if r.len() < 6 { return Err(ProtocolError::Protocol("short DPI reply".into())); }
        let dpi = u16::from_be_bytes([r[4], r[5]]) as f64;
        if dpi == 0.0 { return Err(ProtocolError::Protocol("zero DPI".into())); }
        Ok(dpi)
    }
    fn read_polling(&self, t: &mut dyn HidTransport) -> ProtocolResult<u64> {
        let idx = self.resolve(t, FEATURE_REPORT_RATE)?;
        let r = self.call(t, idx, 1, &[])?;
        let i = *r.get(4).ok_or_else(|| ProtocolError::Protocol("short rate reply".into()))? as usize;
        POLLING_RATES.get(i).copied().ok_or_else(|| ProtocolError::Protocol("rate index out of range".into()))
    }
    fn read_battery(&self, t: &mut dyn HidTransport) -> ProtocolResult<(u8, bool)> {
        let idx = self.resolve(t, FEATURE_BATTERY)?;
        let r = self.call(t, idx, 0, &[])?;
        let pct = *r.get(4).ok_or_else(|| ProtocolError::Protocol("short battery reply".into()))?;
        let charging = r.get(5).copied().unwrap_or(0) != 0;
        Ok((pct.min(100), charging))
    }
    fn read_button0(&self, t: &mut dyn HidTransport) -> ProtocolResult<String> {
        let idx = self.resolve(t, FEATURE_REMAP)?;
        let r = self.call(t, idx, 0, &[0x80])?;
        let code = r.first().copied().unwrap_or(0x80);
        // Reply params start at [4]; fall back to entry bytes if present.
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
        else if (0xC000..=0xC400).contains(&pid) || (0xC500..=0xFFFF).contains(&pid) { Some(60) }
        else { Some(30) }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        *self = Self::for_pid(info.pid);
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "Logitech device".into()), "Logitech", "logitech", false);
        let dpi = self.read_dpi(t);
        let polling = self.read_polling(t);
        let battery = self.read_battery(t);
        let button = self.read_button0(t);
        if dpi.is_err() && polling.is_err() && battery.is_err() && button.is_err() {
            if let Err(e) = &dpi { if !matches!(e, ProtocolError::Unsupported(_)) { return Err(match e { ProtocolError::Busy(m) => ProtocolError::Busy(m.clone()), other => ProtocolError::Transport(other.to_string()) }); } }
        }
        let verified = dpi.is_ok() && polling.is_ok();
        r.values_verified = verified;
        if let Ok((pct, charging)) = battery { r.battery_pct = Some(pct); r.is_charging = Some(charging); }
        r.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", dpi.ok().unwrap_or(800.0), 50.0, 25600.0, 50.0).with_unit("DPI"),
            ControlSpec::choice("polling_rate", "Polling rate", "Sensor", json!(polling.ok().unwrap_or(1000)),
                POLLING_RATES.iter().map(|v| (json!(v), format!("{v} Hz"))).collect()),
            ControlSpec::choice("button.0", "Left button", "Buttons", json!(button.ok().unwrap_or_else(|| "Left click".into())),
                BUTTON_CODES.iter().map(|(_, l)| (json!(l), l.to_string())).collect()),
        ];
        Ok(r.finish())
    }
    fn write_control(&mut self, t: &mut dyn HidTransport, control_id: &str, value: &Value) -> ProtocolResult<()> {
        match control_id {
            "dpi" => {
                let dpi = f64_of(value).ok_or_else(|| ProtocolError::Protocol("dpi not numeric".into()))?;
                let idx = self.resolve(t, FEATURE_DPI)?;
                let v = (dpi.max(0.0) as u16).to_be_bytes();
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
                let label = value.as_str().unwrap_or("Left click");
                let code = BUTTON_CODES.iter().find(|(_, l)| *l == label).map(|(c, _)| *c).unwrap_or(0x80);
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
    fn reply(dev: u8, sub: u8, addr: u8, params: &[u8]) -> Vec<u8> {
        let mut v = vec![0x11, dev, sub, addr];
        v.extend_from_slice(params);
        v.resize(20, 0);
        v
    }
    fn info() -> openmouse_hid::DeviceInfo {
        openmouse_hid::DeviceInfo { vid: 0x046D, pid: 0xC07D, product: Some("Superlight".into()), path: "p".into(), usage_page: 1, usage: 2 }
    }
    #[test]
    fn read_dpi_and_polling() {
        let mut t = ScriptedTransport::new(vec![
            (vec![0x11, 0x01, 0x00, 0x00, 0x22, 0x01], reply(1, 0, 0, &[5, 1])),
            (vec![0x11, 0x01, 0x11, 0x05], reply(1, 0x11, 5, &[0x03, 0x20])),
            (vec![0x11, 0x01, 0x00, 0x00, 0x80, 0x60], reply(1, 0, 0, &[6, 0])),
            (vec![0x11, 0x01, 0x11, 0x06], reply(1, 0x11, 6, &[3])),
            (vec![0x11, 0x01, 0x00, 0x00, 0x10, 0x00], vec![0x11, 1, 0, 0, 0]),
            (vec![0x11, 0x01, 0x00, 0x00, 0x1B, 0x04], vec![0x11, 1, 0, 0, 0]),
        ]);
        let mut d = LogitechDriver::default();
        let r = d.connect_and_read(&mut t, &info()).expect("readout");
        assert_eq!(r.value("dpi"), Some(&json!(800.0)));
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
        assert!(r.values_verified);
    }
    #[test]
    fn error_frame_busy_maps() {
        let mut t = ScriptedTransport::new(vec![
            (vec![0x11, 0x01, 0x00, 0x00], reply(1, 0x8F, 0, &[0x05])),
        ]);
        let mut d = LogitechDriver::default();
        let r = d.connect_and_read(&mut t, &info());
        assert!(matches!(r, Err(ProtocolError::Busy(_))), "{r:?}");
    }
    #[test]
    fn score_ranges() {
        let d = LogitechDriver::default();
        assert_eq!(d.score(0x046D, 0xC52B, ""), Some(70));
        assert!(d.score(0x046D, 0xC547, "").unwrap() >= 30);
        assert_eq!(d.score(0x1532, 0x0091, ""), None);
    }
    #[test]
    fn write_dpi_uses_resolved_feature() {
        let mut t = ScriptedTransport::new(vec![
            (vec![0x11, 0x01, 0x00, 0x00, 0x22, 0x01], reply(1, 0, 0, &[5, 1])),
            (vec![0x11, 0x01, 0x21], reply(1, 0x21, 5, &[])),
        ]);
        let mut d = LogitechDriver::default();
        d.write_control(&mut t, "dpi", &json!(1600)).expect("write");
        assert!(t.features.iter().any(|f| f.contains(&0x06) && f.contains(&0x40)));
    }
}
