//! Native HID access for Full Desktop Mode, exposed to the frontend as Tauri
//! commands + an `"hid-input-report"` event.
//!
//! This exists so the frontend can drive `@openmouse/protocol`'s driver
//! classes - written against the browser WebHID API - from inside Tauri's
//! webview, which does not implement WebHID. The frontend's
//! `TauriHidDevice` (see `src/native-hid/tauri-hid-device.ts`) wraps these
//! commands into the same `HIDDevice`-shaped interface the driver classes
//! expect, mirroring OpenMouse-Bridge's `native-hid/src/hid-device-adapter.mjs`
//! (which does the same thing for a Node host instead of a webview).
//!
//! One WebHID `HIDDevice` == one USB/BT *interface*, which can carry several
//! top-level HID collections (e.g. a short and a long report variant on the
//! same vendor interface). hidapi enumerates one entry *per collection*, not
//! per interface, so every collection sharing a (vendor id, product id) pair
//! is grouped and opened together as one logical device.
//!
//! This used to group by (vendor id, product id, interface number) instead -
//! mirroring the Node adapter's `candidateDevices()` - but `interface_number`
//! turned out to not be stable across separate `device_list()` calls on
//! macOS for several real devices (a Logitech receiver, a Wooting keyboard),
//! producing a different number per enumeration for what was the same
//! physical collection. That surfaced as duplicate rows in the device list
//! (the same physical device appearing under several different keys) and, on
//! connect, an "exclusive access, device already open" hidapi error (list
//! time and open time disagreeing on which path a given key meant). Vendor +
//! product id alone is coarser - two genuinely different physical devices
//! that happen to share both ids would incorrectly merge into one entry -
//! but that's a rare edge case, and it's stable, which interface_number is
//! not on this platform.
//!
//! ## The actual cause of the input-freeze bug (found via the hidapi crate's
//! own doc comment on `HidApi::set_open_exclusive`, after several wrong
//! guesses - see git history on this file for the discarded theories):
//! **on macOS, hidapi opens every device in *exclusive* mode by default.**
//! That seizes the device from the OS's own HID client, which is exactly
//! why any real mouse/keyboard went unresponsive the moment this code
//! opened it, regardless of which collection, how long it stayed open, or
//! whether the `HidApi` instance was shared or freshly created each call -
//! none of those things actually mattered; every one of them still opened
//! in exclusive mode. `with_hid_api()` below calls
//! `api.set_open_exclusive(false)` once, immediately after creating the
//! shared instance, so every subsequent `open_path()` opens non-exclusively
//! and coexists with the OS's own handling of the device.
//!
//! **Known gap, confirmed on real hardware, not yet solved:** at least one
//! device (Endgame Gear's OP1-8K) answers `GetFeatureReport` with an I/O
//! timeout when opened non-exclusively - its control-transfer protocol
//! appears to require exclusive HID access to work at all. Exclusive access
//! was tried again with the shortest possible open/one-read/close window
//! and still froze the device's own input immediately, so duration is not
//! a mitigating factor. Non-exclusive stays the default because freezing a
//! user's real mouse/keyboard is a worse failure than a device's config
//! protocol not answering - a device that needs exclusive access to
//! function is presently unreachable through this bridge, not a bug to
//! "fix" by bringing exclusive mode back.
//!
//! A single `HidApi` instance is kept alive for the app's whole lifetime
//! (`HidApiHandle` below) and refreshed rather than recreated on every
//! call - simpler and cheaper than a fresh instance per call, and (now that
//! exclusive mode is off) has no bearing on the freeze either way.
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hidapi::HidApi;
use parking_lot::Mutex;
use serde::Serialize;

mod hid_descriptor;

pub use hid_descriptor::CollectionInfo;
use hid_descriptor::{parse_report_descriptor, ReportLayout};

/// Diagnostics hook. The host app points this at its own log (Tauri: `applog`).
/// Unset, lines go to stderr.
pub static LOG_SINK: std::sync::OnceLock<fn(String)> = std::sync::OnceLock::new();

pub fn log(line: String) {
    match LOG_SINK.get() {
        Some(sink) => sink(line),
        None => eprintln!("{line}"),
    }
}

macro_rules! applog {
    ($($arg:tt)*) => {
        $crate::log(format!($($arg)*))
    };
}

/// Receives every input report a reader thread sees (Tauri emits it as the
/// `hid-input-report` event; GPUI feeds it to the JS runtime).
pub type ReportSink = std::sync::Arc<dyn Fn(HidInputReportPayload) + Send + Sync>;

// ---------------------------------------------------------------------------
// Windows sub-collection enumeration
// ---------------------------------------------------------------------------
//
// hidapi on Windows returns one entry per *top-level* HID collection, but
// composite devices (Razer mice, for instance) can place their vendor
// protocol on a *sub*-collection that shares the same USB interface.
// `open_path` associates the handle with the *first* top-level collection,
// so feature reports declared on a later sub-collection are unreachable
// through that handle - `IOCTL_HID_GET_FEATURE` returns ERROR_INVALID_FUNCTION.
//
// The browser's WebHID sidesteps this: the browser parses every collection's
// report descriptor and routes reports to the correct one.  We replicate
// that by using `SetupDi*` APIs to enumerate every device-interface path
// the HID minidriver created (including sub-collection paths with `&colNN`
// in the device-id), then opening them all so `try_each` can probe each one.
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
mod windows_hid_enumerate {
    use std::ffi::c_void;
    use std::mem;
    use std::ptr;

    type BOOL = i32;
    type DWORD = u32;
    type HANDLE = *mut c_void;
    type HDEVINFO = *mut c_void;
    type PCWSTR = *const u16;

    const FALSE: BOOL = 0;
    const DIGCF_PRESENT: DWORD = 0x00000002;
    const DIGCF_DEVICEINTERFACE: DWORD = 0x00000010;
    const INVALID_HANDLE_VALUE: HANDLE = -1isize as *mut c_void;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct GUID {
        Data1: u32,
        Data2: u16,
        Data3: u16,
        Data4: [u8; 8],
    }

    // HID interface class GUID
    static HID_GUID: GUID = GUID {
        Data1: 0x4D1E55B2,
        Data2: 0xF16F,
        Data3: 0x11CF,
        Data4: [0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
    };

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SP_DEVICE_INTERFACE_DATA {
        cbSize: DWORD,
        InterfaceClassGuid: GUID,
        Flags: DWORD,
        Reserved: usize,
    }

    #[repr(C)]
    #[allow(dead_code, non_snake_case)]
    struct SP_DEVINFO_DATA {
        cbSize: DWORD,
        ClassGuid: GUID,
        DevInst: DWORD,
        Reserved: usize,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SP_DEVICE_INTERFACE_DETAIL_DATA_W {
        cbSize: DWORD,
    }

    extern "system" {
        fn SetupDiGetClassDevsW(
            ClassGuid: *const GUID,
            Enumerator: PCWSTR,
            hwndParent: *mut c_void,
            Flags: DWORD,
        ) -> HDEVINFO;
        fn SetupDiEnumDeviceInterfaces(
            DeviceInfoSet: HDEVINFO,
            DeviceInfoData: *const SP_DEVINFO_DATA,
            InterfaceClassGuid: *const GUID,
            MemberIndex: DWORD,
            DeviceInterfaceData: *mut SP_DEVICE_INTERFACE_DATA,
        ) -> BOOL;
        fn SetupDiGetDeviceInterfaceDetailW(
            DeviceInfoSet: HDEVINFO,
            DeviceInterfaceData: *const SP_DEVICE_INTERFACE_DATA,
            DeviceInterfaceDetailData: *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W,
            DeviceInterfaceDetailDataSize: DWORD,
            RequiredSize: *mut DWORD,
            DeviceInfoData: *mut SP_DEVINFO_DATA,
        ) -> BOOL;
        fn SetupDiDestroyDeviceInfoList(DeviceInfoSet: HDEVINFO) -> BOOL;
    }

    fn parse_hex4(haystack: &str, prefix: &str) -> Option<u16> {
        let start = haystack.find(prefix)? + prefix.len();
        u16::from_str_radix(haystack.get(start..start + 4)?, 16).ok()
    }

    /// Enumerate every HID device-interface path matching any `(vid, pid)` in
    /// `targets` in a single `SetupDiGetClassDevsW` pass, including
    /// sub-collection paths (`&colNN` in the device-id) that hidapi's own
    /// enumeration may skip.
    pub fn enumerate_paths_batch(
        targets: &std::collections::HashSet<(u16, u16)>,
    ) -> std::collections::HashMap<(u16, u16), Vec<String>> {
        let mut by_device: std::collections::HashMap<(u16, u16), Vec<String>> =
            std::collections::HashMap::new();
        if targets.is_empty() {
            return by_device;
        }
        unsafe {
            let dev_info = SetupDiGetClassDevsW(
                &HID_GUID,
                ptr::null(),
                ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if dev_info == INVALID_HANDLE_VALUE {
                return by_device;
            }
            let mut idx: DWORD = 0;
            let mut buf: Vec<u8> = Vec::new();
            loop {
                let mut iface: SP_DEVICE_INTERFACE_DATA = mem::zeroed();
                iface.cbSize = mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as DWORD;
                if SetupDiEnumDeviceInterfaces(
                    dev_info,
                    ptr::null(),
                    &HID_GUID,
                    idx,
                    &mut iface,
                ) == FALSE
                {
                    break;
                }
                idx += 1;
                let mut required: DWORD = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &iface,
                    ptr::null_mut(),
                    0,
                    &mut required,
                    ptr::null_mut(),
                );
                if required == 0 {
                    continue;
                }
                buf.clear();
                buf.resize(required as usize, 0);
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = if cfg!(target_pointer_width = "64") { 8 } else { 6 };
                if SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &iface,
                    detail,
                    required,
                    ptr::null_mut(),
                    ptr::null_mut(),
                ) == FALSE
                {
                    continue;
                }
                let path_ptr = buf[mem::size_of::<DWORD>()..].as_ptr() as *const u16;
                let max_chars = (buf.len() - mem::size_of::<DWORD>()) / 2;
                let len = (0..max_chars)
                    .position(|i| *path_ptr.add(i) == 0)
                    .unwrap_or(max_chars);
                let path = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len));
                let lower = path.to_ascii_lowercase();
                if let (Some(vid), Some(pid)) =
                    (parse_hex4(&lower, "vid_"), parse_hex4(&lower, "pid_"))
                {
                    if targets.contains(&(vid, pid)) {
                        by_device.entry((vid, pid)).or_default().push(path);
                    }
                }
            }
            SetupDiDestroyDeviceInfoList(dev_info);
        }
        by_device
    }
}

/// Razer's USB vendor id.
const RAZER_VENDOR_ID: u16 = 0x1532;

const GLORIOUS_MODEL_O_WIRED: (u16, u16) = (0x258a, 0x0036);
const AULA_F75_WIRED: (u16, u16) = (0x258a, 0x010c);

/// Devices whose feature reports must go *only* to interfaces whose descriptor
/// declares the report, never to non-declaring siblings, for writes and reads
/// alike (falling back to all splits only when no descriptor is readable).
///
/// Razer composite receivers and mice expose up to 10 HID collections, only
/// one (or a subset) of which declares the 90-byte vendor feature report:
/// - Viper 8KHz (0x0091) and Basilisk V3 (0x0099) drop off USB if a feature
///   report is sent to non-declaring interfaces (#60, #76).
/// - DeathAdder V2 Pro wireless (0x007d) overwrites its pending-command buffer
///   when fanned out to non-declaring interfaces (#79).
/// - Naga V2 HyperSpeed (0x00b4) rejects 9 of 10 collections with
///   ERROR_INVALID_FUNCTION on every command (#84).
///
/// The wired Glorious Model O/O- (258a:0036) declares reports 4/5 only on its
/// vendor interface; the pointer interface cannot answer them.
/// The wired AULA F75 (258a:010c) exposes a boot keyboard on interface 0.
/// Only interface 1 declares the 519-byte vendor feature report 0x06.
fn feature_reports_declaring_only(vendor_id: u16, product_id: u16) -> bool {
    vendor_id == RAZER_VENDOR_ID
        || matches!((vendor_id, product_id), GLORIOUS_MODEL_O_WIRED | AULA_F75_WIRED)
}

/// The split indices a declaring-only request may use: those that declare the
/// report. When no split declares it (descriptors unreadable on this platform)
/// there is nothing to go on, so every split stays allowed, as before.
fn declaring_only_splits(declares: &[bool]) -> Vec<usize> {
    let declaring: Vec<usize> = (0..declares.len()).filter(|index| declares[*index]).collect();
    if declaring.is_empty() {
        applog!("[hid] declaring-only routing: no interface declares the report, trying all of them");
        (0..declares.len()).collect()
    } else {
        declaring
    }
}

/// How long each blocking read waits before checking the stop flag again.
///
/// This is also the floor on how long a *write* waits, which is why it is
/// short. `hidapi::HidDevice` is `Send` but not `Sync`, so the reader thread
/// and the request path (`try_each`) have to share one mutex, and the reader
/// holds it for the whole blocking read - a request can only be written once
/// that read returns.
///
/// MEASURED on real hardware (a Lightspeed receiver, with `try_each`'s own
/// lock wait instrumented): at the 200 ms this used to be, the 27-request
/// stretch of a `readStatus()` walk that was captured showed 24 separate
/// acquisitions at `wait_ms≈203` before their request could even be written
/// - only the 3 that happened to land in the idle gap below went out
/// immediately. A full 37-request Logitech walk is therefore seconds of pure
/// mutex wait before any protocol time at all. At 10 ms the same walk's worst
/// case is 37 * 10 ms, and polling this often costs nothing while idle:
/// hidapi's macOS read is a condition-variable wait woken by the report
/// callback, not a spin, so a shorter window only means returning earlier
/// when there is genuinely nothing queued.
const READ_POLL_TIMEOUT_MS: i32 = 10;
/// Shorter read timeout while traffic is active, keeping writer lock wait <= 2 ms.
const READ_POLL_TIMEOUT_ACTIVE_MS: i32 = 2;

/// Gap between read iterations, held *outside* the device lock so a writer
/// parked on `try_each`'s blocking `lock()` can take it. Without this the
/// reader re-acquires via `try_lock()` the instant the previous guard drops
/// and the parked writer has no fairness guarantee against it - macOS's
/// pthread mutex (which parking_lot wraps here) does not queue a parked
/// waiter ahead of a thread that keeps re-acquiring, so the reader could win
/// every re-lock race indefinitely. That is a livelock, not a slow poll, and
/// it was seen live: a write for deviceIndex=0xff sat on "waiting for
/// lock…" forever while the reader looped. The gap is what actually hands the
/// lock over, so it stays on every iteration - not only after a failed
/// `try_lock()` - but it now runs *after* an incoming report has been
/// emitted, so it no longer delays report delivery by 5 ms.
const READ_IDLE_GAP_MS: u64 = 5;

