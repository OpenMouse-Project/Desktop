pub mod descriptor;
pub mod routing;

use parking_lot::Mutex;
use routing::{group_key, is_declaring_only, rank_splits, SplitInfo};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

pub const BUSY_ERROR: &str = "This device is already busy with another request. Try again in a moment.";

pub use descriptor::{ReportDesc, ReportKind};
pub use routing::RouteState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub vid: u16, pub pid: u16,
    pub product: Option<String>, pub path: String,
    pub usage_page: u16, pub usage: u16,
}

#[derive(Debug, Clone)]
pub struct Report { pub split: String, pub data: Vec<u8> }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WireDirection { In, Out, FeatureIn, FeatureOut }

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WirePacket {
    pub timestamp_ms: u64,
    pub device_key: String,
    pub direction: WireDirection,
    pub report_id: u8,
    pub bytes: Vec<u8>,
}

pub type WireTapFn = Arc<dyn Fn(WirePacket) + Send + Sync>;

static WIRE_TAP: std::sync::OnceLock<Mutex<Option<WireTapFn>>> = std::sync::OnceLock::new();

pub fn register_wire_tap(f: WireTapFn) {
    let slot = WIRE_TAP.get_or_init(|| Mutex::new(None));
    *slot.lock() = Some(f);
}

pub fn clear_wire_tap() {
    if let Some(slot) = WIRE_TAP.get() {
        *slot.lock() = None;
    }
}

fn wire_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn emit_wire(device_key: &str, direction: WireDirection, bytes: &[u8]) {
    let Some(slot) = WIRE_TAP.get() else { return };
    let guard = slot.lock();
    let Some(cb) = &*guard else { return };
    cb(WirePacket {
        timestamp_ms: wire_now(),
        device_key: device_key.to_string(),
        direction,
        report_id: bytes.first().copied().unwrap_or(0),
        bytes: bytes.to_vec(),
    });
}

/// Handle to the shared HidApi. try_lock only: contention is BUSY_ERROR.
pub struct HidApiHandle { inner: Mutex<hidapi::HidApi> }

impl HidApiHandle {
    pub fn new() -> Result<Self, String> {
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        api.set_open_exclusive(false);
        Ok(Self { inner: Mutex::new(api) })
    }
    pub fn with<T>(&self, f: impl FnOnce(&hidapi::HidApi) -> Result<T, String>) -> Result<T, String> {
        let guard = self.inner.try_lock().ok_or_else(|| BUSY_ERROR.to_string())?;
        f(&guard)
    }
}

pub fn enumerate_devices() -> Vec<DeviceInfo> {
    let Ok(api) = hidapi::HidApi::new() else { return Vec::new() };
    #[cfg(target_os = "macos")]
    api.set_open_exclusive(false);
    api.device_list().map(|d| DeviceInfo {
        vid: d.vendor_id(), pid: d.product_id(),
        product: d.product_string().map(str::to_string),
        path: d.path().to_string_lossy().into_owned(),
        usage_page: d.usage_page(), usage: d.usage(),
    }).collect()
}

struct SplitDev { info: SplitInfo, device: Mutex<hidapi::HidDevice> }

type LastReport = Option<(String, Vec<u8>, Instant)>;

pub struct Group {
    pub key: String, pub vid: u16, pub pid: u16,
    splits: Vec<Arc<SplitDev>>,
    stop: Arc<AtomicBool>,
    readers: Mutex<Vec<std::thread::Thread>>,
    route: Arc<Mutex<routing::RouteState>>,
    last: Arc<Mutex<LastReport>>,
    report_rx: Mutex<Option<mpsc::Receiver<Report>>>,
}

/// Blocking is safe: readers hold the lock only across a 10 ms read_timeout.
fn lock_dev(dev: &SplitDev) -> Option<parking_lot::MutexGuard<'_, hidapi::HidDevice>> {
    Some(dev.device.lock())
}
impl Group {
    pub fn split_infos(&self) -> Vec<SplitInfo> { self.splits.iter().map(|s| s.info.clone()).collect() }

    fn empty(vid: u16, pid: u16) -> Self {
        Self { key: group_key(vid, pid), vid, pid, splits: Vec::new(),
               stop: Arc::new(AtomicBool::new(false)), readers: Mutex::new(Vec::new()),
               route: Arc::new(Mutex::new(routing::RouteState::default())),
               last: Arc::new(Mutex::new(None)), report_rx: Mutex::new(None) }
    }

