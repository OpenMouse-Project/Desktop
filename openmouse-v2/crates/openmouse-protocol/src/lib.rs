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
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static PACING_CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn set_pacing_cancelled(v: bool) {
    PACING_CANCELLED.store(v, Ordering::Relaxed);
}

pub fn is_pacing_cancelled() -> bool {
    PACING_CANCELLED.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PacingPolicy {
    pub min_write_gap: Duration,
    pub min_scan_gap: Duration,
}

impl PacingPolicy {
    pub const fn none() -> Self {
        Self { min_write_gap: Duration::ZERO, min_scan_gap: Duration::ZERO }
    }
    pub const fn compx_wireless() -> Self {
        Self {
            min_write_gap: Duration::from_millis(1000),
            min_scan_gap: Duration::from_millis(2000),
        }
    }
}

#[derive(Debug, Default)]
pub struct PacingState {
    pub last_write_completed: Option<Instant>,
    pub last_scan_completed: Option<Instant>,
    pub policy: PacingPolicy,
}

type PacingGateMap = HashMap<String, Arc<Mutex<PacingState>>>;

fn pacing_gates() -> &'static OnceLock<Mutex<PacingGateMap>> {
    static GATES: OnceLock<Mutex<PacingGateMap>> = OnceLock::new();
    &GATES
}

pub fn get_or_create_pacing_state(key: &str) -> Arc<Mutex<PacingState>> {
    let lock = pacing_gates().get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = lock.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(key.to_string()).or_default().clone()
}

pub fn with_write_gate<T, F>(key: &str, policy: PacingPolicy, cancel: &AtomicBool, f: F) -> Result<T, ProtocolError>
where
    F: FnOnce() -> Result<T, ProtocolError>,
{
    let state_arc = get_or_create_pacing_state(key);
    let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
    state.policy = policy;

    let now = Instant::now();
    let wait_duration = match state.last_write_completed {
        None => Duration::ZERO,
        Some(last) => policy.min_write_gap.checked_sub(now.duration_since(last)).unwrap_or(Duration::ZERO),
    };

    if !wait_duration.is_zero() {
        let chunk = Duration::from_millis(25);
        let mut remaining = wait_duration;
        while !remaining.is_zero() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ProtocolError::Timeout("cancelled".into()));
            }
            let sleep_time = remaining.min(chunk);
            drop(state);
            std::thread::sleep(sleep_time);
            state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            remaining = policy.min_write_gap.checked_sub(Instant::now().duration_since(state.last_write_completed.unwrap_or(Instant::now()))).unwrap_or(Duration::ZERO);
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ProtocolError::Timeout("cancelled".into()));
    }

    let res = f();
    state.last_write_completed = Some(Instant::now());
    res
}

pub fn wait_scan_gate(key: &str, policy: PacingPolicy, cancel: &AtomicBool) -> Result<(), ProtocolError> {
    let state_arc = get_or_create_pacing_state(key);
    let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
    state.policy = policy;

    let now = Instant::now();
    let scan_wait = match state.last_scan_completed {
        None => Duration::ZERO,
        Some(last) => policy.min_scan_gap.checked_sub(now.duration_since(last)).unwrap_or(Duration::ZERO),
    };
    let write_wait = match state.last_write_completed {
        None => Duration::ZERO,
        Some(last) => policy.min_write_gap.checked_sub(now.duration_since(last)).unwrap_or(Duration::ZERO),
    };
    let wait_duration = std::cmp::max(scan_wait, write_wait);

    if !wait_duration.is_zero() {
        let chunk = Duration::from_millis(25);
        let mut remaining = wait_duration;
        while !remaining.is_zero() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ProtocolError::Timeout("cancelled".into()));
            }
            let sleep_time = remaining.min(chunk);
            drop(state);
            std::thread::sleep(sleep_time);
            state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let sw = match state.last_scan_completed {
                None => Duration::ZERO,
                Some(last) => policy.min_scan_gap.checked_sub(now.duration_since(last)).unwrap_or(Duration::ZERO),
            };
            let ww = match state.last_write_completed {
                None => Duration::ZERO,
                Some(last) => policy.min_write_gap.checked_sub(now.duration_since(last)).unwrap_or(Duration::ZERO),
            };
            remaining = std::cmp::max(sw, ww);
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ProtocolError::Timeout("cancelled".into()));
    }

    state.last_scan_completed = Some(Instant::now());
    Ok(())
}