/// Backoff after a failed read, doubling per consecutive failure.
///
/// A split the process may not read - Windows denies `ReadFile` on keyboard
/// collections - fails forever with `ERROR_ACCESS_DENIED`. Retrying it at the
/// normal 15 ms cadence burned CPU and printed tens of error lines a second
/// for the life of the session; the reader now backs off to one attempt every
/// couple of seconds and logs the first failure only.
const READ_ERROR_BACKOFF_MS: u64 = 50;
const READ_ERROR_BACKOFF_MAX_MS: u64 = 2000;

/// Opt-in idle backoff for the reader threads, off unless a host calls
/// [`set_idle_backoff`] (only the GPUI app does; the Tauri app is unchanged).
///
/// A held-open interface otherwise wakes about 66 times a second per reader
/// for as long as the process runs, even with a mouse sitting untouched. With
/// the backoff on, a reader that has seen no report and no request for
/// [`IDLE_AFTER`] adds an [`IDLE_PARK`] wait after its usual gap, taken
/// outside the device lock like the gap, so a writer is never held up by it.
///
/// Requests stay prompt: every request goes through `with_open_group`, which
/// marks activity and unparks the readers before it writes, so the reply is
/// read at the normal cadence rather than after a parked wait. Only an
/// unsolicited report arriving while idle can be delayed, by at most
/// [`IDLE_PARK`]; the OS queues it meanwhile and the reader drains it at the
/// normal cadence from then on.
static IDLE_BACKOFF: AtomicBool = AtomicBool::new(false);
static LAST_ACTIVITY_MS: AtomicU64 = AtomicU64::new(0);
static ACTIVITY_CLOCK: LazyLock<Instant> = LazyLock::new(Instant::now);
const IDLE_AFTER: Duration = Duration::from_secs(2);
const IDLE_PARK: Duration = Duration::from_millis(100);

/// Turns the idle backoff on or off for every reader in the process.
pub fn set_idle_backoff(enabled: bool) {
    IDLE_BACKOFF.store(enabled, Ordering::Relaxed);
    note_activity();
}

fn now_ms() -> u64 {
    ACTIVITY_CLOCK.elapsed().as_millis() as u64
}

fn note_activity() {
    LAST_ACTIVITY_MS.store(now_ms(), Ordering::Relaxed);
}

fn quiet_for_too_long(enabled: bool, now_ms: u64, last_activity_ms: u64) -> bool {
    enabled && now_ms.saturating_sub(last_activity_ms) >= IDLE_AFTER.as_millis() as u64
}

fn readers_are_idle() -> bool {
    quiet_for_too_long(
        IDLE_BACKOFF.load(Ordering::Relaxed),
        now_ms(),
        LAST_ACTIVITY_MS.load(Ordering::Relaxed),
    )
}

/// Marks a request as activity and cuts short any reader parked in its idle
/// wait. A token left over from an unpark that found no sleeper only skips
/// one idle wait later, which is harmless.
fn wake_readers(group: &OpenGroup) {
    if !IDLE_BACKOFF.load(Ordering::Relaxed) {
        return;
    }
    note_activity();
    for reader in &group.readers {
        reader.thread().unpark();
    }
}

#[derive(Clone, Serialize)]
pub struct HidInterface {
    pub key: String,
    #[serde(rename = "vendorId")]
    pub vendor_id: u16,
    #[serde(rename = "productId")]
    pub product_id: u16,
    #[serde(rename = "productString")]
    pub product_string: String,
    #[serde(rename = "manufacturerString")]
    pub manufacturer_string: String,
    /// This interface's HID collections and the report ids they declare, in
    /// WebHID's own shape. `@openmouse/protocol`'s drivers match devices with
    /// `isSupported(device)`, every one of which reads `device.collections` -
    /// a browser populates that for free, hidapi does not, which is why
    /// `src/native-hid/brands.ts` had to hand-copy the library's registry.
    /// Supplying it is what lets the app read the protocols from the library.
    pub collections: Vec<CollectionInfo>,
    /// Physical connection fingerprint (sorted OS HID paths + serials) so
    /// stateful JS drivers invalidate across replugs or swapped hardware that
    /// shares the same VID:PID.
    #[serde(rename = "connectionToken")]
    pub connection_token: String,
}

#[derive(Clone, Serialize)]
pub struct HidInputReportPayload {
    pub key: String,
    #[serde(rename = "reportId")]
    pub report_id: u8,
    pub data: Vec<u8>,
}

struct OpenSplit {
    device: Mutex<hidapi::HidDevice>,
    stop: Arc<AtomicBool>,
    /// Number of writers currently waiting to lock `device`, so the reader
    /// yields promptly instead of re-acquiring the mutex ahead of a writer.
    writers_waiting: AtomicUsize,
    /// What this interface's report descriptor declares. Knows which report ids
    /// belong here (and how long their reports are) without another descriptor
    /// read; empty when the platform cannot read descriptors, which callers
    /// treat as "unknown", never as "declares nothing".
    layout: ReportLayout,
}

struct WriterLock<'a> {
    split: &'a OpenSplit,
    guard: parking_lot::MutexGuard<'a, hidapi::HidDevice>,
}

impl<'a> WriterLock<'a> {
    fn acquire(split: &'a OpenSplit) -> Self {
        split.writers_waiting.fetch_add(1, Ordering::AcqRel);
        let guard = split.device.lock();
        Self { split, guard }
    }
}

impl std::ops::Deref for WriterLock<'_> {
    type Target = hidapi::HidDevice;
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl Drop for WriterLock<'_> {
    fn drop(&mut self) {
        self.split.writers_waiting.fetch_sub(1, Ordering::Release);
    }
}

struct OpenGroup {
    splits: Vec<Arc<OpenSplit>>,
    /// The receiver function this group was opened for; `None` when opened in
    /// the merged (single-family) view.
    family: Option<String>,
    readers: Vec<JoinHandle<()>>,
    /// Set by any reader thread that observes a hardware disconnect error
    /// (e.g. Windows `0x0000048F` "The device is not connected"), so `hid_open`
    /// never hands back dead handles after an unplug/replug even if other
    /// splits' readers are still backing off on unrelated errors.
    disconnected: Arc<AtomicBool>,
    end_reported: AtomicBool,
    /// Which split answered a given report id last time. WebHID never has to
    /// guess this - the browser already knows which collection declares a
    /// report id from `device.collections` and routes straight to it.
    /// hidapi's flat device list gives us no such map, so `try_each` used to
    /// re-probe from split 0 on every single call - for a device where the
    /// answering split isn't first, that's a guaranteed-fail write before
    /// the one that actually works, paid again on every one of the dozens of
    /// requests a full `readStatus()` walk makes. Once a split answers for a
    /// report id, remember it and try that one first next time.
    routes: Mutex<HashMap<(u8, usize), usize>>,
    /// Splits that accepted a request and answered with an empty packet -
    /// an interface that is up but not carrying the device's traffic (the
    /// usual cause: a composite wireless receiver, where the first split by
    /// rank is not the one the mouse answers on). They are skipped by
    /// `try_each` and never cached in `routes`; see the note in
    /// `hid_get_feature_report` for the failure this fixes. Cleared when a
    /// device is replugged, handled in `try_each`.
    silent: Mutex<HashSet<usize>>,
    /// The payload last written per report id, so a read that comes back as
    /// our own bytes can be told from an answer - see `is_unprocessed_echo`.
    last_sent: Mutex<HashMap<u8, Vec<u8>>>,
}

/// One `HidApi` for the app's lifetime - see the module docs above for why
/// this matters, not just for efficiency.
pub struct HidApiHandle(Mutex<Option<HidApi>>);

impl Default for HidApiHandle {
    fn default() -> Self {
        HidApiHandle(Mutex::new(None))
    }
}

#[derive(Default)]
pub struct HidRegistry(Mutex<HashMap<String, Arc<OpenGroup>>>);

/// Extra device-interface paths discovered on Windows via `SetupDi*` that
/// hidapi's own enumeration missed (sub-collection paths with `&colNN` in
/// the device-id).  Populated by `hid_list_interfaces`, consumed by
/// `hid_open`.
#[cfg(target_os = "windows")]
static EXTRA_WINDOWS_PATHS: LazyLock<Mutex<HashMap<(u16, u16), Vec<String>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn interface_key(vendor_id: u16, product_id: u16) -> String {
    format!("{vendor_id:04x}:{product_id:04x}")
}

/// Identifies the USB composite function a HID collection path belongs to.
///
/// A LIGHTSPEED receiver can pair two peripherals (a 046d:c547 with a G705 and
/// a PRO X TKL does): Windows exposes one composite function per peripheral,
/// all with the receiver's vendor/product id, and each answers HID++ at its
/// own device index 1. Merged into a single device only one of them can ever
/// be addressed. The function identity is the HID instance prefix shared by
/// every collection of that function (`8&235a1e6b` in
/// `...&MI_02&Col01#8&235a1e6b&0&0000#{guid}`).
fn path_family(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    if !lower.starts_with("\\\\?\\hid#") {
        return None;
    }
    let mut parts = lower.split('#');
    parts.next()?;
    parts.next()?;
    let instance = parts.next()?;
    let segments: Vec<&str> = instance.split('&').collect();
    if segments.len() < 4 {
        return None;
    }
    Some(segments[..segments.len() - 2].join("&"))
}

/// Distinct composite-function families carrying a Logitech HID++ vendor
/// collection (0xFF00), sorted for a stable listing order.
fn hidpp_families(infos: &[&hidapi::DeviceInfo]) -> Vec<String> {
    let mut families: Vec<String> = infos
        .iter()
        .filter(|info| info.usage_page() == 0xFF00)
        .filter_map(|info| path_family(&info.path().to_string_lossy()))
        .collect();
    families.sort();
    families.dedup();
    families
}

/// Which key each composite-function family of a receiver was given, so a
/// family keeps its key when a sibling function arrives or disappears. The
/// first family ever seen for a (vendor, product) keeps the plain key; every
/// later family gets `base#<family>`.
static FAMILY_BINDINGS: LazyLock<Mutex<HashMap<(u16, u16), HashMap<String, String>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Number of HID++ composite-function families currently enumerated for each
/// `(vendor_id, product_id)`, updated on list/open so staleness checks reflect
/// live topology rather than historical `FAMILY_BINDINGS` entries.
static LIVE_FAMILY_COUNTS: LazyLock<Mutex<HashMap<(u16, u16), usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn record_live_family_count(vendor_id: u16, product_id: u16, count: usize) {
    LIVE_FAMILY_COUNTS.lock().insert((vendor_id, product_id), count);
}

fn is_currently_split(vendor_id: u16, product_id: u16) -> bool {
    LIVE_FAMILY_COUNTS
        .lock()
        .get(&(vendor_id, product_id))
        .is_some_and(|&count| count > 1)
}

fn bind_family_keys(
    vendor_id: u16,
    product_id: u16,
    families: &[String],
) -> Vec<(String, String)> {
    let base = interface_key(vendor_id, product_id);
    let mut all = FAMILY_BINDINGS.lock();
    let entry = all.entry((vendor_id, product_id)).or_default();
    for family in families {
        if !entry.contains_key(family) {
            let plain_taken = entry.values().any(|key| key == &base);
            let key = if plain_taken {
                format!("{base}#{family}")
            } else {
                base.clone()
            };
            entry.insert(family.clone(), key);
        }
    }
    families
        .iter()
        .filter_map(|family| entry.get(family).map(|key| (family.clone(), key.clone())))
        .collect()
}

/// The one message the frontend reads as "someone else is using this device,
/// try again" - byte-identical to BUSY_MESSAGE in
/// src/native-hid/hid-open-lock.ts, which is what makes a refusal here benign
/// (the auto-refresh and transport ticks retry on their own) instead of an
/// error the user is shown.
const HID_BUSY: &str = "This device is already busy with another request. Try again in a moment.";

/// Descriptor ceiling, matching hidapi's own bound.
const MAX_DESCRIPTOR_BYTES: usize = hidapi::MAX_REPORT_DESCRIPTOR_SIZE;

/// Collections parsed from each interface's report descriptor, cached by path.
/// Enumeration runs on every transport scan (seconds apart) and reading a
/// descriptor means opening the interface, so it is done once per path.
static DESCRIPTORS: LazyLock<Mutex<HashMap<String, Vec<CollectionInfo>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Report-id layout of each interface's report descriptor, cached by path
/// alongside `DESCRIPTORS`. Nothing described a device to the JS side with it,
/// so it went unused: but it is what says which report ids an interface
/// declares, which is the only reliable way to pick the interface a request
/// belongs on and how long a feature report read has to be. See
/// `ReportLayout::declares` / `feature_buffer_len`.
static LAYOUTS: LazyLock<Mutex<HashMap<String, ReportLayout>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Brief negative cache for descriptor paths that failed to open or parse
/// (e.g. OS-protected keyboard/mouse collections), so repeated scans do not
/// retry kernel opens and log failures on every enumeration.
const DESCRIPTOR_FAIL_TTL: Duration = Duration::from_secs(30);
static FAILED_DESCRIPTORS: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The report descriptor of a Linux hidraw node (`/dev/hidrawN`), read from
/// sysfs without opening the node. `None` on other platforms, for other path
/// shapes, or when sysfs has nothing; callers then open the device instead.
fn linux_sysfs_descriptor(path: &str) -> Option<Vec<u8>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let node = path.strip_prefix("/dev/")?;
    if !node.starts_with("hidraw") || node.contains('/') {
        return None;
    }
    let bytes = std::fs::read(format!("/sys/class/hidraw/{node}/device/report_descriptor")).ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

fn descriptor_cache_key(vendor_id: u16, product_id: u16, path: &str) -> String {
    format!("{} {path}", interface_key(vendor_id, product_id))
}