    pub fn send_feature(&self, payload: &[u8]) -> Result<Vec<u8>, String> {
        if payload.is_empty() { return Err("empty feature payload".into()); }
        emit_wire(&self.key, WireDirection::FeatureOut, payload);
        let report_id = payload[0];
        let declaring_only = is_declaring_only(self.vid, self.pid);
        let infos = self.split_infos();
        let any_declaring = infos.iter().any(|s| !s.feature_lens.is_empty());
        let hinted = { let r = self.route.lock(); r.cached(report_id, payload.len()).cloned() };
        let attempts = self.route.lock().order_attempts(&infos, report_id, payload.len(), hinted.as_deref());
        let mut last_err: Option<String> = None;
        for info in attempts {
            if declaring_only && any_declaring && info.feature_lens.is_empty() { continue; }
            let Some(dev) = self.splits.iter().find(|s| s.info.id == info.id) else { continue };
            let Some(device) = lock_dev(dev) else { last_err = Some(BUSY_ERROR.into()); continue };
            if let Err(e) = device.send_feature_report(payload) { last_err = Some(e.to_string()); continue; }
            let len = info.feature_lens.iter().max().copied().unwrap_or_else(|| payload.len().max(64));
            let mut buf = vec![0u8; len.max(1)];
            buf[0] = report_id;
            match device.get_feature_report(&mut buf) {
                Ok(0) => { last_err = Some("0-byte feature read".into()); continue; }
                Ok(n) => {
                    let reply = buf[..n.min(buf.len())].to_vec();
                    emit_wire(&self.key, WireDirection::FeatureIn, &reply);
                    self.route.lock().record_reply(&info.id, report_id, payload, &reply);
                    return Ok(reply);
                }
                Err(e) => { last_err = Some(e.to_string()); continue; }
            }
        }
        Err(last_err.unwrap_or_else(|| BUSY_ERROR.to_string()))
    }

    /// buf[0] must carry the report id for hidapi.
    pub fn get_feature(&self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        let declaring_only = is_declaring_only(self.vid, self.pid);
        let infos = self.split_infos();
        let any_declaring = infos.iter().any(|s| !s.feature_lens.is_empty());
        let hinted = { let r = self.route.lock(); r.cached(report_id, len.max(1)).cloned() };
        let attempts = self.route.lock().order_attempts(&infos, report_id, len.max(1), hinted.as_deref());
        let mut last_err: Option<String> = None;
        for info in attempts {
            if declaring_only && any_declaring && info.feature_lens.is_empty() { continue; }
            let Some(dev) = self.splits.iter().find(|s| s.info.id == info.id) else { continue };
            let Some(device) = lock_dev(dev) else { last_err = Some(BUSY_ERROR.into()); continue };
            let declared = info.feature_lens.iter().max().copied().unwrap_or(0);
            let mut buf = vec![0u8; len.max(declared).max(1)];
            buf[0] = report_id;
            match device.get_feature_report(&mut buf) {
                Ok(0) => { last_err = Some("0-byte feature read".into()); continue; }
                Ok(n) => {
                    let reply = buf[..n.min(buf.len())].to_vec();
                    emit_wire(&self.key, WireDirection::FeatureIn, &reply);
                    self.route.lock().record_reply(&info.id, report_id, &[report_id], &reply);
                    return Ok(reply);
                }
                Err(e) => { last_err = Some(e.to_string()); continue; }
            }
        }
        Err(last_err.unwrap_or_else(|| BUSY_ERROR.to_string()))
    }
    /// No paired GET: 0x1d57 times out a GET right after a write.
    pub fn set_feature(&self, payload: &[u8]) -> Result<(), String> {
        if payload.is_empty() { return Err("empty feature payload".into()); }
        emit_wire(&self.key, WireDirection::FeatureOut, payload);
        let report_id = payload[0];
        let declaring_only = is_declaring_only(self.vid, self.pid);
        let infos = self.split_infos();
        let any_declaring = infos.iter().any(|s| !s.feature_lens.is_empty());
        let hinted = { let r = self.route.lock(); r.cached(report_id, payload.len()).cloned() };
        let attempts = self.route.lock().order_attempts(&infos, report_id, payload.len(), hinted.as_deref());
        let mut last_err: Option<String> = None;
        for info in attempts {
            if declaring_only && any_declaring && info.feature_lens.is_empty() { continue; }
            let Some(dev) = self.splits.iter().find(|s| s.info.id == info.id) else { continue };
            let Some(device) = lock_dev(dev) else { last_err = Some(BUSY_ERROR.into()); continue };
            match device.send_feature_report(payload) {
                Ok(()) => {
                    self.route.lock().record_send(&info.id, report_id, payload.len());
                    return Ok(());
                }
                Err(e) => { last_err = Some(e.to_string()); continue; }
            }
        }
        Err(last_err.unwrap_or_else(|| BUSY_ERROR.to_string()))
    }
    pub fn write_output(&self, bytes: &[u8]) -> Result<(), String> {
        let mut ok = false;
        let mut last_err = BUSY_ERROR.to_string();
        for dev in &self.splits {
            if let Some(device) = lock_dev(dev) {
                match device.write(bytes) { Ok(_) => { ok = true; emit_wire(&self.key, WireDirection::Out, bytes); }, Err(e) => last_err = e.to_string() }
            }
        }
        if ok { Ok(()) } else { Err(last_err) }
    }

