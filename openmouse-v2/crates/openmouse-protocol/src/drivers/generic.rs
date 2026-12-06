use crate::drivers::json;
use crate::types::{ControlSpec, DeviceKey, DeviceReadout, ProtocolError, ProtocolResult};
use crate::{DeviceDriver, HidTransport};
use serde_json::Value;

pub struct GenericMouseDriver;

impl DeviceDriver for GenericMouseDriver {
    fn name(&self) -> &str { "generic" }
    fn brand(&self) -> &str { "Generic" }
    fn requires_hid_open(&self) -> bool { false }
    fn score(&self, _vid: u16, _pid: u16, _product: &str) -> Option<u32> { Some(10) }
    fn connect_and_read(&mut self, _t: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> ProtocolResult<DeviceReadout> {
        let mut r = DeviceReadout::new(DeviceKey::from_vid_pid(info.vid, info.pid),
            info.product.clone().unwrap_or_else(|| "Generic mouse".into()), "Generic", "generic", false);
        r.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", 800.0, 50.0, 6400.0, 50.0).with_unit("DPI").with_write_only(),
            ControlSpec::choice("polling_rate", "Polling rate", "Sensor", json!(1000),
                [125u64, 250, 500, 1000].iter().map(|v| (json!(v), format!("{v} Hz"))).collect()).with_write_only(),
        ];
        Ok(r.finish())
    }
    fn write_control(&mut self, _t: &mut dyn HidTransport, control_id: &str, _value: &Value) -> ProtocolResult<()> {
        Err(ProtocolError::Unsupported(format!("generic driver cannot write {control_id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::ScriptedTransport;
    #[test]
    fn generic_scores_ten_and_reads_without_transport() {
        let mut d = GenericMouseDriver;
        assert_eq!(d.score(1, 2, "x"), Some(10));
        let info = openmouse_hid::DeviceInfo { vid: 0x1234, pid: 0x5678, product: None, path: "p".into(), usage_page: 1, usage: 2 };
        let mut t = ScriptedTransport::default();
        let r = d.connect_and_read(&mut t, &info).expect("readout");
        assert!(!r.values_verified);
        assert!(r.control("dpi").is_some());
        assert!(matches!(d.write_control(&mut t, "dpi", &json!(800)), Err(ProtocolError::Unsupported(_))));
    }
}