fn read_descriptor_for_path(
    api: &HidApi,
    vendor_id: u16,
    product_id: u16,
    path_cstr: &std::ffi::CStr,
    path: &str,
) -> Option<Vec<CollectionInfo>> {
    let cache_key = descriptor_cache_key(vendor_id, product_id, path);
    if let Some(cached) = DESCRIPTORS.lock().get(&cache_key) {
        return Some(cached.clone());
    }
    if let Some(&failed_at) = FAILED_DESCRIPTORS.lock().get(&cache_key) {
        if failed_at.elapsed() < DESCRIPTOR_FAIL_TTL {
            return None;
        }
    }
    // A brief open, closed by the drop below: it is the only way to ask an
    // interface what it declares. This is safe to do during a scan now that
    // `with_hid_api` refuses a re-entrant call instead of blocking on it -
    // the open pumps the main thread's run loop (hidapi's macOS enumerator
    // does), which is what used to re-enter and deadlock the UI.
    //
    // Every failure is logged with VID:PID ahead of the path (the log redactor
    // replaces the path itself with `<device>`) and is NOT cached, so a
    // transient open failure (e.g. G HUB / Synapse holding the interface or USB
    // still settling) recovers on the next scan.
    // Linux exposes every hidraw node's descriptor in sysfs, readable by any
    // user, so read it there first. Opening the node needs write access to
    // /dev/hidrawN, which a non-mouse interface (a Realtek hub or card reader
    // sharing a known vendor id) usually does not grant: without its
    // collections it fell back to vendor matching and was offered as a mouse.
    // A sysfs copy that does not parse falls through to the open below, which
    // logs the failure.
    let sysfs = linux_sysfs_descriptor(path).and_then(|bytes| parse_report_descriptor(&bytes).ok());
    let mut buffer = vec![0u8; MAX_DESCRIPTOR_BYTES];
    let parsed = if let Some(parsed) = sysfs {
        Some(parsed)
    } else {
        match api.open_path(path_cstr) {
            Err(error) => {
                applog!("[hid] descriptor for {vendor_id:04x}:{product_id:04x} {path}: open failed: {error}");
                None
            }
            Ok(device) => match device.get_report_descriptor(&mut buffer) {
                Err(error) => {
                    applog!("[hid] descriptor for {vendor_id:04x}:{product_id:04x} {path}: unreadable: {error}");
                    None
                }
                Ok(read) => match parse_report_descriptor(&buffer[..read]) {
                    Err(error) => {
                        applog!("[hid] descriptor for {vendor_id:04x}:{product_id:04x} {path}: unparsable: {error}");
                        None
                    }
                    Ok((collections, layout)) => Some((collections, layout)),
                },
            },
        }
    };
    let Some((collections, layout)) = parsed else {
        FAILED_DESCRIPTORS.lock().insert(cache_key, Instant::now());
        return None;
    };
    FAILED_DESCRIPTORS.lock().remove(&cache_key);
    LAYOUTS.lock().insert(cache_key.clone(), layout);
    if !collections.is_empty() {
        applog!(
            "[hid] descriptor for {vendor_id:04x}:{product_id:04x} {path}: {} collection(s)",
            collections.len()
        );
    }
    DESCRIPTORS.lock().insert(cache_key, collections.clone());
    Some(collections)
}

/// The collections of one interface group, merged across its paths - the app
/// presents a device's interfaces as one synthetic device (see
/// `tauri-hid-device.ts`), so this is that device's `collections`.
///
/// Best-effort: an interface whose descriptor cannot be read, or does not
/// parse, contributes nothing when *no* descriptor on the device parses (e.g.
/// macOS, where callers fall back to vendor-id matching). When at least one
/// sibling interface on the same composite device *did* parse, any failed
/// sibling still contributes its OS-enumerated `(usage_page, usage)` so
/// collection-page matchers (such as Logitech's 0xFF00 / 0xFF43) are not
/// blinded by a single busy or unreadable interface.
fn interface_collections(
    api: &HidApi,
    vendor_id: u16,
    product_id: u16,
    infos: &[&hidapi::DeviceInfo],
    extra_paths: &[String],
) -> Vec<CollectionInfo> {
    let mut merged: Vec<CollectionInfo> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut failed_usages: Vec<(u16, u16)> = Vec::new();

    for info in infos {
        let path = info.path().to_string_lossy().into_owned();
        seen_paths.insert(path.clone());
        match read_descriptor_for_path(api, vendor_id, product_id, info.path(), &path) {
            Some(collections) if !collections.is_empty() => merged.extend(collections),
            _ => {
                let page = info.usage_page();
                if page != 0 {
                    failed_usages.push((page, info.usage()));
                }
            }
        }
    }

    // On Windows, also inspect SetupDi sub-collection paths (`&colNN`) that
    // hidapi's own enumeration may have skipped.
    for path in extra_paths {
        if seen_paths.iter().any(|seen| seen.eq_ignore_ascii_case(path)) {
            continue;
        }
        if let Ok(cpath) = CString::new(path.as_str()) {
            if let Some(collections) =
                read_descriptor_for_path(api, vendor_id, product_id, &cpath, path)
            {
                merged.extend(collections);
            }
        }
    }

    if !merged.is_empty() {
        for (usage_page, usage) in failed_usages {
            let already = merged
                .iter()
                .any(|c| c.usage_page == usage_page && c.usage == usage);
            if !already {
                merged.push(CollectionInfo {
                    usage_page,
                    usage,
                    ..CollectionInfo::default()
                });
            }
        }
    }

    merged
}

/// Runs `f` against the shared `HidApi`, initializing it on first use and
/// refreshing its device list (cheap - no manager teardown/recreation) on
/// every later call. Non-exclusive open is set once, right after creation -
/// see the module docs above for why this is the actual freeze fix.
///
/// `try_lock`, never `lock`: hidapi's macOS enumerator pumps the *calling
/// thread's* run loop while it waits for IOKit (`process_pending_events` →
/// `CFRunLoopRunInMode`, hid.c:492), and both callers here run on the main
/// thread. That pumped run loop services the webview's next `invoke`, which
/// lands back in this function on the same thread while the outer call still
/// holds the guard - so a blocking `lock()` can never succeed on that path.
/// It deadlocked exactly that way: `sample` of the frozen app showed the main
/// thread parked in `__psynch_cvwait` under `hid_list_interfaces` →
/// `with_hid_api` → `lock_slow`, nested inside `hid_open` →
/// `refresh_devices` → `hid_enumerate` → `CFRunLoopRunInMode`, with the
/// window painted but not responding and the mouse still attached. Reporting
/// BUSY instead unwinds the nested run loop so the outer call can finish, and
/// "busy" is the truth: this process is already mid-enumeration on the device.
fn with_hid_api<T>(
    handle: &HidApiHandle,
    f: impl FnOnce(&mut HidApi) -> Result<T, String>,
) -> Result<T, String> {
    let Some(mut guard) = handle.0.try_lock() else {
        applog!("[hid] with_hid_api: re-entered while an enumeration was in flight");
        return Err(HID_BUSY.to_string());
    };
    match guard.as_mut() {
        Some(api) => {
            api.refresh_devices().map_err(|error| error.to_string())?;
        }
        None => {
            let api = HidApi::new().map_err(|error| error.to_string())?;
            // CONFIRMED on real hardware: exclusive open freezes the
            // device's own input (mouse cursor/keyboard keys) the moment
            // it's opened - reproduced even with the shortest possible
            // open/one-read/close window, so duration was never the
            // mitigating factor. Non-exclusive avoids that entirely. The
            // real cost: at least one device's (Endgame Gear OP1-8K)
            // GetFeatureReport-based protocol needs exclusive access to
            // answer at all and fails outright non-exclusively - a genuine
            // conflict between "don't freeze the user's hardware" and
            // "every protocol variant works." Freezing real input is the
            // worse failure mode, so non-exclusive wins here. A device
            // whose protocol needs exclusive access is a documented gap
            // (see brands.ts), not something to solve by reintroducing the
            // freeze.
            //
            // `set_open_exclusive` only exists on Darwin (hidapi-rs gates it
            // behind `#[cfg(target_os = "macos")]` - CONFIRMED by reading
            // its own doc comment: "By default on Darwin platform all
            // devices ... are opened in exclusive mode"). Windows/Linux
            // don't share that exclusive-by-default behavior in the first
            // place, so there's nothing here to turn off on those
            // platforms.
            #[cfg(target_os = "macos")]
            api.set_open_exclusive(false);
            *guard = Some(api);
        }
    }
    f(guard.as_mut().expect("just initialized above"))
}

/// The vendors with a connected interface on this collection, for firmware any
/// vendor may ship (VIA). Only lists devices; nothing is opened.
pub fn hid_vendors_with_usage(api_handle: &HidApiHandle, usage_page: u16, usage: u16) -> Result<Vec<u16>, String> {
    with_hid_api(api_handle, |api| {
        let mut vendors: Vec<u16> = api
            .device_list()
            .filter(|info| info.usage_page() == usage_page && info.usage() == usage)
            .map(|info| info.vendor_id())
            .collect();
        vendors.sort_unstable();
        vendors.dedup();
        Ok(vendors)
    })
}

// hid_list_interfaces and hid_open stay synchronous (blocking the main
// thread) deliberately, unlike every other command below: they're the two
// that touch `HidApi` itself - `HidApi::new()`/`refresh_devices()`/
// `open_path()`, the calls that actually open a device handle through
// macOS's IOHIDManager, as opposed to reading/writing an already-open one.
// Making them `async fn` (moving that off the main thread, onto Tokio's
// runtime) reproduced a real hang requiring a force-quit - every prior
// successful connect this session happened with these on the main thread,
// and there is no equivalent evidence they're safe off it the way the
// reader threads' plain read()/write() on an open handle demonstrably are
// (those have run on a spawned thread since the very start of this file's
// history without incident). Left blocking here; the high-frequency calls
// during a `readStatus()` walk - the ones that actually caused the original
const LOGITECH_VENDOR_ID: u16 = 0x046d;

/// On Linux, `hid-logitech-dj` exposes every mouse paired to a Lightspeed/Unifying
/// receiver (`046d:c5xx`) as a *second* virtual hidraw node with a wireless PID
/// in `0x4000..=0x40FF` (e.g. `046d:40a9` alongside `046d:c547`). Skip those
/// duplicates when a Logitech receiver is already present.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_linux_logitech_dj_duplicate(
    vendor_id: u16,
    product_id: u16,
    has_logitech_receiver: bool,
) -> bool {
    vendor_id == LOGITECH_VENDOR_ID
        && (0x4000..=0x40FF).contains(&product_id)
        && has_logitech_receiver
}

/// Logitech wireless headsets, speakers, microphones, and webcams expose the
/// same HID++ vendor usage page as Logitech mice (e.g. `046d:0aba` PRO X
/// Wireless Gaming Headset). Skip them up front so they don't show up as
/// broken mouse cards.
fn is_non_mouse_logitech_audio(vendor_id: u16, product_id: u16, product_string: &str) -> bool {
    if vendor_id != LOGITECH_VENDOR_ID {
        return false;
    }
    if (0x0A00..=0x0AFF).contains(&product_id) {
        return true;
    }
    let lower = product_string.to_ascii_lowercase();
    ["headset", "headphone", "speaker", "microphone", "webcam", "camera", "brio"]
        .iter()
        .any(|kw| lower.contains(kw))
}

