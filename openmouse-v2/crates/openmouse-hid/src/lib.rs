pub mod descriptor;
pub mod routing;
pub mod wake;

use parking_lot::Mutex;
use routing::{group_key, rank_splits, SplitInfo};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

pub const BUSY_ERROR: &str = "This device is already busy with another request. Try again in a moment.";

/// FIDO security-key usage page: never opened, like the browser WebHID blocklist.
pub const FIDO_USAGE_PAGE: u16 = 0xF1D0;

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HidError {
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("disconnected: {0}")]
    Disconnected(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("busy: {0}")]
    Busy(String),
    #[error("invalid report size: {0}")]
    InvalidReportSize(String),
    #[error("undeclared report: {0}")]
    UndeclaredReport(String),
    #[error("ownership held: {0}")]
    OwnershipHeld(String),
    #[error("transport error: {0}")]
    Transport(String),
}

pub fn classify_os_error(msg: &str) -> HidError {
    let lower = msg.to_lowercase();
    if lower.contains("permission") || lower.contains("access") || lower.contains("eacc") || lower.contains("denied") || lower.contains("eperm") {
        HidError::PermissionDenied(msg.to_string())
    } else if lower.contains("disconnect") || lower.contains("enodev") || lower.contains("not found") || lower.contains("no such device") || lower.contains("not open") || lower.contains("enxio") || lower.contains("eshutdown") || lower.contains("transport endpoint shutdown") {
        HidError::Disconnected(msg.to_string())
    } else if lower.contains("timeout") || lower.contains("timed out") || lower.contains("etimedout") {
        HidError::Timeout(msg.to_string())
    } else if lower.contains("busy") || lower.contains("resource busy") || lower.contains("ebusy") {
        HidError::Busy(msg.to_string())
    } else {
        // Note: EPIPE ("Broken pipe") on USB control transfers is a USB STALL
        // (rejected report/firmware state), NOT device disconnect; classify as
        // Transport so the handle stays open and healthy.
        HidError::Transport(msg.to_string())
    }
}

#[allow(dead_code)]
pub struct HidOwnerGuard(std::fs::File);