    pub fn read_report(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, String> {
        let mut last_err = "no split produced a report".to_string();
        for dev in &self.splits {
            let Some(device) = lock_dev(dev) else { last_err = BUSY_ERROR.into(); continue };
            match device.read_timeout(buf, timeout_ms) {
                Ok(0) => { last_err = "0-byte read".into(); }
                Ok(n) => { emit_wire(&self.key, WireDirection::In, &buf[..n]); return Ok(n); }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(last_err)
    }

    pub fn try_recv_report(&self) -> Option<Report> {
        let rx = self.report_rx.lock();
        rx.as_ref().and_then(|r| r.try_recv().ok())
    }

    fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.readers.lock().iter() { t.unpark(); }
    }
}

pub fn backoff_ms(consecutive_errors: u32) -> u64 {
    const SCHEDULE: [u64; 7] = [50, 100, 200, 400, 800, 1600, 2000];
    if consecutive_errors == 0 { return 0; }
    SCHEDULE[(consecutive_errors - 1).min(6) as usize]
}

fn registry() -> &'static Mutex<HashMap<String, Arc<Group>>> {
    static REG: OnceLock<Mutex<HashMap<String, Arc<Group>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn registry_contains(key: &str) -> bool { registry().lock().contains_key(key) }

pub fn hid_open(vid: u16, pid: u16) -> Result<Arc<Group>, String> {
    let key = group_key(vid, pid);
    if let Some(g) = registry().lock().get(&key).cloned() { return Ok(g); }
    let found: Vec<DeviceInfo> = enumerate_devices().into_iter().filter(|d| d.vid == vid && d.pid == pid).collect();
    if found.is_empty() { return Err(format!("no HID device {key}")); }
    let raw: Vec<SplitInfo> = found.iter().map(|d| SplitInfo {
        id: d.path.clone(), usage_page: d.usage_page, usage: d.usage, feature_lens: Vec::new(),
    }).collect();
    let mut infos = rank_splits(&raw, None);
    {
        let mut seen = std::collections::HashSet::new();
        infos.retain(|s| seen.insert(s.id.clone()));
    }
    let handle = HidApiHandle::new()?;
    let (tx, rx) = mpsc::channel::<Report>();
    let mut group = Group::empty(vid, pid);
    group.report_rx = Mutex::new(Some(rx));
    for mut info in infos {
        let Ok(cpath) = CString::new(info.id.as_str()) else { continue };
        let device = match handle.with(|api| api.open_path(&cpath).map_err(|e| e.to_string())) { Ok(d) => d, Err(_) => continue };
        let mut lens = Vec::new();
        let mut buf = vec![0u8; 4096];
        if let Ok(n) = device.get_report_descriptor(&mut buf) {
            if n > 0 {
                if let Ok(reports) = descriptor::parse_descriptor(&buf[..n]) {
                    lens = reports.iter().filter(|r| r.kind == ReportKind::Feature).map(|r| r.buffer_len()).collect();
                }
            }
        }
        info.feature_lens = lens;
        group.splits.push(Arc::new(SplitDev { info, device: Mutex::new(device) }));
    }
    if group.splits.is_empty() { return Err(format!("could not open any split for {key}")); }
    let group = Arc::new(group);
    {
        let mut readers = group.readers.lock();
        for dev in &group.splits {
            let dev = dev.clone();
            let stop = group.stop.clone();
            let last = group.last.clone();
            let tx = tx.clone();
            let split_id = dev.info.id.clone();
            let group_key = group.key.clone();
            let spawned = std::thread::Builder::new().name(format!("hid-reader-{split_id}")).spawn(move || {
                let mut buf = [0u8; 64];
                let mut consecutive_errors: u32 = 0;
                let mut last_ok = Instant::now();
                while !stop.load(Ordering::SeqCst) {
                    if last_ok.elapsed() >= Duration::from_secs(2) {
                        std::thread::park_timeout(Duration::from_millis(100));
                        continue;
                    }
                    let Some(device) = dev.device.try_lock() else { std::thread::sleep(Duration::from_millis(2)); continue };
                    match device.read_timeout(&mut buf, 10) {
                        Ok(n) if n > 0 => {
                            consecutive_errors = 0;
                            last_ok = Instant::now();
                            let data = buf[..n].to_vec();
                            drop(device);
                            std::thread::sleep(Duration::from_millis(5));
                            let now = Instant::now();
                            let dup = {
                                let mut guard = last.lock();
                                let d = routing::is_duplicate(&guard, &split_id, &data, now);
                                if !d { *guard = Some((split_id.clone(), data.clone(), now)); }
                                d
                            };
                            if !dup { emit_wire(&group_key, WireDirection::In, &data); let _ = tx.send(Report { split: split_id.clone(), data }); }
                        }
                        Ok(_) => { drop(device); }
                        Err(e) => {
                            drop(device);
                            consecutive_errors += 1;
                            if consecutive_errors == 1 {
                                eprintln!("hid reader {split_id}: {e}");
                            }
                            std::thread::sleep(Duration::from_millis(backoff_ms(consecutive_errors)));
                        }
                    }
                }
            });
            if let Ok(h) = spawned { readers.push(h.thread().clone()); }
        }
    }
    registry().lock().insert(key, group.clone());
    Ok(group)
}

pub fn hid_close(key: &str) {
    let removed = registry().lock().remove(key);
    if let Some(g) = removed { g.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_error_on_contention() {
        let handle = HidApiHandle { inner: Mutex::new(hidapi::HidApi::new().expect("hidapi")) };
        let guard = handle.inner.try_lock().expect("first lock");
        let r = handle.with(|_| Ok::<(), String>(()));
        assert_eq!(r.unwrap_err(), BUSY_ERROR);
        drop(guard);
        assert!(handle.with(|_| Ok(())).is_ok());
    }
    #[test]
    fn hid_close_removes_from_registry() {
        let g = Arc::new(Group::empty(0x046d, 0xc547));
        registry().lock().insert(g.key.clone(), g);
        assert!(registry_contains("046d:c547"));
        hid_close("046d:c547");
        assert!(!registry_contains("046d:c547"));
        hid_close("ffff:ffff");
    }
    #[test]
    fn hid_wire_tap_captures_raw_bytes() {
        let packets = Arc::new(Mutex::new(Vec::new()));
        let cap = packets.clone();
        register_wire_tap(Arc::new(move |pkt| cap.lock().push(pkt)));
        let g = Group::empty(0x046D, 0xC547);
        let _ = g.send_feature(&[0x11, 0xFF, 0x00, 0x00, 1, 2]);
        clear_wire_tap();
        let got = packets.lock();
        assert!(got.iter().any(|p| p.direction == WireDirection::FeatureOut && p.bytes == vec![0x11, 0xFF, 0, 0, 1, 2] && p.device_key == "046d:c547"), "{got:?}");
    }

    #[test]
    fn backoff_schedule_escalates_and_caps() {
        assert_eq!(backoff_ms(0), 0);
        assert_eq!(backoff_ms(1), 50);
        assert_eq!(backoff_ms(2), 100);
        assert_eq!(backoff_ms(3), 200);
        assert_eq!(backoff_ms(6), 1600);
        assert_eq!(backoff_ms(7), 2000);
        assert_eq!(backoff_ms(99), 2000);
    }
    #[test]    fn empty_feature_payload_is_error_not_panic() {
        let g = Group::empty(0x046d, 0xc547);
        assert!(g.send_feature(&[]).is_err());
    }
}