// UI freeze - are the ones below that stayed async.
pub fn hid_list_interfaces(
    api_handle: &HidApiHandle,
    vendor_ids: Vec<u16>,
) -> Result<Vec<HidInterface>, String> {
    with_hid_api(api_handle, |api| {
        let mut groups: HashMap<(u16, u16), Vec<&hidapi::DeviceInfo>> = HashMap::new();
        for info in api.device_list() {
            if !vendor_ids.contains(&info.vendor_id()) {
                continue;
            }
            applog!(
                "[hid] enumerate: vid={:04x} pid={:04x} path={} usage_page={:04x} usage={:04x} product={:?}",
                info.vendor_id(), info.product_id(),
                info.path().to_string_lossy(),
                info.usage_page(), info.usage(),
                info.product_string(),
            );
            groups
                .entry((info.vendor_id(), info.product_id()))
                .or_default()
                .push(info);
        }

        // On Windows, also enumerate device-interface paths via SetupDi*
        // that hidapi may have skipped (sub-collection paths with &colNN
        // in the device-id).  Record their paths so both `interface_collections`
        // and `hid_open` can see them.
        #[cfg(target_os = "windows")]
        let windows_extra: HashMap<(u16, u16), Vec<String>> = {
            let targets: HashSet<(u16, u16)> = groups.keys().copied().collect();
            let extra_paths = windows_hid_enumerate::enumerate_paths_batch(&targets);
            // Log paths that Windows found but hidapi missed
            for ((vid, pid), paths) in &extra_paths {
                let existing: HashSet<String> = groups
                    .get(&(*vid, *pid))
                    .map(|v| {
                        v.iter()
                            .map(|i| i.path().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                for path in paths {
                    applog!("[hid] windows enumerate: vid={vid:04x} pid={pid:04x} path={path}");
                    if !existing.contains(path.as_str()) {
                        applog!(
                            "[hid] windows extra path for {vid:04x}:{pid:04x}: {path}"
                        );
                    }
                }
            }
            // Store extra paths in a global so hid_open can retrieve them
            // Another listing's vendors (mice, then keyboards) keep theirs.
            let mut stored = EXTRA_WINDOWS_PATHS.lock();
            stored.retain(|(vid, _), _| !vendor_ids.contains(vid));
            for ((vid, pid), paths) in &extra_paths {
                stored.insert((*vid, *pid), paths.clone());
            }
            drop(stored);
            extra_paths
        };

        #[cfg(target_os = "linux")]
        let has_logitech_receiver = groups
            .keys()
            .any(|&(vid, pid)| vid == LOGITECH_VENDOR_ID && (0xC500..=0xC5FF).contains(&pid));

        let mut result: Vec<HidInterface> = Vec::new();
        for ((vendor_id, product_id), infos) in groups {
            #[cfg(target_os = "linux")]
            if is_linux_logitech_dj_duplicate(vendor_id, product_id, has_logitech_receiver) {
                applog!(
                    "[hid] skipping Linux hid-logitech-dj virtual sub-device {:04x}:{:04x} (already exposed via USB receiver)",
                    vendor_id,
                    product_id
                );
                continue;
            }
            let product_string = infos
                .iter()
                .find_map(|info| info.product_string())
                .unwrap_or("")
                .to_string();
            if is_non_mouse_logitech_audio(vendor_id, product_id, &product_string) {
                applog!(
                    "[hid] skipping non-mouse Logitech audio/video device {:04x}:{:04x} ({})",
                    vendor_id,
                    product_id,
                    product_string
                );
                continue;
            }
            let manufacturer_string = infos
                .iter()
                .find_map(|info| info.manufacturer_string())
                .unwrap_or("")
                .to_string();
            #[cfg(target_os = "windows")]
            let extra_all: &[String] = windows_extra
                .get(&(vendor_id, product_id))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            #[cfg(not(target_os = "windows"))]
            let extra_all: &[String] = &[];
            // A Logitech receiver whose paired peripherals appear as separate
            // USB composite functions gets one device entry per function;
            // merging them left every function but the first unreachable.
            let families = if vendor_id == LOGITECH_VENDOR_ID {
                hidpp_families(&infos)
            } else {
                Vec::new()
            };
            if vendor_id == LOGITECH_VENDOR_ID {
                record_live_family_count(vendor_id, product_id, families.len());
            }
            let bindings = if families.is_empty() {
                Vec::new()
            } else {
                bind_family_keys(vendor_id, product_id, &families)
            };
            let base = interface_key(vendor_id, product_id);
            let separate = families.len() > 1
                || bindings.iter().any(|(_, key)| key != &base);
            let partitions: Vec<(Option<String>, String, Vec<&hidapi::DeviceInfo>)> = if separate {
                bindings
                    .into_iter()
                    .map(|(family, key)| {
                        let members: Vec<&hidapi::DeviceInfo> = infos
                            .iter()
                            .copied()
                            .filter(|info| {
                                path_family(&info.path().to_string_lossy()).as_deref()
                                    == Some(family.as_str())
                            })
                            .collect();
                        (Some(family), key, members)
                    })
                    .collect()
            } else {
                vec![(None, base.clone(), infos.clone())]
            };
            for (family, key, members) in partitions {
                let part_product_string = members
                    .iter()
                    .find_map(|info| info.product_string())
                    .unwrap_or(product_string.as_str())
                    .to_string();
                let part_manufacturer = members
                    .iter()
                    .find_map(|info| info.manufacturer_string())
                    .unwrap_or(manufacturer_string.as_str())
                    .to_string();
                let mut identity_parts: Vec<String> = members
                    .iter()
                    .map(|info| {
                        let serial = info.serial_number().unwrap_or("");
                        format!("{}|{serial}", info.path().to_string_lossy())
                    })
                    .collect();
                identity_parts.sort();
                identity_parts.dedup();
                let connection_token = identity_parts.join("\n");
                let extra: Vec<String> = extra_all
                    .iter()
                    .filter(|path| match family.as_deref() {
                        Some(wanted) => path_family(path).as_deref() == Some(wanted),
                        None => true,
                    })
                    .cloned()
                    .collect();
                if key != base {
                    applog!(
                        "[hid] {vendor_id:04x}:{product_id:04x}: separate composite function keyed {key}"
                    );
                }
                result.push(HidInterface {
                    key,
                    vendor_id,
                    product_id,
                    product_string: part_product_string,
                    manufacturer_string: part_manufacturer,
                    collections: interface_collections(api, vendor_id, product_id, &members, &extra),
                    connection_token,
                });
            }
        }
        result.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(result)
    })
}

// See the comment on hid_list_interfaces above - kept synchronous for the
// same reason.
pub fn hid_open(
    sink: ReportSink,
    api_handle: &HidApiHandle,
    registry: &HidRegistry,
    key: Option<&str>,
    vendor_id: u16,
    product_id: u16,
    preferred_usage_page: Option<u16>,
    preferred_usage: Option<u16>,
) -> Result<(), String> {
    let base_key = interface_key(vendor_id, product_id);
    let group_key = key.map(str::to_string).unwrap_or_else(|| base_key.clone());
    let physical_key = group_key.split('/').next().unwrap_or(group_key.as_str());
    let family_token = physical_key
        .strip_prefix(&base_key)
        .and_then(|suffix| suffix.strip_prefix('#'))
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    applog!("[hid] hid_open start {vendor_id:04x}:{product_id:04x} key={group_key}");
    {
        let mut map = registry.0.lock();
        if let Some(existing) = map.get(&group_key) {
            // Held for the session now (see `hid_close`), so a group is only
            // still valid while its reader threads are: they end when the
            // device goes away, which is exactly when the handles behind them
            // have to be replaced rather than handed back.
            //
            // `any`, not `all`: on a composite device some interfaces never
            // deliver input at all, so their readers end immediately and
            // legitimately. Only every reader being finished means the device
            // itself is gone - treating partial death as staleness reopened the
            // device on nearly every request, which is the churn holding the
            // link is meant to remove.
            let family_stale = existing.family.is_none() && is_currently_split(vendor_id, product_id);
            if !family_stale
                && !existing.disconnected.load(Ordering::Relaxed)
                && existing.readers.iter().any(|reader| !reader.is_finished())
            {
                applog!("[hid] hid_open: already open and alive, returning");
                return Ok(());
            }
            applog!("[hid] hid_open: previous handles are stale, reopening");
            if let Some(stale) = map.remove(&group_key) {
                drop(map);
                for split in &stale.splits {
                    split.stop.store(true, Ordering::Relaxed);
                }
                for reader in &stale.readers {
                    reader.thread().unpark();
                }
            }
        }
    }

    let (devices, family) = with_hid_api(api_handle, |api| {
        // `mut` looks unnecessary from a macOS build's perspective -
        // pushed into only in the #[cfg(target_os = "windows")] block
        // below, so Windows genuinely needs it mutable even though macOS
        // can't see why.
        #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
        let mut infos: Vec<_> = api
            .device_list()
            .filter(|info| {
                info.vendor_id() == vendor_id
                    && info.product_id() == product_id
            })
            .collect();
        let families = if vendor_id == LOGITECH_VENDOR_ID {
            hidpp_families(&infos)
        } else {
            Vec::new()
        };
        if vendor_id == LOGITECH_VENDOR_ID {
            record_live_family_count(vendor_id, product_id, families.len());
        }
        let selected_family: Option<String> = if families.is_empty() {
            if family_token.is_some() {
                return Err(format!("The HID interface {physical_key} is no longer connected."));
            }
            None
        } else if let Some(token) = family_token.as_deref() {
            match families.iter().find(|family| family.as_str() == token) {
                Some(family) => Some(family.clone()),
                None => {
                    return Err(format!("The HID interface {physical_key} is no longer connected."));
                }
            }
        } else if families.len() == 1 {
            // A lone family keeps the old merged-interface path unless its
            // bound key is a numbered sibling (its plain-key sibling vanished).
            let bindings = bind_family_keys(vendor_id, product_id, &families);
            if bindings[0].1 == physical_key {
                None
            } else {
                return Err(format!("The HID interface {physical_key} is no longer connected."));
            }
        } else {
            let bindings = bind_family_keys(vendor_id, product_id, &families);
            match bindings.iter().find(|(_, assigned)| assigned == physical_key) {
                Some((family, _)) => Some(family.clone()),
                None => {
                    return Err(format!("The HID interface {physical_key} is no longer connected."));
                }
            }
        };
        if let Some(family) = selected_family.as_deref() {
            infos.retain(|info| {
                path_family(&info.path().to_string_lossy()).as_deref() == Some(family)
            });
        }
        // Split order decides where `try_each` sends a request first, and a
        // split that accepts a write but never answers pins the route cache to
        // itself - every request then reads back an all-zero packet.
        //
        // A brand whose control channel is a *standard* collection names it
        // outright and it goes first: Razer is the case in point, whose driver
        // documents the channel as "the interface whose only collection is
        // Generic Desktop Mouse" (usage page 0x0001, usage 0x0002). The
        // heuristics below are the opposite of what it needs - 0x000C is
        // ranked early for the vendor case, and on the attached DeathAdder V3
        // HyperSpeed the consumer collection is the *first* split, which is
        // exactly the all-zero reply the app was reporting ("Class 0x00
        // command 0x81 returned status 0x00") while a direct probe of the
        // mouse collection answered properly.
        //
        // Everything else keeps the old ordering: Vendor-Specific collections
        // (>= 0xFF00), then Consumer Control (0x000C). On Linux, hidapi can
        // open the standard mouse pointer collection (0x0001), which often
        // acts as a black hole: it successfully accepts feature reports but
        // drops them or returns zeroes - which is why vendor collections are
        // tried first for the brands that don't declare one.
        let ranked = |page: u16, usage: u16| match (preferred_usage_page, preferred_usage) {
            (Some(preferred_page), Some(preferred)) if page == preferred_page && usage == preferred => 0,
            _ if page >= 0xFF00 => 1,
            _ if page == 0x000C => 2,
            _ => 3,
        };
        infos.sort_by_key(|info| ranked(info.usage_page(), info.usage()));
        #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
        let mut paths: Vec<String> = Vec::new();
        // One handle per *interface path* is what a split set means: the point
        // of a split is a different interface to try a request on. hidapi
        // lists one entry per usage on an interface, so one physical interface
        // shows up several times, and opening every entry gave this app
        // several IOHIDDevice handles - each with its own reader thread
        // hammering `hid_read` - onto the same device. CONFIRMED in the
        // on-disk log for the attached Razer: six opens of
        // DevSrvsID:4295095113 across usage pages 0001/000c/0001/0080, out of
        // nine splits in total, where the device really has three interfaces.
        // `infos` is already sorted by rank, so the first entry for a path is
        // the collection this brand actually wants (the mouse collection for
        // Razer).
        let mut seen_paths: HashSet<String> = HashSet::new();
        for info in infos {
            let path = info.path().to_string_lossy().into_owned();
            let (usage_page, usage) = (info.usage_page(), info.usage());
            if !seen_paths.insert(path.clone()) {
                applog!(
                    "[hid] hid_open: same interface listed again as usage_page={usage_page:04x} usage={usage:04x}, not opened twice: {path}"
                );
                continue;
            }
            applog!(
                "[hid] hid_open: hidapi path for {vendor_id:04x}:{product_id:04x}: {path} usage_page={usage_page:04x} usage={usage:04x}"
            );
            paths.push(path);
        }


        // On Windows, merge in any extra sub-collection paths that
        // hidapi missed but SetupDi enumerated.
        #[cfg(target_os = "windows")]
        {
            if let Some(extra) = EXTRA_WINDOWS_PATHS.lock().get(&(vendor_id, product_id)).cloned()
            {
                for path in &extra {
                    if let Some(family) = selected_family.as_deref() {
                        if path_family(path).as_deref() != Some(family) {
                            continue;
                        }
                    }
                    if !paths.iter().any(|p| p.eq_ignore_ascii_case(path)) {
                        applog!(
                            "[hid] hid_open: extra windows path for {vendor_id:04x}:{product_id:04x}: {path}"
                        );
                        paths.push(path.clone());
                    }
                }
            }
        }
        if paths.is_empty() {
            return Err("No matching HID interface is currently connected.".into());
        }
        // Best-effort per path: a device with several top-level collections
        // can have some open fine and others rejected for reasons that have
        // nothing to do with the collection this brand's driver actually
        // needs (a boot mouse/keyboard collection gated by macOS's Input
        // Monitoring permission, for instance, sitting alongside the vendor
        // collection a driver here actually talks to). Failing the whole
        // group over one inaccessible split would block drivers that never
        // needed that split in the first place. Only error out if literally
        // none of them opened.
        let mut opened = Vec::new();
        let mut last_error = None;
        for path in &paths {
            let c_path = match CString::new(path.as_str()) {
                Ok(c) => c,
                Err(_) => continue,
            };
            match api.open_path(&c_path) {
                Ok(device) => {
                    applog!("[hid] hid_open: successfully opened: {path}");
                    opened.push((path.clone(), device));
                }
                Err(error) => {
                    applog!("[hid] hid_open: failed to open {path}: {error}");
                    last_error = Some(error.to_string());
                }
            }
        }
        if opened.is_empty() {
            return Err(last_error.unwrap_or_else(|| "No HID interface could be opened.".into()));
        }
        applog!("[hid] hid_open: opened {} split(s)", opened.len());
        Ok((opened, selected_family))
    })?;

    let key = group_key.clone();
    // Shared across every split's reader thread for this group - see
    // `spawn_reader`'s own docs for why this exists.
    let last_reply = Arc::new(Mutex::new(None));
    let disconnected = Arc::new(AtomicBool::new(false));
    let mut splits = Vec::new();
    let mut readers = Vec::new();
    for (index, (path, device)) in devices.into_iter().enumerate() {
        let stop = Arc::new(AtomicBool::new(false));
        let cache_key = descriptor_cache_key(vendor_id, product_id, &path);
        let cached_layout = LAYOUTS.lock().get(&cache_key).cloned();
        let layout = if let Some(cached) = cached_layout {
            cached
        } else {
            // If an earlier scan skipped or failed this descriptor (e.g. inside
            // the 30s scan negative-cache window), read it now from the open
            // handle so unnumbered interfaces never snapshot an empty layout.
            let sysfs = linux_sysfs_descriptor(&path).and_then(|bytes| parse_report_descriptor(&bytes).ok());
            let parsed = sysfs.or_else(|| {
                let mut buffer = vec![0u8; MAX_DESCRIPTOR_BYTES];
                device
                    .get_report_descriptor(&mut buffer)
                    .ok()
                    .and_then(|len| parse_report_descriptor(&buffer[..len]).ok())
            });
            if let Some((collections, layout)) = parsed {
                FAILED_DESCRIPTORS.lock().remove(&cache_key);
                LAYOUTS.lock().insert(cache_key.clone(), layout.clone());
                DESCRIPTORS.lock().insert(cache_key, collections);
                layout
            } else {
                ReportLayout::default()
            }
        };
        let split = Arc::new(OpenSplit {
            device: Mutex::new(device),
            stop: stop.clone(),
            writers_waiting: AtomicUsize::new(0),
            layout,
        });
        readers.push(spawn_reader(
            sink.clone(),
            key.clone(),
            index,
            split.clone(),
            last_reply.clone(),
            disconnected.clone(),
        ));
        splits.push(split);
    }

    registry.0.lock().insert(
        group_key,
        Arc::new(OpenGroup {
            splits,
            family,
            readers,
            disconnected,
            end_reported: AtomicBool::new(false),
            routes: Mutex::new(HashMap::new()),
            silent: Mutex::new(HashSet::new()),
            last_sent: Mutex::new(HashMap::new()),
        }),
    );
    applog!("[hid] hid_open: done, registered group");
    Ok(())
}

/// Standard HID++ short/long report ids (0x10/0x11) - see `brands.ts`'s own
/// list: nearly every driver in this app that answers a request/response
/// exchange through an input report (not a plain feature report) uses these
/// two, Logitech's HID++ included.
const REQUEST_REPLY_REPORT_IDS: [u8; 2] = [0x10, 0x11];

/// How recent a byte-identical prior reply has to be to count as the SAME
/// physical report delivered twice (macOS handing it to every open split's
/// handle) rather than a coincidentally-identical reply to a later, distinct
/// request.
const DUPLICATE_DELIVERY_WINDOW: Duration = Duration::from_millis(50);

/// The last request/reply-shaped report any split's reader delivered, and
/// which split delivered it.
///
/// The split is the part that makes duplicate suppression correct, and it was
/// missing: content alone cannot tell "macOS handed this one physical report
/// to all nine handles" from "the device sent the same bytes twice, in reply
/// to two different requests". `IRoot.getFeature()` replies carry no trace of
/// what was asked, so a mouse that lacks two features in a row (a PRO X
/// Superlight's 0x1000 and 0x1001 battery features, both absent - it reports
/// through 0x1004) answers both with the same all-zero "not found" payload.
/// MEASURED on real hardware: those two replies land ~9 ms apart, well inside
/// the window, so the second was swallowed as a duplicate delivery and
/// `readStatus()` sat waiting out its 6 s request timeout - "The mouse did not
/// answer. Move it or click a button." on every single connect, reproduced 3/3
/// times, with the walk dying at request 8 of 37 every time. The same walk
/// completed before the reader/writer mutex fix above only because requests
/// were ~200 ms apart then, i.e. outside this window - the slow path was
/// hiding it.
///
/// A report's own handle always delivers it exactly once, so an identical
/// report from the SAME split is a real second reply; only a different split
/// can be macOS re-delivering one report to another handle.
struct LastReply {
    report_id: u8,
    data: Vec<u8>,
    seen_at: Instant,
    split: usize,
}

/// HID++ 2.0 error codes (byte 4 of a 0xFF error reply) - mirrors
/// `HIDPP20_ERRORS` in mouse-protocol's `logitech/index.ts`, purely so a
/// rejection is legible in these logs without needing the webview's own
/// devtools console open.
fn hidpp20_error_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 => "unknown request",
        0x02 => "invalid argument",
        0x03 => "value out of range",
        0x04 => "hardware error",
        0x05 => "Logitech internal error",
        0x06 => "invalid feature index",
        0x07 => "invalid function",
        0x08 => "device busy",
        0x09 => "unsupported",
        _ => return None,
    })
}

