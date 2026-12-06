use crate::drivers::{f64_of, json, u64_of};
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

pub const REPORT_LEN: usize = 90;
pub const STATUS_NEW: u8 = 0x00;
pub const STATUS_BUSY: u8 = 0x01;
pub const STATUS_SUCCESS: u8 = 0x02;
pub const STATUS_FAILURE: u8 = 0x03;
pub const STATUS_TIMEOUT: u8 = 0x04;
pub const STATUS_UNSUPPORTED: u8 = 0x05;

pub const CLASS_LED: u8 = 0x02;
pub const CLASS_POWER: u8 = 0x03;
pub const CLASS_DPI: u8 = 0x04;
pub const CLASS_POLLING: u8 = 0x07;

pub const POLLING_RATES: [u64; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn build_report(tx: u8, class: u8, id: u8, args: &[u8]) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[1] = tx;
    r[5] = args.len().min(80) as u8;
    r[6] = class;
    r[7] = id;
    let n = args.len().min(80);
    r[8..8 + n].copy_from_slice(&args[..n]);
    r[88] = r[2..88].iter().fold(0u8, |acc, b| acc ^ *b);
    r
}

pub fn crc_ok(report: &[u8]) -> bool {
    report.len() >= 89 && report[2..88].iter().fold(0u8, |a, b| a ^ *b) == report[88]
}

#[derive(Debug, Clone, PartialEq)]
pub struct RazerReply { pub status: u8, pub args: Vec<u8> }

pub fn parse_report(report: &[u8]) -> ProtocolResult<RazerReply> {
    if report.len() < REPORT_LEN { return Err(ProtocolError::Protocol(format!("razer reply short: {} bytes", report.len()))); }
    if !crc_ok(report) { return Err(ProtocolError::Protocol("razer crc mismatch".into())); }
    Ok(RazerReply { status: report[0], args: report[8..88].to_vec() })
}

fn status_error(status: u8) -> Option<ProtocolError> {
    match status {
        STATUS_SUCCESS => None,
        STATUS_BUSY => Some(ProtocolError::Busy("razer device busy".into())),
        STATUS_TIMEOUT => Some(ProtocolError::Timeout("razer timeout".into())),
        STATUS_UNSUPPORTED => Some(ProtocolError::Unsupported("razer command unsupported".into())),
        STATUS_FAILURE => Some(ProtocolError::Protocol("razer failure status".into())),
        other => Some(ProtocolError::Protocol(format!("razer unknown status {other:#x}"))),
    }
}

#[derive(Debug, Clone)]
pub struct RazerDriver { tx: u8, settle_ms: u64 }

impl Default for RazerDriver { fn default() -> Self { Self { tx: 0x1F, settle_ms: 2 } } }

impl RazerDriver {
    fn transact(&mut self, t: &mut dyn HidTransport, class: u8, id: u8, args: &[u8]) -> ProtocolResult<RazerReply> {
        self.tx = self.tx.wrapping_add(1);
        let expected_tx = self.tx;
        let req90 = build_report(expected_tx, class, id, args);
        let mut req91 = vec![0x00];
        req91.extend_from_slice(&req90);
        t.set_feature(&req91)?;
        if self.settle_ms > 0 && !cfg!(test) {
            std::thread::sleep(std::time::Duration::from_millis(self.settle_ms));
        }
        let reply91 = t.get_feature(0x00, 91)?;
        let reply = if reply91.len() == 91 && reply91[0] == 0x00 {
            &reply91[1..]
        } else {
            &reply91
        };
        if reply.len() < REPORT_LEN { return Err(ProtocolError::Protocol(format!("razer reply short: {} bytes", reply.len()))); }
        if reply[1] != expected_tx || reply[6] != class || reply[7] != id {
            return Err(ProtocolError::Protocol("razer reply correlation mismatch".into()));
        }
        let parsed = parse_report(reply)?;
        if let Some(e) = status_error(parsed.status) { return Err(e); }
        Ok(parsed)
    }
}