impl HidOwnerGuard {
    pub fn canonical_runtime_dir() -> std::path::PathBuf {
        let base = if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
            if !dir.is_empty() {
                std::path::PathBuf::from(dir)
            } else {
                Self::get_uid_runtime_dir().unwrap_or_else(std::env::temp_dir)
            }
        } else {
            Self::get_uid_runtime_dir().unwrap_or_else(std::env::temp_dir)
        };
        base.join("openmouse")
    }

    fn get_uid_runtime_dir() -> Option<std::path::PathBuf> {
        let uid_str = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in uid_str.lines() {
            if line.starts_with("Uid:") {
                let uid = line.split_whitespace().nth(1)?;
                let path = std::path::PathBuf::from(format!("/run/user/{uid}"));
                if path.exists() {
                    return Some(path);
                }
            }
        }
        None
    }

    pub fn try_acquire(dir: &std::path::Path) -> std::io::Result<Option<Self>> {
        std::fs::create_dir_all(dir)?;
        let lock_path = dir.join("hid-owner.lock");
        let mut file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        match file.try_lock() {
            Ok(()) => {
                Self::write_holder_metadata(&mut file);
                Ok(Some(Self(file)))
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }

    pub fn write_holder_metadata(file: &mut std::fs::File) {
        use std::io::{Seek, SeekFrom, Write};
        let exe_display = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = write!(file, "pid={}\nexe={exe_display}\n", std::process::id());
        let _ = file.flush();
    }

    pub fn describe_lock_file(path: &std::path::Path) -> Option<String> {
        let raw = std::fs::read_to_string(path).ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut pid = None;
        let mut exe = None;
        for line in trimmed.lines() {
            if let Some(v) = line.strip_prefix("pid=") {
                let v = v.trim();
                if !v.is_empty() {
                    pid = Some(v);
                }
            } else if let Some(v) = line.strip_prefix("exe=") {
                let v = v.trim();
                if !v.is_empty() {
                    exe = Some(v);
                }
            }
        }
        match (pid, exe) {
            (Some(p), Some(e)) => Some(format!("pid={p} ({e})")),
            (Some(p), None) => Some(format!("pid={p}")),
            _ => Some(trimmed.to_string()),
        }
    }

    pub fn describe_holder(dir: &std::path::Path) -> Option<String> {
        Self::describe_lock_file(&dir.join("hid-owner.lock"))
    }

    pub fn try_acquire_default() -> std::io::Result<Option<Self>> {
        Self::try_acquire(&Self::canonical_runtime_dir())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterfaceFilter {
    Auto,
    DeclaringFeatureReports,
    VendorOnly,
    AllNonFido,
}

pub fn read_sysfs_descriptor(hidraw_path: &str) -> Option<Vec<u8>> {
    if !hidraw_path.starts_with("/dev/hidraw") {
        return None;
    }
    let name = std::path::Path::new(hidraw_path).file_name()?.to_str()?;
    let path = format!("/sys/class/hidraw/{name}/device/report_descriptor");
    std::fs::read(path).ok()
}

pub use descriptor::{ParsedDescriptor, ReportDesc, ReportKind};
pub use routing::RouteState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub vid: u16, pub pid: u16,
    pub product: Option<String>, pub path: String,
    pub usage_page: u16, pub usage: u16,
}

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
    let cb = {
        let guard = slot.lock();
        let Some(cb) = &*guard else { return };
        cb.clone()
    };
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

pub struct Group {
    pub key: String, pub vid: u16, pub pid: u16,
    splits: Vec<Arc<SplitDev>>,
    route: Arc<Mutex<routing::RouteState>>,
    generation: u64,
    invalidated: AtomicBool,
}

fn lock_dev(dev: &SplitDev) -> Option<parking_lot::MutexGuard<'_, hidapi::HidDevice>> {
    Some(dev.device.lock())
}

impl Group {
    pub fn split_infos(&self) -> Vec<SplitInfo> { self.splits.iter().map(|s| s.info.clone()).collect() }
    pub fn is_invalidated(&self) -> bool { self.invalidated.load(Ordering::Relaxed) }
    pub fn generation(&self) -> u64 { self.generation }
    pub fn invalidate(&self) { self.invalidated.store(true, Ordering::Relaxed); }
    pub fn declared_feature_len(&self, report_id: u8) -> Option<usize> {
        self.splits.iter().find_map(|s| s.info.feature_len(report_id))
    }

    fn empty(vid: u16, pid: u16) -> Self {
        Self {
            key: group_key(vid, pid),
            vid,
            pid,
            splits: Vec::new(),
            route: Arc::new(Mutex::new(routing::RouteState::default())),
            generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            invalidated: AtomicBool::new(false),
        }
    }

    pub fn set_feature_checked(&self, payload: &[u8]) -> Result<(), HidError> {
        if payload.is_empty() {
            return Err(HidError::InvalidReportSize("empty feature payload".into()));
        }
        let report_id = payload[0];
        let infos = self.split_infos();
        let any_declaring = infos.iter().any(|s| !s.feature_lens.is_empty());

        let target_split = if any_declaring {
            infos.iter().find(|s| s.feature_len(report_id).is_some()).cloned()
        } else {
            infos.first().cloned()
        };

        let Some(info) = target_split else {
            return Err(HidError::UndeclaredReport(format!("report {report_id:#04x} not declared by any split")));
        };

        let declared_len = info.feature_len(report_id);
        if let Some(dlen) = declared_len {
            if payload.len() > dlen {
                return Err(HidError::InvalidReportSize(format!(
                    "report {report_id:#04x} payload length {} exceeds declared {dlen}",
                    payload.len()
                )));
            }
        }

        let pad_len = declared_len.unwrap_or(payload.len());
        let mut padded = payload.to_vec();
        padded.resize(pad_len.max(payload.len()), 0);

        let Some(dev) = self.splits.iter().find(|s| s.info.id == info.id) else {
            return Err(HidError::Disconnected("split device not found".into()));
        };
        let send_res = {
            let Some(device) = lock_dev(dev) else {
                return Err(HidError::Busy(BUSY_ERROR.into()));
            };
            device.send_feature_report(&padded).map_err(|e| classify_os_error(&e.to_string()))
        };

        match send_res {
            Ok(()) => {
                emit_wire(&self.key, WireDirection::FeatureOut, &padded);
                self.route.lock().record_send(&info.id, report_id, payload.len());
                Ok(())
            }
            Err(hid_err) => {
                if matches!(hid_err, HidError::Disconnected(_)) {
                    self.invalidate();
                    hid_close(&self.key);
                }
                Err(hid_err)
            }
        }
    }

    pub fn get_feature_checked(&self, report_id: u8, len: usize) -> Result<Vec<u8>, HidError> {
        let infos = self.split_infos();
        let any_declaring = infos.iter().any(|s| !s.feature_lens.is_empty());

        let target_split = if any_declaring {
            infos.iter().find(|s| s.feature_len(report_id).is_some()).cloned()
        } else {
            infos.first().cloned()
        };

        let Some(info) = target_split else {
            return Err(HidError::UndeclaredReport(format!("report {report_id:#04x} not declared")));
        };

        let declared_len = info.feature_len(report_id);
        let buf_len = declared_len.unwrap_or_else(|| len.max(1));
        let mut buf = vec![0u8; buf_len];
        if !buf.is_empty() {
            buf[0] = report_id;
        }

        let Some(dev) = self.splits.iter().find(|s| s.info.id == info.id) else {
            return Err(HidError::Disconnected("split not found".into()));
        };
        let get_res = {
            let Some(device) = lock_dev(dev) else {
                return Err(HidError::Busy(BUSY_ERROR.into()));
            };
            device.get_feature_report(&mut buf).map_err(|e| classify_os_error(&e.to_string()))
        };

        match get_res {
            Ok(0) => Err(HidError::Timeout("0-byte feature read".into())),
            Ok(n) => {
                let reply = buf[..n.min(buf.len())].to_vec();
                emit_wire(&self.key, WireDirection::FeatureIn, &reply);
                self.route.lock().record_reply(&info.id, report_id, &[report_id], &reply);
                Ok(reply)
            }
            Err(hid_err) => {
                if matches!(hid_err, HidError::Disconnected(_)) {
                    self.invalidate();
                    hid_close(&self.key);
                }
                Err(hid_err)
            }
        }
    }

    pub fn send_feature_checked(&self, payload: &[u8]) -> Result<Vec<u8>, HidError> {
        if payload.is_empty() {
            return Err(HidError::InvalidReportSize("empty payload".into()));
        }
        let report_id = payload[0];
        self.set_feature_checked(payload)?;
        let declared_len = self.declared_feature_len(report_id);
        self.get_feature_checked(report_id, declared_len.unwrap_or(payload.len()))
    }

    pub fn write_output_checked(&self, bytes: &[u8]) -> Result<(), HidError> {
        if bytes.is_empty() {
            return Err(HidError::InvalidReportSize("empty output".into()));
        }
        let report_id = bytes[0];
        let target = self.splits.iter().find(|s| s.info.output_len(report_id).is_some()).or_else(|| self.splits.first());
        let Some(dev) = target else {
            return Err(HidError::Disconnected("no split for output".into()));
        };
        let write_res = {
            let Some(device) = lock_dev(dev) else {
                return Err(HidError::Busy(BUSY_ERROR.into()));
            };
            device.write(bytes).map_err(|e| classify_os_error(&e.to_string()))
        };
        match write_res {
            Ok(_) => {
                emit_wire(&self.key, WireDirection::Out, bytes);
                Ok(())
            }
            Err(hid_err) => {
                if matches!(hid_err, HidError::Disconnected(_)) {
                    self.invalidate();
                    hid_close(&self.key);
                }
                Err(hid_err)
            }
        }
    }

    pub fn read_report_checked(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, HidError> {
        let input_splits: Vec<&Arc<SplitDev>> = self.splits.iter()
            .filter(|s| !s.info.input_lens.is_empty())
            .collect();
        let candidates = if input_splits.is_empty() { self.splits.iter().collect() } else { input_splits };
        let split_count = candidates.len().max(1) as i32;
        let per_split_timeout = (timeout_ms / split_count).max(1);

        let mut last_err = HidError::Timeout("no split produced a report".into());
        for dev in candidates {
            let read_res = {
                let Some(device) = lock_dev(dev) else { continue };
                device.read_timeout(buf, per_split_timeout).map_err(|e| classify_os_error(&e.to_string()))
            };
            match read_res {
                Ok(0) => last_err = HidError::Timeout("0-byte read".into()),
                Ok(n) => {
                    emit_wire(&self.key, WireDirection::In, &buf[..n]);
                    return Ok(n);
                }
                Err(hid_err) => {
                    if matches!(hid_err, HidError::Disconnected(_)) {
                        self.invalidate();
                        hid_close(&self.key);
                        return Err(hid_err);
                    }
                    last_err = hid_err;
                }
            }
        }
        Err(last_err)
    }

    // Backward-compatible delegates returning String
    pub fn send_feature(&self, payload: &[u8]) -> Result<Vec<u8>, String> {
        self.send_feature_checked(payload).map_err(|e| e.to_string())
    }
    pub fn get_feature(&self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        self.get_feature_checked(report_id, len).map_err(|e| e.to_string())
    }
    pub fn set_feature(&self, payload: &[u8]) -> Result<(), String> {
        self.set_feature_checked(payload).map_err(|e| e.to_string())
    }
    pub fn write_output(&self, bytes: &[u8]) -> Result<(), String> {
        self.write_output_checked(bytes).map_err(|e| e.to_string())
    }
    pub fn read_report(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, String> {
        self.read_report_checked(buf, timeout_ms).map_err(|e| e.to_string())
    }

    fn shutdown(&self) {}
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

static OPEN_LOCK: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

fn get_open_lock(key: &str) -> Arc<Mutex<()>> {
    let map = OPEN_LOCK.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock();
    guard.entry(key.to_string()).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
}

pub fn registry_contains(key: &str) -> bool {
    let reg = registry().lock();
    if let Some(g) = reg.get(key) {
        if g.is_invalidated() {
            return false;
        }
        true
    } else {
        false
    }
}

pub fn hid_open(vid: u16, pid: u16) -> Result<Arc<Group>, String> {
    hid_open_with_filter(vid, pid, InterfaceFilter::Auto).map_err(|e| e.to_string())
}

pub fn hid_open_with_filter(vid: u16, pid: u16, filter: InterfaceFilter) -> Result<Arc<Group>, HidError> {
    let key = group_key(vid, pid);
    let open_mutex = get_open_lock(&key);
    let _open_guard = open_mutex.lock();

    {
        let reg = registry().lock();
        if let Some(g) = reg.get(&key).cloned() {
            if !g.is_invalidated() {
                return Ok(g);
            }
        }
    }

    let devices = enumerate_devices();
    let found: Vec<DeviceInfo> = devices.into_iter().filter(|d| d.vid == vid && d.pid == pid).collect();
    if found.is_empty() {
        return Err(HidError::Disconnected(format!("no HID device {key}")));
    }

    // Dedup by path
    let mut unique_devices = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    for d in found {
        if seen_paths.insert(d.path.clone()) {
            unique_devices.push(d);
        }
    }

    // Pre-open filtering & descriptor analysis
    let mut candidates = Vec::new();
    for d in unique_devices {
        if d.usage_page == FIDO_USAGE_PAGE {
            continue;
        }
        let sysfs = read_sysfs_descriptor(&d.path);
        let parsed = sysfs.as_deref().and_then(|b| descriptor::parse_descriptor_full(b).ok());
        if parsed.as_ref().is_some_and(|p| p.has_fido()) {
            continue;
        }
        candidates.push((d, sysfs, parsed));
    }

    // Apply filters
    let filtered = match filter {
        InterfaceFilter::Auto | InterfaceFilter::DeclaringFeatureReports => {
            let declaring: Vec<_> = candidates.iter()
                .filter(|(_, _, p)| p.as_ref().is_some_and(|parsed| !parsed.feature_lens().is_empty()))
                .cloned()
                .collect();
            if !declaring.is_empty() {
                declaring
            } else {
                let vendor: Vec<_> = candidates.iter()
                    .filter(|(d, _, p)| d.usage_page >= 0xFF00 || p.as_ref().is_some_and(|parsed| parsed.has_vendor()))
                    .cloned()
                    .collect();
                if !vendor.is_empty() { vendor } else { candidates }
            }
        }
        InterfaceFilter::VendorOnly => {
            candidates.into_iter()
                .filter(|(d, _, p)| d.usage_page >= 0xFF00 || p.as_ref().is_some_and(|parsed| parsed.has_vendor()))
                .collect()
        }
        InterfaceFilter::AllNonFido => candidates,
    };

    let raw_splits: Vec<SplitInfo> = filtered.iter().map(|(d, _, p)| {
        let feature_lens = p.as_ref().map(|parsed| parsed.feature_lens()).unwrap_or_default();
        let output_lens = p.as_ref().map(|parsed| parsed.output_lens()).unwrap_or_default();
        let input_lens = p.as_ref().map(|parsed| parsed.input_lens()).unwrap_or_default();
        let collections = p.as_ref().map(|parsed| parsed.collections.iter().map(|c| (c.usage_page, c.usage)).collect()).unwrap_or_default();
        SplitInfo {
            id: d.path.clone(),
            usage_page: d.usage_page,
            usage: d.usage,
            feature_lens,
            output_lens,
            input_lens,
            collections,
        }
    }).collect();

    let sorted_splits = rank_splits(&raw_splits, None);
    let handle = HidApiHandle::new().map_err(|e| classify_os_error(&e))?;
    let mut group = Group::empty(vid, pid);
    let mut last_classified_err = HidError::Disconnected(format!("no splits available for {key}"));
    let mut has_permission_error = false;

    for mut info in sorted_splits {
        let Ok(cpath) = CString::new(info.id.as_str()) else { continue };
        let device = match handle.with(|api| api.open_path(&cpath).map_err(|e| e.to_string())) {
            Ok(d) => d,
            Err(e) => {
                let hid_err = classify_os_error(&e);
                if matches!(hid_err, HidError::PermissionDenied(_)) {
                    has_permission_error = true;
                }
                last_classified_err = hid_err;
                continue;
            }
        };

        // Post-open descriptor check if needed
        let mut buf = vec![0u8; 4096];
        if info.feature_lens.is_empty() {
            if let Ok(n) = device.get_report_descriptor(&mut buf) {
                if n > 0 {
                    if let Ok(parsed) = descriptor::parse_descriptor_full(&buf[..n]) {
                        if parsed.has_fido() {
                            continue;
                        }
                        info.feature_lens = parsed.feature_lens();
                        info.output_lens = parsed.output_lens();
                        info.input_lens = parsed.input_lens();
                        info.collections = parsed.collections.iter().map(|c| (c.usage_page, c.usage)).collect();
                    }
                }
            }
        }

        group.splits.push(Arc::new(SplitDev { info, device: Mutex::new(device) }));
    }

    if group.splits.is_empty() {
        if has_permission_error {
            return Err(HidError::PermissionDenied(format!("permission denied opening {key}")));
        }
        return Err(last_classified_err);
    }

    let group = Arc::new(group);
    registry().lock().insert(key, group.clone());
    Ok(group)
}

pub fn hid_close(key: &str) {
    let removed = registry().lock().remove(key);
    if let Some(g) = removed {
        g.invalidate();
        g.shutdown();
    }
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
        register_wire_tap(Arc::new(move |pkt| {
            cap.lock().push(pkt);
        }));
        let _g = Group::empty(0x046D, 0xC547);
        let cap2 = packets.clone();
        register_wire_tap(Arc::new(move |pkt| {
            cap2.lock().push(pkt);
            clear_wire_tap();
        }));
        emit_wire("046d:c547", WireDirection::FeatureOut, &[0x11, 0xFF]);
        clear_wire_tap();
    }
    #[test]
    fn classify_errors() {
        assert!(matches!(classify_os_error("Permission denied"), HidError::PermissionDenied(_)));
        assert!(matches!(classify_os_error("EPERM operation not permitted"), HidError::PermissionDenied(_)));
        assert!(matches!(classify_os_error("ENODEV device not found"), HidError::Disconnected(_)));
        assert!(matches!(classify_os_error("Cannot send after transport endpoint shutdown"), HidError::Disconnected(_)));
        assert!(matches!(classify_os_error("ioctl (SFEATURE): Broken pipe"), HidError::Transport(_)));
        assert!(matches!(classify_os_error("EIO input/output error"), HidError::Transport(_)));
        assert!(matches!(classify_os_error("ETIMEDOUT operation timed out"), HidError::Timeout(_)));
        assert!(matches!(classify_os_error("EBUSY resource busy"), HidError::Busy(_)));
    }
    #[test]
    fn runtime_dir_and_owner_guard() {
        let temp_dir = std::env::temp_dir().join(format!("openmouse-hid-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let guard1 = HidOwnerGuard::try_acquire(&temp_dir).expect("try_acquire 1");
        assert!(guard1.is_some());
        let guard2 = HidOwnerGuard::try_acquire(&temp_dir).expect("try_acquire 2");
        assert!(guard2.is_none());
        drop(guard1);
        let guard3 = HidOwnerGuard::try_acquire(&temp_dir).expect("try_acquire 3");
        assert!(guard3.is_some());
        drop(guard3);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
    #[test]
    fn hid_owner_guard_records_pid_and_describes_holder() {
        let temp_dir = std::env::temp_dir().join(format!(
            "openmouse-hid-holder-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        assert_eq!(HidOwnerGuard::describe_holder(&temp_dir), None);

        let guard = HidOwnerGuard::try_acquire(&temp_dir)
            .expect("try_acquire")
            .expect("lock acquired");
        let expected_pid = format!("pid={}", std::process::id());
        let desc = HidOwnerGuard::describe_holder(&temp_dir).expect("describe_holder");
        assert!(desc.contains(&expected_pid), "unexpected desc: {desc}");

        let raw = std::fs::read_to_string(temp_dir.join("hid-owner.lock")).expect("read lock");
        assert!(raw.contains(&expected_pid), "unexpected raw: {raw}");
        assert!(raw.contains("exe="), "missing exe line: {raw}");

        drop(guard);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
    #[test]
    fn test_feature_validation_and_generation() {
        let g1 = Group::empty(0x1234, 0x5678);
        let g2 = Group::empty(0x1234, 0x5678);
        assert!(g2.generation() > g1.generation());

        // Empty payload validation
        assert!(matches!(g1.set_feature_checked(&[]), Err(HidError::InvalidReportSize(_))));
        // Undeclared report validation when no splits declare reports
        assert!(matches!(g1.set_feature_checked(&[0x10, 1, 2]), Err(HidError::UndeclaredReport(_))));
    }
}