/// HID++ 1.0 error codes (byte 4 of a 0x8F error reply) - mirrors
/// `HIDPP10_ERRORS` in the same file.
fn hidpp10_error_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 => "invalid command",
        0x02 => "invalid address",
        0x03 => "invalid value",
        0x04 => "connection request failed",
        0x05 => "too many devices",
        0x06 => "already exists",
        0x07 => "device busy",
        0x08 => "unknown device",
        0x09 => "resource error",
        0x0a => "request unavailable",
        0x0b => "unsupported parameter value",
        0x0c => "wrong PIN code",
        _ => return None,
    })
}

/// Decodes an outgoing HID++ short/long request's own header - deviceIndex,
/// featureIndex, function id (the software id in the low nibble stripped
/// off), and parameter bytes - so a request can be matched by eye against
/// the reply (or rejection) it produced a few lines later in the log.
fn describe_hidpp_request(data: &[u8]) -> String {
    if data.len() < 3 {
        return format!("raw={data:02x?}");
    }
    let device_index = data[0];
    let feature_index = data[1];
    let function_id = data[2] >> 4;
    let params = &data[3..];
    format!(
        "hidpp deviceIndex=0x{device_index:02x} featureIndex=0x{feature_index:02x} \
         functionId=0x{function_id:02x} params={params:02x?}"
    )
}

/// Decodes an incoming report as a HID++ error notification, if it is one -
/// `[deviceIndex, 0xFF|0x8F, featureIndex, function+softwareId, errorCode]`,
/// mirroring `hidppErrorForRequest` in mouse-protocol's own driver. Returns
/// `None` for anything else (a normal reply, or a raw input/status report).
fn describe_hidpp_error(report_id: u8, data: &[u8]) -> Option<String> {
    if report_id != 0x10 && report_id != 0x11 {
        return None;
    }
    // `data` is the payload after the leading report id byte, same
    // alignment as mouse-protocol's own `report` array (WebHID strips the
    // report id out separately too, into `event.reportId`): data[0] is
    // deviceIndex, data[1] is the 0xFF/0x8F error marker, data[2] is the
    // echoed featureIndex from the rejected request, data[3] its echoed
    // function+softwareId byte, data[4] the error code.
    let marker = *data.get(1)?;
    let feature_index = *data.get(2)?;
    let function_byte = *data.get(3)?;
    let error_code = *data.get(4).unwrap_or(&0);
    let (kind, name) = match marker {
        0xff => ("HID++ 2.0", hidpp20_error_name(error_code)),
        0x8f => ("HID++ 1.0", hidpp10_error_name(error_code)),
        _ => return None,
    };
    let reason = name.unwrap_or("unknown error");
    Some(format!(
        "{kind} ERROR: featureIndex=0x{feature_index:02x} functionByte=0x{function_byte:02x} \
         code=0x{error_code:02x} ({reason})"
    ))
}

/// A read, as WebHID would hand it over: the report id apart from the data. A
/// numbered report arrives with its id first; one from an interface without
/// report ids is all data (hidapi adds nothing), and its id is 0. Where the
/// descriptor is unknown, the first byte is taken to be the id.
fn split_report(layout: &ReportLayout, read: &[u8]) -> (u8, Vec<u8>) {
    match read.split_first() {
        Some((&id, rest)) if !layout.unnumbered_input() => (id, rest.to_vec()),
        _ => (0, read.to_vec()),
    }
}

/// True when a Windows overlapped HID write stalled past hidapi's wait
/// timeout (`ERROR_IO_PENDING` / `0x000003E5`). Keeping the wedged handles
/// open for the session means every subsequent command stalls on the same
/// stuck handle, so drop the group so the next call reopens fresh handles (#85).
fn is_wedged_io_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("0x000003e5") || lower.contains("overlapped i/o")
}

fn is_access_denied_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("0x00000005")
        || lower.contains("access is denied")
        || lower.contains("access denied")
        || lower.contains("permission denied")
        || lower.contains("eacces")
}

fn is_disconnected_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("0x0000048f")
        || lower.contains("not connected")
        || lower.contains("disconnected")
        || lower.contains("no such device")
        || lower.contains("device removed")
        || lower.contains("enodev")
}

fn spawn_reader(
    sink: ReportSink,
    key: String,
    split_index: usize,
    split: Arc<OpenSplit>,
    last_reply: Arc<Mutex<Option<LastReply>>>,
    disconnected: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        const CONSECUTIVE_DATA_BURST: u32 = 8;
        let mut buffer = vec![0u8; split.layout.input_buffer_len()];
        let mut read_errors: u32 = 0;
        let mut consecutive_data: u32 = 0;
        while !split.stop.load(Ordering::Relaxed) {
            // try_lock, not lock: a query/response exchange (hid_send_report
            // / hid_get_feature_report, called from the JS driver's own
            // readStatus()) needs this same device's lock and must never
            // wait behind this loop's read - reads are continuous and
            // best-effort (missing one poll cycle is fine), but a stuck
            // query is what "Connecting…" hanging looked like. If a writer
            // currently holds the lock, skip this cycle instead of blocking
            // for it.
            //
            // CONFIRMED on real hardware, twice over. First: this alone
            // isn't enough, because read_timeout() blocks for the full
            // READ_POLL_TIMEOUT_MS while STILL HOLDING the try_lock guard,
            // and this loop went straight back into try_lock() the instant
            // that guard dropped, with nothing in between. A writer parked
            // on the blocking `.lock()` in try_each has no fairness
            // guarantee against that: macOS's pthread mutex doesn't queue a
            // parked waiter ahead of a thread that keeps re-acquiring via
            // try_lock, so this loop could win every single re-lock race
            // indefinitely - a real livelock, not a slow poll. Seen live:
            // resolveDeviceIndex walking receiver pairing slots got every
            // reply promptly right up until the write for deviceIndex=0xff,
            // whose try_each sat on "waiting for lock…" and never
            // progressed - this loop had just finished draining a backlog
            // and immediately re-entered another 200ms held read_timeout,
            // over and over, never leaving a gap for the scheduler to hand
            // the lock to the parked writer. The gap sleep below (outside
            // the lock, every iteration) is what creates that handover.
            //
            // Second, the other half of the same coin: because the writer
            // could only ever win the lock during that gap, the *length* of
            // READ_POLL_TIMEOUT_MS was the latency of every single request
            // in a walk. That is why it is 10ms now, not 200ms - see its own
            // docs for the measurements.
            if split.writers_waiting.load(Ordering::Acquire) > 0 {
                thread::sleep(Duration::from_millis(1));
                continue;
            }
            let poll_ms = if readers_are_idle() {
                READ_POLL_TIMEOUT_MS
            } else {
                READ_POLL_TIMEOUT_ACTIVE_MS
            };
            let read = match split.device.try_lock() {
                Some(device) => device.read_timeout(&mut buffer, poll_ms),
                None => {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
            };
            let mut got_data = false;
            match read {
                Ok(0) => {}
                Ok(length) => {
                    got_data = true;
                    note_activity();
                    read_errors = 0;
                    let (report_id, data) = split_report(&split.layout, &buffer[..length]);
                    // CONFIRMED on real hardware: macOS delivers the same
                    // physical report to every open split's handle, not just
                    // the one collection that actually declares it - every
                    // request/reply exchange gets emitted here once per
                    // split, not once. A driver's own reply matching keys on
                    // (deviceIndex, featureIndex, functionId), not report
                    // content, and several unrelated requests can share that
                    // key (every HID++ getFeature() call does) - so a
                    // duplicate arriving late enough to land after the next
                    // request went out gets consumed as that request's
                    // answer instead, silently corrupting whichever field
                    // was being read at the time. WebHID never has this
                    // problem: one collection is one `HIDDevice`, so a
                    // report is only ever delivered to the listener for the
                    // collection that actually declared it. Collapsing an
                    // exact repeat of the immediately preceding
                    // request/reply-shaped report is the equivalent fix
                    // here. Left unrestricted to every report id - a raw
                    // input stream (movement, clicks) can legitimately
                    // repeat the same idle payload many times in a row, and
                    // collapsing those would silently drop real reports.
                    //
                    // CONFIRMED on real hardware this needs a time window too,
                    // not a bare content match: an IRoot.getFeature() "not
                    // found" reply carries no trace of which feature id was
                    // asked (deviceIndex, echoed featureIndex=0, echoed
                    // functionId, all-zero payload) - so two DIFFERENT,
                    // genuinely sequential getFeature() calls that both come
                    // back "not found" are byte-for-byte identical. A bare
                    // content-match dedup silently ate the second one
                    // (getFeature(0x1001) after getFeature(0x1000), both
                    // absent on this mouse) and readStatus() hung waiting
                    // for a reply that was dropped, not missing.
                    //
                    // A time window alone turned out NOT to be enough either,
                    // and that is the state this was in: a healthy link
                    // answers a short HID++ request in ~9 ms (measured, see
                    // LastReply), so two identical replies to two consecutive
                    // requests land *inside* any window wide enough to catch
                    // macOS's duplicate deliveries - and swallowing the
                    // second one fails the whole walk. `LastReply`'s split is
                    // what actually separates the two cases: one physical
                    // report is delivered to every split's handle exactly
                    // once each, so identical bytes from a *different* split
                    // are that duplication, while identical bytes from the
                    // same split are a new, real reply.
                    let mut last = last_reply.lock();
                    let is_duplicate = REQUEST_REPLY_REPORT_IDS.contains(&report_id)
                        && matches!(
                            last.as_ref(),
                            Some(previous)
                                if previous.split != split_index
                                    && previous.report_id == report_id
                                    && previous.data == data
                                    && previous.seen_at.elapsed() < DUPLICATE_DELIVERY_WINDOW
                        );
                    if is_duplicate {
                        continue;
                    }
                    if REQUEST_REPLY_REPORT_IDS.contains(&report_id) {
                        *last = Some(LastReply {
                            report_id,
                            data: data.clone(),
                            seen_at: Instant::now(),
                            split: split_index,
                        });
                    }
                    drop(last);
                    // Only log HID++ protocol traffic (report ids 0x10/0x11),
                    // and only once it's cleared the dedup check above - not
                    // every raw report a split hands us. The continuous
                    // stream of movement/click/battery-poll reports on other
                    // report ids is real and gets emitted below same as
                    // always, it's just not useful to print: at full poll
                    // rate it drowns the handful of request/reply lines that
                    // actually matter for debugging a connect in thousands of
                    // irrelevant ones.
                    if REQUEST_REPLY_REPORT_IDS.contains(&report_id) {
                        applog!(
                            "[hid] reader {key}: got {length} bytes, reportId=0x{report_id:02x} data={data:02x?}"
                        );
                        if let Some(decoded) = describe_hidpp_error(report_id, &data) {
                            applog!("[hid] reader {key}: *** {decoded} ***");
                        }
                    }
                    sink(HidInputReportPayload {
                        key: key.clone(),
                        report_id,
                        data,
                    });
                }
                Err(error) => {
                    let message = error.to_string();
                    if is_disconnected_error(&message) {
                        applog!("[hid] reader {key}: device disconnected, stopping reader: {message}");
                        disconnected.store(true, Ordering::Relaxed);
                        split.stop.store(true, Ordering::Relaxed);
                        break;
                    }
                    // A HID collection that refuses ReadFile with ERROR_ACCESS_DENIED
                    // (e.g. a system-protected boot/input collection on Windows) will
                    // fail forever on this handle. Stop this split's reader cleanly
                    // without marking the whole device disconnected (#125).
                    if is_access_denied_error(&message) {
                        applog!("[hid] reader {key}: read access denied, stopping split reader: {message}");
                        split.stop.store(true, Ordering::Relaxed);
                        break;
                    }
                    // Not always transient: a collection Windows will not let
                    // this process read fails forever. Back off so a broken
                    // split cannot spin at the normal cadence, and report the
                    // first failure only.
                    read_errors = read_errors.saturating_add(1);
                    if read_errors == 1 {
                        applog!("[hid] reader {key}: read failed, backing off: {message}");
                    }
                    let shift = read_errors.saturating_sub(1).min(6);
                    let backoff = READ_ERROR_BACKOFF_MS
                        .saturating_mul(1 << shift)
                        .min(READ_ERROR_BACKOFF_MAX_MS);
                    thread::sleep(Duration::from_millis(backoff));
                }
            }
            // Only sleep between polls when a writer is waiting, no report
            // arrived, or a chatty stream has exceeded the short burst budget
            // (so request/reply walks stay instant while a continuous 1-8 kHz
            // stream can never peg a CPU core at 100%).
            if split.writers_waiting.load(Ordering::Acquire) > 0 {
                consecutive_data = 0;
                thread::sleep(Duration::from_millis(1));
            } else if got_data {
                consecutive_data = consecutive_data.saturating_add(1);
                if consecutive_data >= CONSECUTIVE_DATA_BURST {
                    consecutive_data = 0;
                    thread::sleep(Duration::from_millis(1));
                }
            } else {
                consecutive_data = 0;
                thread::sleep(Duration::from_millis(READ_IDLE_GAP_MS));
                // Quiet for a while: wait longer, still with no lock held. A request
                // unparks this (see `wake_readers`); see `IDLE_BACKOFF`.
                if readers_are_idle() {
                    thread::park_timeout(IDLE_PARK);
                }
            }
        }
    })
}

pub fn hid_close(
    _registry: &HidRegistry,
    _key: &str,
    vendor_id: u16,
    product_id: u16,
) -> Result<(), String> {
    // Deliberately does NOT release anything. Every protocol driver calls
    // `close()` at the end of a walk, and honouring it meant the app closed
    // and reopened the device on every status read: a full enumeration plus
    // one open per split, and - worse - a fresh `OpenGroup`, throwing away
    // what the app had learned about which split actually answers (see
    // `OpenGroup::silent` and `last_sent`). The handles, the reader threads and
    // that knowledge now live until the process exits. `hid_open` still
    // replaces a group whose interfaces have gone, so unplugging is handled.
    applog!("[hid] hid_close {vendor_id:04x}:{product_id:04x}: kept open for the session");
    Ok(())
}