pub trait HidTransport: Send {
    fn feature(&mut self, payload: &[u8]) -> Result<Vec<u8>, ProtocolError>;
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, ProtocolError>;
    fn set_feature(&mut self, payload: &[u8]) -> Result<(), ProtocolError>;
    fn output(&mut self, payload: &[u8]) -> Result<(), ProtocolError>;
    fn input(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError>;
    fn declared_feature_len(&self, _report_id: u8) -> Option<usize> { None }
    fn set_pacing_policy(&mut self, _policy: PacingPolicy) {}
    fn pace_scan(&mut self) -> Result<(), ProtocolError> { Ok(()) }
    fn is_invalidated(&self) -> bool { false }
}

pub struct GroupTransport(pub std::sync::Arc<openmouse_hid::Group>);

fn map_err(e: openmouse_hid::HidError) -> ProtocolError {
    match e {
        openmouse_hid::HidError::PermissionDenied(msg) => ProtocolError::PermissionDenied(msg),
        openmouse_hid::HidError::Disconnected(msg) => ProtocolError::Disconnected(msg),
        openmouse_hid::HidError::Timeout(msg) => ProtocolError::Timeout(msg),
        openmouse_hid::HidError::Busy(msg) => ProtocolError::Busy(msg),
        openmouse_hid::HidError::InvalidReportSize(msg) => ProtocolError::Protocol(msg),
        openmouse_hid::HidError::UndeclaredReport(msg) => ProtocolError::Protocol(msg),
        openmouse_hid::HidError::OwnershipHeld(msg) => ProtocolError::PermissionDenied(msg),
        openmouse_hid::HidError::Transport(msg) => ProtocolError::Transport(msg),
    }
}

impl GroupTransport {
    fn get_policy(&self) -> PacingPolicy {
        let state_arc = get_or_create_pacing_state(&self.0.key);
        let state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
        state.policy
    }
}

impl HidTransport for GroupTransport {
    fn feature(&mut self, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
        let key = self.0.key.clone();
        let policy = self.get_policy();
        let group = self.0.clone();
        let payload = payload.to_vec();
        with_write_gate(&key, policy, &PACING_CANCELLED, || {
            group.send_feature_checked(&payload).map_err(map_err)
        })
    }
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, ProtocolError> {
        self.0.get_feature_checked(report_id, len).map_err(map_err)
    }
    fn set_feature(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        let key = self.0.key.clone();
        let policy = self.get_policy();
        let group = self.0.clone();
        let payload = payload.to_vec();
        with_write_gate(&key, policy, &PACING_CANCELLED, || {
            group.set_feature_checked(&payload).map_err(map_err)
        })
    }
    fn output(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        let key = self.0.key.clone();
        let policy = self.get_policy();
        let group = self.0.clone();
        let payload = payload.to_vec();
        with_write_gate(&key, policy, &PACING_CANCELLED, || {
            group.write_output_checked(&payload).map_err(map_err)
        })
    }
    fn input(&mut self, timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError> {
        let mut buf = vec![0u8; 256];
        match self.0.read_report_checked(&mut buf, timeout_ms as i32).map_err(map_err) {
            Ok(n) => { buf.truncate(n); Ok(Some(buf)) }
            Err(ProtocolError::Timeout(_)) => Ok(None),
            Err(ProtocolError::Transport(ref msg)) if msg.contains("0-byte") || msg.contains("no split") => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn declared_feature_len(&self, report_id: u8) -> Option<usize> {
        self.0.declared_feature_len(report_id)
    }
    fn set_pacing_policy(&mut self, policy: PacingPolicy) {
        let state_arc = get_or_create_pacing_state(&self.0.key);
        let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
        state.policy = policy;
    }
    fn pace_scan(&mut self) -> Result<(), ProtocolError> {
        let policy = self.get_policy();
        wait_scan_gate(&self.0.key, policy, &PACING_CANCELLED)
    }
    fn is_invalidated(&self) -> bool {
        self.0.is_invalidated()
    }
}

pub trait DeviceDriver: Send {
    fn name(&self) -> &str;
    fn brand(&self) -> &str;
    fn is_keyboard(&self) -> bool { false }
    fn requires_hid_open(&self) -> bool { true }
    fn score(&self, vid: u16, pid: u16, product: &str) -> Option<u32>;
    fn connect_and_read(&mut self, transport: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> Result<DeviceReadout, ProtocolError>;
    fn read_control_back(&mut self, transport: &mut dyn HidTransport, control_id: &str, base: &DeviceReadout) -> Result<DeviceReadout, ProtocolError> {
        let _ = control_id;
        let (vid, pid) = DeviceKey::parse(base.key.as_str()).unwrap_or((0, 0));
        let info = openmouse_hid::DeviceInfo { vid, pid, product: Some(base.name.clone()), path: String::new(), usage_page: 1, usage: 2 };
        self.connect_and_read(transport, &info)
    }
    fn write_control(&mut self, transport: &mut dyn HidTransport, control_id: &str, value: &Value) -> Result<(), ProtocolError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    #[test]
    fn pacing_gate_serializes_and_enforces_post_transfer_gap() {
        let key = "test_device_pacing";
        let policy = PacingPolicy {
            min_write_gap: Duration::from_millis(40),
            min_scan_gap: Duration::ZERO,
        };
        set_pacing_cancelled(false);

        let _start_time = Instant::now();
        let end1 = Arc::new(Mutex::new(None));
        let start2 = Arc::new(Mutex::new(None));

        let k1 = key.to_string();
        let end1_c = end1.clone();
        let h1 = std::thread::spawn(move || {
            with_write_gate(&k1, policy, &PACING_CANCELLED, || {
                std::thread::sleep(Duration::from_millis(15));
                Ok(())
            }).unwrap();
            *end1_c.lock().unwrap() = Some(Instant::now());
        });

        std::thread::sleep(Duration::from_millis(5));

        let k2 = key.to_string();
        let start2_c = start2.clone();
        let h2 = std::thread::spawn(move || {
            with_write_gate(&k2, policy, &PACING_CANCELLED, || {
                *start2_c.lock().unwrap() = Some(Instant::now());
                std::thread::sleep(Duration::from_millis(15));
                Ok(())
            }).unwrap();
        });

        h1.join().unwrap();
        h2.join().unwrap();

        let e1 = end1.lock().unwrap().expect("end1");
        let s2 = start2.lock().unwrap().expect("start2");

        let gap = s2.duration_since(e1);
        assert!(gap >= Duration::from_millis(35), "Expected start2 to be at least 35ms after end1, got {gap:?}");
    }
}
