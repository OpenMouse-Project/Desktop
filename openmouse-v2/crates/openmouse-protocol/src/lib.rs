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
    pub next_earliest: Option<Instant>,
    pub fast_stall_used: bool,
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

fn write_wait_remaining(state: &PacingState, policy: PacingPolicy, now: Instant) -> Duration {
    let write_wait = match state.last_write_completed {
        None => Duration::ZERO,
        Some(last) => policy
            .min_write_gap
            .checked_sub(now.duration_since(last))
            .unwrap_or(Duration::ZERO),
    };
    let stall_wait = match state.next_earliest {
        None => Duration::ZERO,
        Some(until) => until.checked_duration_since(now).unwrap_or(Duration::ZERO),
    };
    std::cmp::max(write_wait, stall_wait)
}

pub fn with_write_gate<T, F>(key: &str, policy: PacingPolicy, cancel: &AtomicBool, f: F) -> Result<T, ProtocolError>
where
    F: FnOnce() -> Result<T, ProtocolError>,
{
    let state_arc = get_or_create_pacing_state(key);
    let mut state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
    state.policy = policy;

    let mut remaining = write_wait_remaining(&state, policy, Instant::now());

    if !remaining.is_zero() {
        let chunk = Duration::from_millis(25);
        while !remaining.is_zero() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ProtocolError::Timeout("cancelled".into()));
            }
            let sleep_time = remaining.min(chunk);
            drop(state);
            std::thread::sleep(sleep_time);
            state = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            remaining = write_wait_remaining(&state, policy, Instant::now());
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ProtocolError::Timeout("cancelled".into()));
    }

    let started = Instant::now();
    let res = f();
    let elapsed = started.elapsed();

    // Instant USB EP0 STALL (EPIPE in < 50 ms) means the dongle rejected the
    // request at USB EP0 without queuing a 2.4 GHz radio transaction (measured
    // deterministically on Beken/CompX 1d57:fa60 for SET_FEATURE 0xA0 right
    // after a GET_FEATURE). Allow ONE 80 ms STALL-clear retry without
    // overwriting `last_write_completed` so every two ACCEPTED wire writes
    // strictly stay >= `min_write_gap` apart while avoiding a 1000 ms double-stall.
    let is_fast_epipe = matches!(
        &res,
        Err(ProtocolError::Transport(msg))
            if (msg.contains("Broken pipe") || msg.contains("EPIPE"))
                && elapsed < Duration::from_millis(50)
    );
    if is_fast_epipe && !state.fast_stall_used && !policy.min_write_gap.is_zero() {
        state.fast_stall_used = true;
        state.next_earliest = Some(Instant::now() + Duration::from_millis(80));
    } else {
        state.fast_stall_used = false;
        state.next_earliest = None;
        state.last_write_completed = Some(Instant::now());
    }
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
    /// Optional fast Phase-1 discovery: reads primary controls (e.g. DPI + passive battery)
    /// immediately and returns `(readout, needs_enrichment)` so the device becomes interactive
    /// in ~100 ms while secondary reports load incrementally in the background.
    fn connect_fast(&mut self, transport: &mut dyn HidTransport, info: &openmouse_hid::DeviceInfo) -> Result<(DeviceReadout, bool), ProtocolError> {
        Ok((self.connect_and_read(transport, info)?, false))
    }
    /// Perform one incremental enrichment step after `connect_fast`.
    /// Returns `(updated_readout, more_pending)` so the engine can yield to user writes between steps.
    fn enrich_step(&mut self, _transport: &mut dyn HidTransport, base: &DeviceReadout) -> Result<(DeviceReadout, bool), ProtocolError> {
        Ok((base.clone(), false))
    }
    /// Non-blocking / short passive input drain (e.g. CompX 0x03 battery/model stream).
    /// Returns `Some(updated_readout)` when passive telemetry updated state.
    fn poll_passive(&mut self, _transport: &mut dyn HidTransport, _base: &DeviceReadout) -> Result<Option<DeviceReadout>, ProtocolError> {
        Ok(None)
    }
    /// Invalidate cached device report state (called on wake from sleep or resume).
    fn invalidate_cache(&mut self) {}
    /// Suggested post-write settle delay before read-back verification.
    /// Wireless drivers whose transport already enforces write pacing can return 0.
    fn post_write_settle_ms(&self) -> u64 { 150 }
    fn read_control_back(&mut self, transport: &mut dyn HidTransport, control_id: &str, base: &DeviceReadout) -> Result<DeviceReadout, ProtocolError> {
        let _ = control_id;
        let (vid, pid) = DeviceKey::parse(base.key.as_str()).unwrap_or((0, 0));
        let info = openmouse_hid::DeviceInfo { vid, pid, product: Some(base.name.clone()), path: String::new(), usage_page: 1, usage: 2 };
        self.connect_and_read(transport, &info)
    }
    /// Read back multiple controls after a batched write, avoiding redundant hardware queries
    /// when multiple controls share one report (e.g. CompX 0x04 or 0x05).
    fn read_controls_back(&mut self, transport: &mut dyn HidTransport, control_ids: &[String], base: &DeviceReadout) -> Result<DeviceReadout, ProtocolError> {
        let mut current = base.clone();
        for cid in control_ids {
            current = self.read_control_back(transport, cid, &current)?;
        }
        Ok(current)
    }
    fn write_control(&mut self, transport: &mut dyn HidTransport, control_id: &str, value: &Value) -> Result<(), ProtocolError>;
    /// Write multiple controls in one operation, coalescing controls that share a single HID report.
    fn write_batch(&mut self, transport: &mut dyn HidTransport, edits: &[(String, Value)]) -> Result<(), ProtocolError> {
        for (cid, val) in edits {
            self.write_control(transport, cid, val)?;
        }
        Ok(())
    }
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

    #[test]
    fn pacing_gate_allows_one_fast_epipe_recovery_and_paces_second() {
        let key = "test_fast_epipe_recovery";
        let policy = PacingPolicy {
            min_write_gap: Duration::from_millis(250),
            min_scan_gap: Duration::ZERO,
        };
        set_pacing_cancelled(false);

        // 1. Accepted write at t=0.
        with_write_gate(key, policy, &PACING_CANCELLED, || Ok(())).unwrap();
        let t_ok1 = Instant::now();

        // 2. Next attempt waits 250 ms, then gets an instant EP0 EPIPE STALL.
        let r1: Result<(), ProtocolError> = with_write_gate(key, policy, &PACING_CANCELLED, || {
            Err(ProtocolError::Transport("ioctl (SFEATURE): Broken pipe".into()))
        });
        assert!(r1.is_err());
        let t_epipe1 = Instant::now();
        assert!(t_epipe1.duration_since(t_ok1) >= Duration::from_millis(230));

        // 3. Fast recovery retry runs in ~80 ms (NOT another 250 ms!) and succeeds.
        with_write_gate(key, policy, &PACING_CANCELLED, || Ok(())).unwrap();
        let t_ok2 = Instant::now();
        let recovery_gap = t_ok2.duration_since(t_epipe1);
        assert!(
            recovery_gap >= Duration::from_millis(70) && recovery_gap < Duration::from_millis(200),
            "expected ~80 ms fast EPIPE recovery, got {recovery_gap:?}"
        );

        // 4. Two consecutive EPIPEs: 2nd one must fall back to full 250 ms pacing!
        let _: Result<(), ProtocolError> = with_write_gate(key, policy, &PACING_CANCELLED, || {
            Err(ProtocolError::Transport("Broken pipe".into()))
        });
        let _: Result<(), ProtocolError> = with_write_gate(key, policy, &PACING_CANCELLED, || {
            Err(ProtocolError::Transport("Broken pipe".into()))
        });
        let t_epipe2 = Instant::now();
        with_write_gate(key, policy, &PACING_CANCELLED, || Ok(())).unwrap();
        let after_second = Instant::now().duration_since(t_epipe2);
        assert!(
            after_second >= Duration::from_millis(230),
            "2nd consecutive EPIPE must enforce full min_write_gap, got {after_second:?}"
        );
    }
}