pub fn hid_send_report(
    registry: &HidRegistry,
    key: &str,
    vendor_id: u16,
    product_id: u16,
    report_id: u8,
    data: Vec<u8>,
) -> Result<(), String> {
    applog!(
        "[hid] hid_send_report {vendor_id:04x}:{product_id:04x} reportId=0x{report_id:02x} {}",
        describe_hidpp_request(&data),
    );
    let result = with_open_group(registry, key, vendor_id, product_id, |group| {
        let mut frame = Vec::with_capacity(data.len() + 1);
        frame.push(report_id);
        frame.extend_from_slice(&data);
        // Route output reports only to splits whose descriptor declares the
        // report id (falling back to all splits when no descriptor declares
        // it). Avoids touching non-declaring / OS-owned collections and paying
        // per-split lock waits when the declaring control split stalls (#85).
        send_each(&group.splits, &frame, false, vendor_id == RAZER_VENDOR_ID, true)
    });
    if let Err(error) = &result {
        drop_group_if_disconnected(registry, key, vendor_id, product_id, error);
    }
    applog!("[hid] hid_send_report done: {result:?}");
    result
}

pub fn hid_send_feature_report(
    registry: &HidRegistry,
    key: &str,
    vendor_id: u16,
    product_id: u16,
    report_id: u8,
    data: Vec<u8>,
) -> Result<(), String> {
    applog!(
        "[hid] hid_send_feature_report {vendor_id:04x}:{product_id:04x} reportId=0x{report_id:02x} {}",
        describe_hidpp_request(&data),
    );
    let result = with_open_group(registry, key, vendor_id, product_id, |group| {
        let mut frame = Vec::with_capacity(data.len() + 1);
        frame.push(report_id);
        frame.extend_from_slice(&data);
        // Remembered so a read that echoes these bytes back is recognised as
        // silence rather than an answer - see `is_unprocessed_echo`.
        group.last_sent.lock().insert(report_id, data.clone());
        // Restrict to declaring interfaces when descriptors are readable,
        // falling back to all splits only when no descriptor declares the report.
        let declaring_only = feature_reports_declaring_only(vendor_id, product_id);
        send_each(
            &group.splits,
            &frame,
            true,
            vendor_id == RAZER_VENDOR_ID,
            declaring_only,
        )
    });
    if let Err(error) = &result {
        drop_group_if_disconnected(registry, key, vendor_id, product_id, error);
    }
    applog!("[hid] hid_send_feature_report done: {result:?}");
    result
}

pub fn hid_get_input_report(
    registry: &HidRegistry,
    key: &str,
    vendor_id: u16,
    product_id: u16,
    report_id: u8,
    length: usize,
) -> Result<Vec<u8>, String> {
    applog!("[hid] hid_get_input_report {vendor_id:04x}:{product_id:04x} reportId=0x{report_id:02x} length={length}");
    let result = with_open_group(registry, key, vendor_id, product_id, |group| {
        let mut result: Option<Vec<u8>> = None;
        let outcome = try_each(&group.splits, &group.routes, &group.silent, report_id, false, false, None, |device, _layout| {
            let mut buffer = vec![0u8; length + 1];
            buffer[0] = report_id;
            let read = device
                .get_input_report(&mut buffer)
                .map_err(|error| error.to_string())?;
            let data_end = read.min(buffer.len());
            if data_end == 0 {
                return Err("input report read returned 0 bytes".to_string());
            }
            result = Some(buffer[1..data_end].to_vec());
            // Input reports are noise-prone by nature - a mouse's idle report
            // really is zeros - so an empty one is not treated as silence.
            Ok(SplitAnswer::Answered)
        });
        outcome.and(result.ok_or_else(|| "no split returned data".to_string()))
    });
    if let Err(error) = &result {
        drop_group_if_disconnected(registry, key, vendor_id, product_id, error);
    }
    applog!("[hid] hid_get_input_report done: {result:?}");
    result
}
pub fn hid_get_feature_report(
    registry: &HidRegistry,
    key: &str,
    vendor_id: u16,
    product_id: u16,
    report_id: u8,
    length: usize,
) -> Result<Vec<u8>, String> {
    applog!("[hid] hid_get_feature_report {vendor_id:04x}:{product_id:04x} reportId=0x{report_id:02x} length={length}");
    let result = with_open_group(registry, key, vendor_id, product_id, |group| {
        let mut result: Option<Vec<u8>> = None;
        let expected_len = group
            .last_sent
            .lock()
            .get(&report_id)
            .map(|d| d.len() + 1);
        let outcome = try_each(
            &group.splits,
            &group.routes,
            &group.silent,
            report_id,
            true,
            feature_reports_declaring_only(vendor_id, product_id),
            expected_len,
            |device, layout| {
            // `length` is the caller's idea of how much to ask for and is often
            // far too small: the adapter in this app passes a flat 90 for every
            // feature read, while a device can declare a much longer report
            // under the same id family - Endgame Gear's OP1 8K declares its
            // config report 0xa0 as 1040 payload bytes, and asking Windows for
            // 90 of them fails outright (ERROR_INVALID_PARAMETER) instead of
            // truncating. The descriptor knows the real length, so use it: the
            // larger of the two, never smaller than what the caller asked for.
            let mut buffer = vec![0u8; feature_read_len(layout, report_id, length)];
            buffer[0] = report_id;
            let read = device
                .get_feature_report(&mut buffer)
                .map_err(|error| error.to_string())?;
            // hidapi's get_feature_report puts the report ID at buf[0] and
            // data at buf[1..].  On all platforms the return value includes
            // the report-ID byte (Linux ioctl HIDIOCGFEATURE returns total
            // bytes placed in the buffer; Windows returns the same).
            // WebHID's receiveFeatureReport strips the report ID, so we
            // must strip it here to match the browser API contract.
            let data = feature_payload(&buffer, read)?;
            // An interface that accepted the request but does not carry the
            // device's traffic either answers with an all-zero packet or echoes
            // the request straight back. CONFIRMED for this app's own Razer:
            // with two mouse-collection splits on the receiver, the first by
            // rank replies to every command with our own bytes and status 0x00
            // ("Class 0x04 command 0x05 returned status 0x00") while the mouse
            // is working fine - the desktop's cursor proves it, because the
            // desktop is served by the other interface. Counting that as an
            // answer is what pinned `routes` to the dead interface and made the
            // device look asleep. Report it as silence so `try_each` moves on
            // and never caches this split for the id.
            let echoed = {
                let sent = group.last_sent.lock();
                is_unprocessed_echo(&data, sent.get(&report_id))
            };
            if echoed || data.iter().all(|byte| *byte == 0) {
                result = Some(data);
                return Ok(SplitAnswer::Silent);
            }
            result = Some(data);
            Ok(SplitAnswer::Answered)
        });
        // Every split silent: hand the empty packet back rather than inventing
        // an error the protocol layer cannot describe (a genuinely dead device
        // should produce its own status, as it did before this check existed).
        match outcome {
            Ok(()) => result.ok_or_else(|| "no split returned data".to_string()),
            Err(error) => match result {
                Some(data) => Ok(data),
                None => Err(error),
            },
        }
    });
    if let Err(error) = &result {
        drop_group_if_disconnected(registry, key, vendor_id, product_id, error);
    }
    applog!("[hid] hid_get_feature_report done: {result:?}");
    result
}

/// Runs `operation` against the open splits for a group (plus its
/// report-id→split route cache - see `OpenGroup::routes`), trying every
/// split in turn on a cache miss - the report id in question may only be
/// declared on one of them, same reasoning as the Node adapter's
/// `sendReport`/`receiveFeatureReport`.
fn with_open_group<T>(
    registry: &HidRegistry,
    key: &str,
    _vendor_id: u16,
    _product_id: u16,
    operation: impl FnOnce(&OpenGroup) -> Result<T, String>,
) -> Result<T, String> {
    let group = registry
        .0
        .lock()
        .get(key)
        .cloned()
        .ok_or_else(|| "This HID interface is not open.".to_string())?;
    wake_readers(&group);
    operation(&group)
}

/// Every split index, with the interfaces whose descriptor declares the report
/// in question first, in their original order otherwise. An interface that
/// cannot carry a report is what a device's *sibling* collections are on a
/// composite device, and trying one of them first is not merely wasted: the
/// write is *accepted* there while its firmware never forwards it, so
/// first-accept-wins returned success while the device never saw the command.
/// When no interface's descriptor is known (a platform where descriptors cannot
/// be read) every flag is false and nothing is reordered.
fn declaring_first(declares: &[bool]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..declares.len()).collect();
    // Stable: equal keys (every interface declaring it, or none) keep the
    // ranked enumeration order the rest of this file relies on.
    order.sort_by_key(|index| !declares[*index]);
    order
}

/// Sends one report to the group's interfaces.
///
/// With `fan_out` - which is Razer only, mirroring OpenMouse-Bridge: its
/// `send_report` routes by *declared report ids* wherever a report descriptor
/// parses, and only inspects nothing for Razer, fanning the command out to
/// every interface instead. Which of a composite receiver's interfaces reaches
/// the mouse is not knowable from the outside, so the command is written to all
/// of them and whichever one is live processes it. Writing only to the first
/// interface that merely *accepts* the write - which is what this app did -
/// leaves the command on an interface that never forwards it, and the read that
/// follows finds no answer at all.
///
/// Every other brand keeps first-accept-wins: their interfaces are the ones the
/// protocol can route, and the Logitech path in particular is built on a
/// HID++ control interface that should not be written to through its sibling
/// collections.
///
/// Ordering comes from the descriptors (see `declaring_first`), so the
/// interface a report id belongs to is tried before ones that cannot carry it.
/// The error returned when everything fails is the one from an interface that
/// *does* declare the report - the sibling collections' "Incorrect function"
/// says only that they have no such report, which is why the message the user
/// saw named a mouse collection while the vendor collection's real failure went
/// unreported.
/// With `declaring_only` (see `feature_reports_declaring_only`), the interfaces
/// that do not declare the report are never written to at all.
fn send_each(
    splits: &[Arc<OpenSplit>],
    frame: &[u8],
    feature: bool,
    fan_out: bool,
    declaring_only: bool,
) -> Result<(), String> {
    let mut sent = false;
    let mut last_error = None;
    let mut declaring_error = None;
    let mut split_errors: Vec<(usize, String)> = Vec::new();
    let report_id = frame.first().copied().unwrap_or(0);
    let declares: Vec<bool> = splits
        .iter()
        .map(|split| split.layout.declares(report_id, feature))
        .collect();
    let mut order = if declaring_only {
        declaring_only_splits(&declares)
    } else {
        declaring_first(&declares)
    };
    // When multiple interfaces declare the same feature report id with
    // different sizes (e.g. WLMouse Beast X V2's 64-byte config interface and
    // 512-byte LCD interface, both on report id 0), try exact-length matches
    // before other declaring interfaces.
    if feature {
        order.sort_by_key(|&index| {
            let exact = splits[index].layout.feature_buffer_len(report_id) == Some(frame.len());
            (!exact, !declares[index])
        });
    }
    for index in order {
        let split = &splits[index];
        let declares = declares[index];
        let device = WriterLock::acquire(split);
        let outcome = if feature {
            device.send_feature_report(frame)
        } else {
            device.write(frame).map(|_| ())
        };
        match outcome {
            Ok(_) => {
                sent = true;
                if !fan_out {
                    return Ok(());
                }
            }
            Err(error) => {
                let msg = error.to_string();
                if declares && declaring_error.is_none() {
                    declaring_error = Some(msg.clone());
                }
                split_errors.push((index, msg.clone()));
                last_error = Some(msg);
            }
        }
    }
    if sent {
        Ok(())
    } else {
        for (index, msg) in split_errors {
            applog!("[hid] send_each: split {index} failed: {msg}");
        }
        Err(declaring_error
            .or(last_error)
            .unwrap_or_else(|| "No HID interface accepted the request.".to_string()))
    }
}

/// Drops a group whose handles no longer work, so the next call reopens the
/// device from a fresh enumeration.
///
/// `try_each` only gives up when *every* split has failed at the HID level -
/// "hidapi error: Device is disconnected" after a receiver is unplugged, which
/// is exactly what the app hit once it started holding handles for the session
/// (see `hid_close`): the readers stay blocked in `hid_read` on a vanished
/// device rather than finishing, so reader liveness cannot be the staleness
/// test, and without this the dead handles would be handed back forever.
/// Drops cached handles for any `(vendor_id, product_id)` belonging to
/// `queried_vendors` that is no longer present in the latest USB/HID
/// enumeration, so a subsequent replug always opens fresh handles instead of
/// hitting stale ones on the first read.
pub fn hid_prune_disconnected(registry: &HidRegistry, queried_vendors: &[u16], present_keys: &[String]) {
    let missing: Vec<String> = {
        let map = registry.0.lock();
        map.keys()
            .filter(|key| {
                let vendor = u16::from_str_radix(key.split(':').next().unwrap_or(""), 16).ok();
                vendor.is_some_and(|vid| queried_vendors.contains(&vid)) && !present_keys.contains(key)
            })
            .cloned()
            .collect()
    };
    for key in missing {
        drop_group(registry, &key);
    }
}

pub fn hid_take_ended(registry: &HidRegistry) -> Vec<String> {
    registry
        .0
        .lock()
        .iter()
        .filter(|(_, group)| group.disconnected.load(Ordering::Relaxed) && !group.end_reported.swap(true, Ordering::Relaxed))
        .map(|(key, _)| key.clone())
        .collect()
}

fn drop_group_if_disconnected(registry: &HidRegistry, key: &str, vendor_id: u16, product_id: u16, error: &str) {
    let _ = (vendor_id, product_id);
    let flagged = registry
        .0
        .lock()
        .get(key)
        .is_some_and(|group| group.disconnected.load(Ordering::Relaxed));
    if flagged || is_disconnected_error(error) || is_wedged_io_error(error) {
        drop_group(registry, key);
    }
}

fn drop_group(registry: &HidRegistry, key: &str) {
    if let Some(group) = registry.0.lock().remove(key) {
        applog!("[hid] dropped the handles for {key}: they no longer work");
        for split in &group.splits {
            split.stop.store(true, Ordering::Relaxed);
        }
        for reader in &group.readers {
            reader.thread().unpark();
        }
        // Readers are deliberately not joined: they are the ones blocked in
        // `hid_read` on the vanished device, and the OS returns them on its own
        // schedule. Joining would block this command on exactly that.
    }
}

/// What one split did with a request. `Silent` is this app's own term for an
/// interface that accepted it and answered with an empty packet - a receiver
/// interface that is up but not carrying the mouse's traffic. See
/// `hid_get_feature_report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitAnswer {
    Answered,
    Silent,
}