impl DeviceDriver for RazerDriver {
    fn name(&self) -> &str { "razer" }
    fn brand(&self) -> &str { "Razer" }
    fn score(&self, vid: u16, _pid: u16, _product: &str) -> Option<u32> {
        if vid == 0x1532 { Some(80) } else { None }
    }
    fn connect_and_read(&mut self, t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "Razer device".into()), "Razer", "razer", false);
        let dpi = match self.transact(t, CLASS_DPI, 0x04, &[]) {
            Ok(rep) => Ok(rep),
            Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
            Err(e) => Err(e),
        };
        let polling = match self.transact(t, CLASS_POLLING, 0x01, &[]) {
            Ok(rep) => Ok(rep),
            Err(e @ (ProtocolError::Disconnected(_) | ProtocolError::PermissionDenied(_))) => return Err(e),
            Err(e) => Err(e),
        };
        let dpi_val = dpi.as_ref().ok()
            .and_then(|rep| if rep.args.len() >= 2 { Some(u16::from_be_bytes([rep.args[0], rep.args[1]]) as f64) } else { None })
            .unwrap_or(800.0);
        let polling_val = polling.as_ref().ok()
            .and_then(|rep| rep.args.first().and_then(|c| POLLING_RATES.get(*c as usize).copied()))
            .unwrap_or(1000);
        r.values_verified = dpi.is_ok() && polling.is_ok();
        r.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", dpi_val, 50.0, 25600.0, 50.0).with_unit("DPI"),
            ControlSpec::choice("polling_rate", "Polling rate", "Sensor", json!(polling_val),
                POLLING_RATES.iter().map(|v| (json!(v), format!("{v} Hz"))).collect()),
            ControlSpec::toggle("led", "LED", "Lighting", true),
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
                    return Err(ProtocolError::Protocol("invalid DPI value".into()));
                }
                let u = dpi as u16;
                let [hi, lo] = u.to_be_bytes();
                let args = &[0x01, hi, lo, hi, lo, 0, 0];
                self.transact(t, CLASS_DPI, 0x05, args)?;
                Ok(())
            }
            "polling_rate" => {
                let hz = u64_of(value).ok_or_else(|| ProtocolError::Protocol("polling not numeric".into()))?;
                let pos = POLLING_RATES.iter().position(|r| *r == hz)
                    .ok_or_else(|| ProtocolError::Unsupported(format!("polling {hz}")))?;
                self.transact(t, CLASS_POLLING, 0x02, &[pos as u8])?;
                Ok(())
            }
            "led" => {
                let on = value.as_bool().ok_or_else(|| ProtocolError::Protocol("led not bool".into()))?;
                self.transact(t, CLASS_LED, 0x03, &[u8::from(on)])?;
                Ok(())
            }
            other => Err(ProtocolError::Unsupported(format!("razer cannot write {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;

    fn success_reply(tx: u8, class: u8, id: u8, args: &[u8]) -> Vec<u8> {
        let mut r = build_report(tx, class, id, args);
        r[0] = STATUS_SUCCESS;
        let mut rep91 = vec![0x00];
        rep91.extend_from_slice(&r);
        rep91
    }
    #[test]
    fn build_and_crc_roundtrip() {
        let r = build_report(0x20, CLASS_DPI, 0x05, &[0x03, 0x20]);
        assert_eq!(r.len(), 90);
        assert_eq!(r[6], CLASS_DPI);
        assert!(crc_ok(&r));
    }
    #[test]
    fn read_dpi_and_polling() {
        let mut t = ScriptedTransport::default();
        let reply_dpi = success_reply(0x20, CLASS_DPI, 0x04, &[0x03, 0x20]);
        let reply_poll = success_reply(0x21, CLASS_POLLING, 0x01, &[0x03]);
        let mut req_dpi91 = vec![0x00];
        req_dpi91.extend_from_slice(&build_report(0x20, CLASS_DPI, 0x04, &[]));
        let mut req_poll91 = vec![0x00];
        req_poll91.extend_from_slice(&build_report(0x21, CLASS_POLLING, 0x01, &[]));

        t.add_set_feature(req_dpi91);
        t.add_get_feature(0x00, 91, reply_dpi);
        t.add_set_feature(req_poll91);
        t.add_get_feature(0x00, 91, reply_poll);

        let mut d = RazerDriver { tx: 0x1F, settle_ms: 0 };
        let info = openmouse_hid::DeviceInfo { vid: 0x1532, pid: 1, product: Some("Razer".into()), path: "p".into(), usage_page: 1, usage: 2 };
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert!(r.values_verified);
        assert_eq!(r.value("dpi"), Some(&json!(800.0)));
        assert_eq!(r.value("polling_rate"), Some(&json!(1000)));
    }
    #[test]
    fn score_declaring_only_higher() {
        let d = RazerDriver::default();
        assert_eq!(d.score(0x1532, 1, "Mouse"), Some(80));
        assert_eq!(d.score(0x046d, 1, "Mouse"), None);
    }
}
