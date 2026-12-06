pub mod engines;
pub mod mock;
pub mod spec;
pub mod registry;
pub mod types;

pub mod drivers;

pub use mock::{MockSpec, ScriptedTransport, mock_devices_from_env, mock_readouts, parse_mock_env};
pub use registry::DriverRegistry;
pub use types::{ChoiceOption, ControlKind, ControlSpec, DeviceKey, DeviceReadout, DpiStage, ProtocolError, ProtocolResult};

use serde_json::Value;

pub trait HidTransport: Send {
    fn feature(&mut self, payload: &[u8]) -> Result<Vec<u8>, ProtocolError>;
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, ProtocolError>;
    fn set_feature(&mut self, payload: &[u8]) -> Result<(), ProtocolError>;
    fn output(&mut self, payload: &[u8]) -> Result<(), ProtocolError>;
    fn input(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError>;
}

pub struct GroupTransport(pub std::sync::Arc<openmouse_hid::Group>);

fn map_err(e: String) -> ProtocolError {
    if e == openmouse_hid::BUSY_ERROR { ProtocolError::Busy(e) } else { ProtocolError::Transport(e) }
}

impl HidTransport for GroupTransport {
    fn feature(&mut self, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
        self.0.send_feature(payload).map_err(map_err)
    }
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, ProtocolError> {
        self.0.get_feature(report_id, len).map_err(map_err)
    }
    fn set_feature(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        self.0.set_feature(payload).map_err(map_err)
    }
    fn output(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        self.0.write_output(payload).map_err(map_err)
    }
    fn input(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError> {
        let mut buf = vec![0u8; 256];
        match self.0.read_report(&mut buf, timeout_ms as i32) {
            Ok(n) => { buf.truncate(n); Ok(Some(buf)) }
            Err(e) if e.contains("0-byte") || e.contains("no split") => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }
}

pub trait DeviceDriver: Send {
    fn name(&self) -> &str;
    fn brand(&self) -> &str;
    fn is_keyboard(&self) -> bool { false }
    fn score(&self, vid: u16, pid: u16, product: &str) -> Option<u32>;
    fn connect_and_read(&mut self, transport: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> Result<DeviceReadout, ProtocolError>;
    /// Targeted post-write verification for one control. Default: full read.
    fn read_control_back(&mut self, transport: &mut dyn HidTransport, control_id: &str, base: &DeviceReadout) -> Result<DeviceReadout, ProtocolError> {
        let _ = control_id;
        let (vid, pid) = DeviceKey::parse(base.key.as_str()).unwrap_or((0, 0));
        let info = openmouse_hid::DeviceInfo { vid, pid, product: Some(base.name.clone()), path: String::new(), usage_page: 1, usage: 2 };
        self.connect_and_read(transport, &info)
    }
    fn write_control(&mut self, transport: &mut dyn HidTransport, control_id: &str, value: &Value) -> Result<(), ProtocolError>;
}