/// True when a reply is byte-for-byte the request that preceded it: the
/// interface echoed it back instead of answering. CONFIRMED for this app's own
/// Razer - with two mouse-collection splits on one receiver, the first by rank
/// replies to every command with our own bytes and status 0x00
/// ("Class 0x04 command 0x05 returned status 0x00") while the mouse works fine
/// on the desktop, because the desktop is served by the other interface.
/// Counting that as an answer is what pinned `routes` to the dead one. An
/// honest reply carries something the request did not: a status, a value, an
/// error code.
fn is_unprocessed_echo(reply: &[u8], last_sent: Option<&Vec<u8>>) -> bool {
    match last_sent {
        Some(sent) if !sent.is_empty() && sent.len() == reply.len() => sent.as_slice() == reply,
        _ => false,
    }
}

/// The payload of a feature-report read: `buffer[1..read]`, with the
/// report-ID byte stripped and `read` clamped to the buffer.
///
/// A 0-byte read carries not even the report-ID byte, so there is nothing to
/// strip. It happens while a device is dropping off the bus (seen on a Razer
/// Viper 8KHz mid-re-enumeration), and slicing `buffer[1..0]` used to panic
/// the HID I/O thread. It is reported as this split's error instead, so
/// `try_each` moves on to the next split.
fn feature_payload(buffer: &[u8], read: usize) -> Result<Vec<u8>, String> {
    let data_end = read.min(buffer.len());
    if data_end == 0 {
        return Err("feature report read returned 0 bytes".to_string());
    }
    Ok(buffer[1..data_end].to_vec())
}

/// Buffer size for a feature-report read of `report_id` on one interface,
/// including the report-id byte.
///
/// The descriptor is authoritative: Windows rejects a read *shorter* than the
/// declared report (ERROR_INVALID_PARAMETER), and some receivers reject a read
/// *longer* than it too - the WLMouse 8K receiver answers
/// `ERROR_GEN_FAILURE` when asked for 90 bytes of its declared 64-byte config
/// report. Only when the interface declares no such report (Razer's
/// undocumented 90-byte reports, say) does the caller's request decide the size.
fn feature_read_len(layout: &ReportLayout, report_id: u8, requested: usize) -> usize {
    layout
        .feature_buffer_len(report_id)
        .unwrap_or_else(|| requested.saturating_add(1))
}

fn try_each(
    splits: &[Arc<OpenSplit>],
    routes: &Mutex<HashMap<(u8, usize), usize>>,
    silent: &Mutex<HashSet<usize>>,
    report_id: u8,
    feature: bool,
    declaring_only: bool,
    expected_len: Option<usize>,
    mut operation: impl FnMut(&hidapi::HidDevice, &ReportLayout) -> Result<SplitAnswer, String>,
) -> Result<(), String> {
    // Try whichever split answered this exact (report_id, expected_len) last
    // time first - see `OpenGroup::routes`. Falls through to the rest in order
    // on a miss (first call for this key, or the routed split stopped working),
    // so this is a pure optimization, never a correctness change.
    let route_key = (report_id, expected_len.unwrap_or(0));
    let hinted = routes.lock().get(&route_key).copied();
    let known_silent = silent.lock().clone();
    // An interface whose descriptor declares this report id comes first: it is
    // the one that can answer, and asking the others first is what made a
    // feature read report "Incorrect function" from a collection that never
    // had the report (see `send_each`). With `declaring_only` the others are
    // not asked at all (see `feature_reports_declaring_only`).
    let declares: Vec<bool> = splits
        .iter()
        .map(|split| {
            if feature {
                split.layout.declares(report_id, true)
            } else {
                split.layout.declares_input(report_id)
            }
        })
        .collect();
    let allowed: Vec<usize> = if declaring_only {
        declaring_only_splits(&declares)
    } else {
        (0..splits.len()).collect()
    };
    // Order: exact-length match (for feature reports when multiple interfaces
    // share a report id at different sizes, e.g. 64B vs 512B) -> hinted route
    // (when not silent) -> declaring non-silent -> declaring silent ->
    // non-declaring non-silent -> non-declaring silent.
    let mut order: Vec<usize> = allowed;
    order.sort_by_key(|&index| {
        let is_exact = feature
            && expected_len.is_some_and(|want| splits[index].layout.feature_buffer_len(report_id) == Some(want));
        let is_hint = hinted == Some(index) && !known_silent.contains(&index);
        let is_declaring = declares[index];
        let is_silent = known_silent.contains(&index);
        (!is_exact, !is_hint, !is_declaring, is_silent)
    });

    let mut last_error = None;
    let mut declaring_error = None;
    for index in order {
        let split = &splits[index];
        applog!(
            "[hid] try_each: split {index}/{} waiting for lock…",
            splits.len()
        );
        let declares = declares[index];
        let device = WriterLock::acquire(split);
        applog!("[hid] try_each: split {index} got lock, calling operation…");
        let outcome = operation(&device, &split.layout);
        applog!("[hid] try_each: split {index} operation returned: {outcome:?}");
        match outcome {
            Ok(SplitAnswer::Answered) => {
                silent.lock().remove(&index);
                routes.lock().insert(route_key, index);
                return Ok(());
            }
            Ok(SplitAnswer::Silent) => {
                // Never cached as this report id's route, which is the whole
                // point: a silent split used to look like the winner.
                applog!(
                    "[hid] try_each: split {index}/{} answered with an empty packet, not using it",
                    splits.len()
                );
                let mut marked = silent.lock();
                marked.insert(index);
                if marked.len() >= splits.len() {
                    marked.clear();
                }
            }
            Err(error) => {
                if declares && declaring_error.is_none() {
                    declaring_error = Some(error.to_string());
                }
                last_error = Some(error.to_string());
            }
        }
    }
    Err(declaring_error
        .or(last_error)
        .unwrap_or_else(|| "No HID interface accepted the request.".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// A descriptor shaped like Endgame Gear's OP1 8K vendor collection:
    /// usage page 0xff01, feature report 0xa1 of 63 payload bytes and 0xa0 of
    /// 1040, plus one input report on 0x03. Real numbers from the device's own
    /// descriptor, which is what makes the read sizing below a regression test
    /// rather than a guess.
    fn egg_style_descriptor() -> Vec<u8> {
        vec![
            0x06, 0x01, 0xff, // Usage Page (0xFF01)
            0x09, 0x02, // Usage (2)
            0xa1, 0x01, // Collection (Application)
            0x85, 0xa1, // Report ID (0xa1)
            0x95, 0x3f, // Report Count (63)
            0x75, 0x08, // Report Size (8)
            0xb1, 0x02, // Feature (Data,Var,Abs)
            0x85, 0xa0, // Report ID (0xa0)
            0x96, 0x10, 0x04, // Report Count (1040)
            0x75, 0x08, // Report Size (8)
            0xb1, 0x02, // Feature (Data,Var,Abs)
            0x85, 0x03, // Report ID (3)
            0x95, 0x02, // Report Count (2)
            0x75, 0x08, // Report Size (8)
            0x81, 0x02, // Input (Data,Var,Abs)
            0xc0, // End Collection
        ]
    }

    /// The adapter asks for 90 bytes of every feature report. On Windows that
    /// is a hard ERROR_INVALID_PARAMETER when the declared report is longer
    /// (Endgame's 1040 bytes) and ERROR_GEN_FAILURE when it is shorter
    /// (WLMouse's 64-byte config report), so the descriptor's own length wins
    /// whenever the interface declares the report.
    /// A Wuque keyboard's replies have no report id: taking the first byte as one
    /// shifted every reply, so the driver recognised none of them.
    #[test]
    fn reports_without_ids_keep_every_byte() {
        // Vendor page, one 8-byte input report, no Report ID item.
        let plain = [0x06, 0xb0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x02, 0x75, 0x08, 0x95, 0x08, 0x81, 0x02, 0xc0];
        let (_, layout) = parse_report_descriptor(&plain).unwrap();
        assert_eq!(split_report(&layout, &[2, 5, 1]), (0, vec![2, 5, 1]));
        // Numbered reports, and unknown descriptors, lead with the id.
        let (_, numbered) = parse_report_descriptor(&egg_style_descriptor()).unwrap();
        assert!(!numbered.unnumbered_input());
        assert_eq!(split_report(&ReportLayout::default(), &[0x11, 1, 2]), (0x11, vec![1, 2]));
    }

    #[test]
    fn feature_reads_are_sized_from_the_descriptor() {
        let (_, layout) = parse_report_descriptor(&egg_style_descriptor()).unwrap();
        assert_eq!(layout.feature_buffer_len(0xa1), Some(64));
        assert_eq!(layout.feature_buffer_len(0xa0), Some(1041));
        // The bug: 90 asked, 1041 needed.
        assert_eq!(feature_read_len(&layout, 0xa0, 90), 1041);
        // The other direction: 90 asked, 64 declared (WLMouse 8K receiver).
        assert_eq!(feature_read_len(&layout, 0xa1, 90), 64);
        // A longer request does not inflate a declared report either.
        assert_eq!(feature_read_len(&layout, 0xa0, 4096), 1041);
        // An interface that does not declare the report keeps the caller's
        // request - the platform may still answer something.
        assert_eq!(feature_read_len(&layout, 0x99, 90), 91);
        assert!(layout.declares(0xa1, true));
        assert!(!layout.declares(0xa1, false));
        assert!(layout.declares_input(0x03));
        assert!(!layout.declares_input(0xa1));
        // A layout for an interface with no descriptor at all reorders nothing
        // and sizes nothing.
        let unknown = ReportLayout::default();
        assert_eq!(feature_read_len(&unknown, 0xa0, 90), 91);
    }

    /// Which interface a report goes to: the one whose descriptor declares it,
    /// before the sibling collections that cannot carry it (their "Incorrect
    /// function" is what the user was shown while the real error was hidden).
    #[test]
    fn declaring_interfaces_are_tried_first() {
        // The device's real shape: split 0 is the vendor collection declaring
        // 0xa1, the rest are the mouse, keyboard, consumer-control and dongle
        // collections, none of which declare it.
        assert_eq!(declaring_first(&[true, false, false, false]), vec![0, 1, 2, 3]);
        assert_eq!(declaring_first(&[false, true, false, true]), vec![1, 3, 0, 2]);
        // No descriptors known: enumeration order is preserved untouched.
        assert_eq!(declaring_first(&[false, false, false]), vec![0, 1, 2]);
        assert_eq!(declaring_first(&[]), Vec::<usize>::new());
    }

    /// `with_hid_api` must *refuse* a call that arrives while another one
    /// holds the handle, never wait for it. Waiting is what froze the app:
    /// hidapi's macOS enumerator pumps the calling thread's run loop
    /// (`process_pending_events`), so an `invoke` serviced by that pump
    /// re-enters here on the same thread that already holds the guard - a
    /// `lock()` there parks forever (`__psynch_cvwait` under
    /// `hid_list_interfaces`, nested inside `hid_open`'s `hid_enumerate`,
    /// observed with `sample`) and the window stops responding while the
    /// process stays alive. Run the second caller on its own thread so a
    /// regression to a blocking lock fails this test instead of hanging it,
    /// and so nothing here touches hidapi off the main thread.
    #[test]
    fn a_contended_call_is_refused_instead_of_waiting() {
        let handle = Arc::new(HidApiHandle::default());
        let guard = handle.0.try_lock().expect("a fresh handle is unlocked");
        let (sender, receiver) = mpsc::channel();
        let nested = Arc::clone(&handle);
        std::thread::spawn(move || {
            let _ = sender.send(with_hid_api(&nested, |_| Ok(())));
        });
        let outcome = receiver.recv_timeout(Duration::from_secs(5));
        drop(guard);
        assert_eq!(
            outcome.expect("a contended call must return, not block"),
            Err(HID_BUSY.to_string()),
        );
    }

    #[test]
    fn a_connection_that_ended_is_reported_once_until_it_is_opened_again() {
        let registry = HidRegistry::default();
        let open = |ended: bool| {
            let group = OpenGroup {
                splits: Vec::new(),
                family: None,
                readers: Vec::new(),
                disconnected: Arc::new(AtomicBool::new(ended)),
                end_reported: AtomicBool::new(false),
                routes: Mutex::new(HashMap::new()),
                silent: Mutex::new(HashSet::new()),
                last_sent: Mutex::new(HashMap::new()),
            };
            registry.0.lock().insert("1532:007c".into(), Arc::new(group));
        };
        open(false);
        assert!(hid_take_ended(&registry).is_empty());
        open(true);
        assert_eq!(hid_take_ended(&registry), ["1532:007c"]);
        assert!(hid_take_ended(&registry).is_empty());
        open(true);
        assert_eq!(hid_take_ended(&registry), ["1532:007c"]);
    }

    /// The idle backoff is opt-in and only kicks in after a full quiet spell,
    /// so the Tauri app (which never enables it) and any active exchange keep
    /// the original reader cadence.
    #[test]
    fn readers_only_go_idle_when_enabled_and_quiet_long_enough() {
        let after = IDLE_AFTER.as_millis() as u64;
        assert!(!quiet_for_too_long(false, 10 * after, 0), "off unless enabled");
        assert!(!quiet_for_too_long(true, after - 1, 0), "not quiet long enough yet");
        assert!(quiet_for_too_long(true, after, 0));
        assert!(!quiet_for_too_long(true, 5_000, 5_000), "fresh activity ends the idle spell");
        assert!(!quiet_for_too_long(true, 100, 5_000), "a clock that reads earlier never counts as idle");
    }

    /// The reply that made a working Razer look asleep was the request echoed
    /// straight back with status 0x00. Pin the rule that tells one from an
    /// answer: treating an echo as an answer is what pinned the route cache to
    /// a dead interface and made every connect fail until the user clicked
    /// again.
    #[test]
    fn a_reply_that_is_our_own_request_is_not_an_answer() {
        let request = vec![0x1f, 0x00, 0x00, 0x04, 0x05, 0x01, 0x00, 0x00, 0x00, 0x40, 0x00];
        assert!(
            is_unprocessed_echo(&request, Some(&request)),
            "an echo of the request must not count as an answer",
        );
        let mut answered = request.clone();
        answered[5] = 0x02;
        assert!(!is_unprocessed_echo(&answered, Some(&request)));
        assert!(!is_unprocessed_echo(&request, None), "nothing sent, nothing to echo");
        assert!(!is_unprocessed_echo(&[], Some(&Vec::new())), "an empty request proves nothing");
    }

    /// The Razer Viper 8KHz's three report descriptors, byte for byte from a
    /// real unit (bcdDevice 1.01, `/sys/class/hidraw/hidrawN/device/report_descriptor`).
    /// Interface 0: boot mouse plus the 90-byte vendor feature report 0 that
    /// carries Razer's protocol. Interface 1: numbered input reports 1-5.
    /// Interface 2: boot keyboard with an LED output report. Only interface 0
    /// declares any feature report.
    fn viper_8k_descriptors() -> [Vec<u8>; 3] {
        [
            vec![
                0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x05,
                0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x05, 0x81, 0x02, 0x75, 0x01, 0x95, 0x03, 0x81, 0x03,
                0x06, 0x00, 0xff, 0x09, 0x40, 0x75, 0x08, 0x95, 0x02, 0x15, 0x81, 0x25, 0x7f, 0x81, 0x02, 0x05,
                0x01, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0x09, 0x30, 0x09,
                0x31, 0x16, 0x00, 0x80, 0x26, 0xff, 0x7f, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, 0xc0, 0x06, 0x00,
                0xff, 0x09, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x5a, 0xb1, 0x01, 0xc0,
            ],
            vec![
                0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00,
                0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x19, 0x00, 0x2a, 0xff, 0x00, 0x15, 0x00, 0x26,
                0xff, 0x00, 0x75, 0x08, 0x95, 0x0e, 0x81, 0x00, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85,
                0x02, 0x19, 0x00, 0x2a, 0x3c, 0x02, 0x15, 0x00, 0x26, 0x3c, 0x02, 0x95, 0x01, 0x75, 0x10, 0x81,
                0x00, 0x75, 0x08, 0x95, 0x0d, 0x81, 0x01, 0xc0, 0x05, 0x01, 0x09, 0x80, 0xa1, 0x01, 0x85, 0x03,
                0x19, 0x81, 0x29, 0x83, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x95, 0x05,
                0x81, 0x01, 0x75, 0x08, 0x95, 0x0e, 0x81, 0x01, 0xc0, 0x05, 0x01, 0x09, 0x00, 0xa1, 0x01, 0x85,
                0x04, 0x09, 0x03, 0x15, 0x00, 0x26, 0xff, 0x00, 0x35, 0x00, 0x46, 0xff, 0x00, 0x75, 0x08, 0x95,
                0x0f, 0x81, 0x00, 0xc0, 0x05, 0x01, 0x09, 0x00, 0xa1, 0x01, 0x85, 0x05, 0x09, 0x03, 0x15, 0x00,
                0x26, 0xff, 0x00, 0x35, 0x00, 0x46, 0xff, 0x00, 0x75, 0x08, 0x95, 0x0f, 0x81, 0x00, 0xc0,
            ],
            vec![
                0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00, 0x25, 0x01,
                0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x81, 0x01, 0x19, 0x00, 0x2a, 0xff, 0x00, 0x15, 0x00, 0x26,
                0xff, 0x00, 0x75, 0x08, 0x95, 0x06, 0x81, 0x00, 0x05, 0x08, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00,
                0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x91, 0x02, 0x95, 0x05, 0x91, 0x01, 0xc0,
            ],
        ]
    }

    /// A feature report sent to interface 1 or 2 knocks the Viper 8KHz off the
    /// bus (usbmon + kernel log). Pin that its Razer feature report 0 can only
    /// ever be routed to interface 0, for writes and reads, in the split order
    /// the app really opened it in (hidraw2, hidraw1, hidraw3 = interfaces 1, 0, 2).
    #[test]
    fn viper_8k_feature_reports_only_go_to_its_control_interface() {
        let [intf0, intf1, intf2] = viper_8k_descriptors();
        let layout = |bytes: &[u8]| parse_report_descriptor(bytes).expect("real descriptor parses").1;
        let splits_in_app_order = [layout(&intf1), layout(&intf0), layout(&intf2)];
        let declares: Vec<bool> = splits_in_app_order.iter().map(|l| l.declares(0, true)).collect();
        assert_eq!(declares, vec![false, true, false], "only interface 0 declares feature report 0");
        assert_eq!(splits_in_app_order[1].feature_buffer_len(0), Some(91), "90 bytes plus the report id");

        assert!(feature_reports_declaring_only(RAZER_VENDOR_ID, 0x0091));
        assert_eq!(declaring_only_splits(&declares), vec![1], "interface 0's split, and nothing else");
        // Unknown descriptors (another platform): nothing to go on, nothing excluded.
        assert_eq!(declaring_only_splits(&[false, false, false]), vec![0, 1, 2]);
    }

    #[test]
    fn glorious_wired_profiles_use_only_the_declared_feature_interface() {
        let pointer = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xc0,
        ];
        let vendor = [
            0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x04, 0x75, 0x08, 0x96, 0x07, 0x02,
            0xb1, 0x02, 0x85, 0x05, 0x95, 0x05, 0xb1, 0x02, 0xc0,
        ];
        let layouts = [
            parse_report_descriptor(&pointer).unwrap().1,
            parse_report_descriptor(&vendor).unwrap().1,
        ];
        for (report, length) in [(4, 520), (5, 6)] {
            let declares: Vec<bool> = layouts
                .iter()
                .map(|layout| layout.declares(report, true))
                .collect();
            assert_eq!(declaring_only_splits(&declares), vec![1]);
            assert_eq!(feature_read_len(&layouts[1], report, 90), length);
        }
        let (glorious, model_o) = GLORIOUS_MODEL_O_WIRED;
        assert!(feature_reports_declaring_only(glorious, model_o));
        assert!(!feature_reports_declaring_only(glorious, 0x0033));
    }

    #[test]
    fn aula_f75_wired_routes_the_full_feature_report_to_interface_one() {
        assert!(feature_reports_declaring_only(0x258a, 0x010c));

        // Report descriptors captured from the wired F75, in USB interface order.
        let boot = [
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00,
            0x25, 0x01, 0x95, 0x08, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x03,
            0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x26, 0xff, 0x00, 0x05, 0x07, 0x19, 0x00, 0x2a,
            0xff, 0x00, 0x81, 0x00, 0x25, 0x01, 0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01,
            0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x03, 0xc0,
        ];
        let vendor = [
            0x06, 0x01, 0x00, 0x09, 0x80, 0xa1, 0x01, 0x85, 0x01, 0x19, 0x81, 0x29, 0x83, 0x15,
            0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81,
            0x01, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02, 0x19, 0x00, 0x2a, 0xff,
            0x02, 0x15, 0x00, 0x26, 0xff, 0x7f, 0x95, 0x01, 0x75, 0x10, 0x81, 0x00, 0xc0, 0x06,
            0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x03, 0x15, 0x00, 0x26, 0xff, 0x00, 0x09,
            0x2f, 0x75, 0x08, 0x95, 0x03, 0x81, 0x02, 0xc0, 0x05, 0x01, 0x09, 0x06, 0xa1, 0x01,
            0x85, 0x04, 0x05, 0x07, 0x19, 0x04, 0x29, 0x70, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
            0x95, 0x78, 0x81, 0x02, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x05,
            0x15, 0x00, 0x26, 0xff, 0x00, 0x19, 0x01, 0x29, 0x02, 0x75, 0x08, 0x95, 0x05, 0xb1,
            0x02, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x06, 0x15, 0x00, 0x26,
            0xff, 0x00, 0x75, 0x08, 0x95, 0x07, 0x09, 0x02, 0x81, 0x00, 0x15, 0x00, 0x26, 0xff,
            0x00, 0x19, 0x01, 0x29, 0x02, 0x75, 0x08, 0x96, 0x07, 0x02, 0xb1, 0x02, 0xc0, 0x05,
            0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x07, 0x09, 0x01, 0xa1, 0x00, 0x05, 0x09, 0x15,
            0x00, 0x25, 0x01, 0x19, 0x01, 0x29, 0x05, 0x75, 0x01, 0x95, 0x05, 0x81, 0x02, 0x95,
            0x03, 0x81, 0x01, 0x05, 0x01, 0x16, 0x00, 0x80, 0x26, 0xff, 0x7f, 0x09, 0x30, 0x09,
            0x31, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, 0x15, 0x81, 0x25, 0x7f, 0x09, 0x38, 0x75,
            0x08, 0x95, 0x01, 0x81, 0x06, 0x05, 0x0c, 0x0a, 0x38, 0x02, 0x95, 0x01, 0x81, 0x06,
            0xc0, 0xc0,
        ];
        let boot = parse_report_descriptor(&boot).unwrap().1;
        let vendor = parse_report_descriptor(&vendor).unwrap().1;
        let declares = [boot.declares(0x06, true), vendor.declares(0x06, true)];
        assert_eq!(declaring_only_splits(&declares), vec![1]);
        assert_eq!(feature_read_len(&vendor, 0x06, 90), 520);
    }

    /// Descriptor-based declaring-only routing applies to every Razer device
    /// (covering 0x0091, 0x007d, 0x0099, 0x00b4 and future models without a PID
    /// allowlist), while other vendors keep their existing routing.
    #[test]
    fn declaring_only_routing_applies_to_all_razer_devices() {
        assert!(feature_reports_declaring_only(RAZER_VENDOR_ID, 0x0091));
        assert!(!feature_reports_declaring_only(0x046d, 0), "Logitech");
        // Razer Naga V2 HyperSpeed (0x00b4) on Windows: 10 collections, only 1 declares report 0.
        let mut naga_declares = [false; 10];
        naga_declares[4] = true;
        assert_eq!(declaring_only_splits(&naga_declares), vec![4]);
        // Multiple declaring splits: fan-out stays limited to those declaring splits.
        assert_eq!(declaring_only_splits(&[false, true, false, true]), vec![1, 3]);
    }

    /// A device dropping off the bus can answer a feature read with 0 bytes -
    /// not even the report id. That used to panic the I/O thread on
    /// `buffer[1..0]`; it must be an ordinary error instead.
    #[test]
    fn a_zero_byte_feature_read_is_an_error_not_a_panic() {
        let buffer = vec![0u8; 91];
        assert!(feature_payload(&buffer, 0).is_err());
        assert!(feature_payload(&[], 5).is_err(), "an empty buffer has no report id either");
        // Just the report id: an empty payload, which is not an error.
        assert_eq!(feature_payload(&buffer, 1), Ok(Vec::new()));
        // A full read strips the id; an over-long `read` is clamped.
        let mut full = vec![0u8; 91];
        full[0] = 0x00;
        full[1] = 0x02;
        full[90] = 0xaa;
        let payload = feature_payload(&full, 91).unwrap();
        assert_eq!(payload.len(), 90);
        assert_eq!((payload[0], payload[89]), (0x02, 0xaa));
        assert_eq!(feature_payload(&full, 4096).unwrap().len(), 90);
    }

    /// Only a bare `/dev/hidrawN` path is looked up in sysfs; anything else
    /// (other platforms' paths, traversal) goes straight to opening the device.
    #[test]
    fn sysfs_descriptor_only_reads_hidraw_nodes() {
        for path in ["", "/dev/sda", "/dev/hidraw0/../../etc", "IOService:/x", r"\\?\hid#vid_0bda", "/dev/hidraw999999"] {
            assert_eq!(linux_sysfs_descriptor(path), None, "{path}");
        }
    }

    /// Each composite function of a receiver gets its own family token, while
    /// both collections of one HID interface share theirs.
    #[test]
    fn path_family_separates_receiver_composite_functions() {
        let g705_col1 = r"\\?\HID#VID_046D&PID_C547&MI_02&Col01#8&160c9d34&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let g705_col2 = r"\\?\HID#VID_046D&PID_C547&MI_02&Col02#8&160c9d34&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let pro_x_col1 = r"\\?\HID#VID_046D&PID_C547&MI_02&Col01#8&235a1e6b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let pro_x_col2 = r"\\?\HID#VID_046D&PID_C547&MI_02&Col02#8&235a1e6b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(path_family(g705_col1).as_deref(), Some("8&160c9d34"));
        assert_eq!(path_family(g705_col2).as_deref(), Some("8&160c9d34"));
        assert_eq!(path_family(pro_x_col1).as_deref(), Some("8&235a1e6b"));
        assert_eq!(path_family(pro_x_col2).as_deref(), Some("8&235a1e6b"));
        assert_ne!(path_family(g705_col1), path_family(pro_x_col1));
        assert_eq!(path_family("/dev/hidraw0"), None);
        assert_eq!(path_family(""), None);
    }

    #[test]
    fn family_keys_stay_bound_when_families_come_and_go() {
        let (vendor, product) = (0x9991, 0x0001);
        let key_of = |pairs: &[(String, String)], family: &str| {
            pairs.iter().find(|(f, _)| f == family).map(|(_, k)| k.clone())
        };
        let one = bind_family_keys(vendor, product, &["fam_b".to_string()]);
        assert_eq!(one, vec![("fam_b".into(), "9991:0001".into())]);
        let two = bind_family_keys(vendor, product, &["fam_a".to_string(), "fam_b".to_string()]);
        assert_eq!(key_of(&two, "fam_b").as_deref(), Some("9991:0001"));
        assert_eq!(key_of(&two, "fam_a").as_deref(), Some("9991:0001#fam_a"));
        let back = bind_family_keys(vendor, product, &["fam_a".to_string()]);
        assert_eq!(key_of(&back, "fam_a").as_deref(), Some("9991:0001#fam_a"));
    }

    #[test]
    fn live_split_state_clears_when_second_family_leaves() {
        let (vendor, product) = (0x9992, 0x0002);
        assert!(!is_currently_split(vendor, product));
        record_live_family_count(vendor, product, 2);
        assert!(is_currently_split(vendor, product));
        record_live_family_count(vendor, product, 1);
        assert!(!is_currently_split(vendor, product));
    }

    #[test]
    fn skips_linux_logitech_dj_virtual_subdevice_when_receiver_present() {
        // 046d:40a9 (PRO X Superlight dj child) is skipped when 046d:c547 receiver is present
        assert!(is_linux_logitech_dj_duplicate(0x046d, 0x40a9, true));
        // Not skipped if no Logitech receiver is present
        assert!(!is_linux_logitech_dj_duplicate(0x046d, 0x40a9, false));
        // Real Logitech receiver (046d:c547) and wired mouse (046d:c09d) are never skipped
        assert!(!is_linux_logitech_dj_duplicate(0x046d, 0xc547, true));
        assert!(!is_linux_logitech_dj_duplicate(0x046d, 0xc09d, true));
    }

    #[test]
    fn recognizes_wedged_windows_overlapped_write_errors() {
        assert!(is_wedged_io_error(
            "hidapi error: hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress."
        ));
        assert!(!is_wedged_io_error("WriteFile: (0x00000005) Access is denied."));
    }

    #[test]
    fn skips_logitech_headsets_and_keeps_mice() {
        assert!(is_non_mouse_logitech_audio(0x046d, 0x0aba, "PRO X Wireless Gaming Headset"));
        assert!(is_non_mouse_logitech_audio(0x046d, 0x0ab5, "G733 Gaming Headset"));
        assert!(is_non_mouse_logitech_audio(0x046d, 0x1234, "Logitech USB Webcam"));
        assert!(is_non_mouse_logitech_audio(0x046d, 0x094c, "Brio 300"));
        assert!(!is_non_mouse_logitech_audio(0x046d, 0xc547, "USB Receiver"));
        assert!(!is_non_mouse_logitech_audio(0x046d, 0xc09d, "G102 LIGHTSYNC Gaming Mouse"));
        assert!(!is_non_mouse_logitech_audio(0x1532, 0x0aba, "Some Other Vendor"));
    }
}
