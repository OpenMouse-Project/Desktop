//! Follows the physical mouse last moved, clicked or scrolled (used by the
//! system tray battery readout and the OBS overlay). No pointer coordinates or
//! button history are retained; only its USB identity is kept.
use futures::channel::mpsc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

static LAST: Mutex<Option<String>> = Mutex::new(None);
static SUBSCRIBERS: Mutex<Vec<mpsc::UnboundedSender<Option<String>>>> = Mutex::new(Vec::new());

pub fn last_key() -> Option<String> { LAST.lock().ok()?.clone() }
pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// When the last physical mouse movement/click was seen, in milliseconds on
/// [`ACTIVITY_CLOCK`]. Written on every non-empty raw-input mouse report via
/// one relaxed atomic store — no lock, so the 1-8 kHz fast path stays cheap —
/// and read by background writers that must not land a multi-second device
/// transaction in the middle of a slide or click (see `quiet_for`).
static LAST_ACTIVITY_MS: AtomicU64 = AtomicU64::new(0);
static ACTIVITY_CLOCK: LazyLock<Instant> = LazyLock::new(Instant::now);

fn activity_now_ms() -> u64 {
    ACTIVITY_CLOCK.elapsed().as_millis() as u64
}

fn note_activity() -> u64 {
    let now_ms = activity_now_ms();
    LAST_ACTIVITY_MS.store(now_ms, Ordering::Relaxed);
    now_ms
}

static USED: LazyLock<Mutex<HashMap<String, (u64, u64)>>> = LazyLock::new(Default::default);

/// The raw-input monitor identifies a mouse by VID:PID, while a receiver
/// function tile carries a `#<family>` suffix. Logical `/keyboard` keys never
/// match a mouse.
pub fn key_matches_active(tile_key: &str, active_key: &str) -> bool {
    if tile_key == active_key {
        return true;
    }
    if tile_key.contains("/keyboard") {
        return false;
    }
    tile_key.split_once('#').is_some_and(|(base, _)| base == active_key)
}

/// The tile the active mouse refers to, or `None` when the VID:PID matches
/// more than one mouse receiver function (an ambiguous activity key must not
/// borrow another function's data).
pub fn pick_active(tiles: &[(&str, bool)], active_key: &str) -> Option<usize> {
    let mut matched = None;
    for (index, (key, _)) in tiles.iter().enumerate() {
        if key_matches_active(key, active_key) {
            if matched.is_some() {
                return None;
            }
            matched = Some(index);
        }
    }
    matched.filter(|&index| tiles[index].1)
}

pub fn used_secs(key: &str) -> Option<u64> {
    USED.lock().ok()?.get(key).map(|&(_, minutes)| minutes * 60)
}

#[cfg(any(windows, target_os = "linux", test))]
fn credit(used: &mut HashMap<String, (u64, u64)>, key: &str, minute: u64) {
    let (last, minutes) = used.entry(key.to_string()).or_insert((u64::MAX, 0));
    if *last != minute {
        *last = minute;
        *minutes += 1;
    }
}

/// True when no physical mouse movement or click has been seen for at least
/// `idle` (or none ever, or on platforms without the raw-input monitor).
/// Background device transactions wait for this so their stall lands between
/// slides instead of mid-slide.
pub fn quiet_for(idle: Duration) -> bool {
    quiet_for_ms(
        LAST_ACTIVITY_MS.load(Ordering::Relaxed),
        activity_now_ms(),
        idle.as_millis() as u64,
    )
}

fn quiet_for_ms(last_ms: u64, now_ms: u64, idle_ms: u64) -> bool {
    last_ms == 0 || now_ms.saturating_sub(last_ms) >= idle_ms
}

/// Subscribes to active-mouse changes. Only fires when the active device
/// identity actually changes, so callers do not need to poll.
pub fn subscribe() -> mpsc::UnboundedReceiver<Option<String>> {
    let (tx, rx) = mpsc::unbounded();
    if let Ok(mut subs) = SUBSCRIBERS.lock() {
        subs.push(tx);
    }
    rx
}

#[cfg(any(windows, target_os = "linux"))]
fn set_last(next: Option<String>) {
    let changed = {
        let Ok(mut last) = LAST.lock() else { return };
        if *last == next {
            false
        } else {
            *last = next.clone();
            true
        }
    };
    if changed {
        if let Ok(mut subs) = SUBSCRIBERS.lock() {
            subs.retain(|tx| tx.unbounded_send(next.clone()).is_ok());
        }
    }
}

fn device_key(path: &str) -> Option<String> {
    let path = path.to_ascii_lowercase();
    let component = |prefix: &str| {
        let start = path.find(prefix)? + prefix.len();
        u16::from_str_radix(path.get(start..start + 4)?, 16).ok()
    };
    Some(format!("{:04x}:{:04x}", component("vid_")?, component("pid_")?))
}

#[cfg(any(target_os = "linux", test))]
fn hid_key(uevent: &str) -> Option<String> {
    let id = uevent.lines().find_map(|line| line.strip_prefix("HID_ID="))?;
    let mut parts = id.trim().split(':').skip(1).map(|part| u32::from_str_radix(part, 16).ok().and_then(|value| u16::try_from(value).ok()));
    Some(format!("{:04x}:{:04x}", parts.next()??, parts.next()??))
}

#[cfg(any(target_os = "linux", test))]
fn node_key(entry: &std::path::Path) -> Option<String> {
    let id = |usb: &std::path::Path, name: &str| std::fs::read_to_string(usb.join(name)).ok().and_then(|text| u16::from_str_radix(text.trim(), 16).ok());
    match crate::hid_access::usb_device(entry) {
        Some(usb) => Some(format!("{:04x}:{:04x}", id(&usb, "idVendor")?, id(&usb, "idProduct")?)),
        None => hid_key(&std::fs::read_to_string(entry.join("device").join("uevent")).ok()?),
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_activity(report: &[u8], ids: &[u8]) -> bool {
    let payload = match report.split_first() {
        _ if ids.is_empty() => report,
        Some((id, rest)) if ids.contains(id) => rest,
        _ => return false,
    };
    payload.iter().any(|&byte| byte != 0)
}

#[cfg(windows)]
pub use win::Monitor;
#[cfg(target_os = "linux")]
pub use linux::Monitor;
#[cfg(not(any(windows, target_os = "linux")))]
pub struct Monitor;
#[cfg(not(any(windows, target_os = "linux")))]
impl Monitor { pub fn start() -> std::io::Result<Self> { Ok(Self) } }

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::collections::hash_map::Entry;
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read};
    use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Weak};

    static SHARED: Mutex<Option<Weak<Inner>>> = Mutex::new(None);

    struct Inner { stop: Arc<AtomicBool> }
    pub struct Monitor { _inner: Arc<Inner> }
    impl Monitor {
        pub fn start() -> std::io::Result<Self> {
            let mut shared = SHARED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(inner) = shared.as_ref().and_then(Weak::upgrade) {
                return Ok(Self { _inner: inner });
            }
            set_last(None);
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            std::thread::Builder::new().name("active-mouse".into()).spawn(move || watch(&flag))?;
            let inner = Arc::new(Inner { stop });
            *shared = Some(Arc::downgrade(&inner));
            Ok(Self { _inner: inner })
        }
    }
    impl Drop for Inner {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            set_last(None);
        }
    }

    struct Node { file: File, key: String, ids: Vec<u8> }

    fn open(entry: &Path) -> Option<Node> {
        let device = entry.join("device");
        let ids = crate::hid_access::mouse_report_ids(&fs::read(device.join("report_descriptor")).ok()?)?;
        let key = node_key(entry)?;
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(Path::new("/dev").join(entry.file_name()?)).ok()?;
        Some(Node { file, key, ids })
    }

    fn mark(moved: &[String]) {
        let now_ms = note_activity();
        if let [key] = moved {
            if last_key().as_ref() != Some(key) {
                set_last(Some(key.clone()));
            }
        }
        if let Ok(mut used) = USED.lock() {
            for key in moved {
                credit(&mut used, key, now_ms / 60_000);
            }
        }
    }

    fn watch(stop: &AtomicBool) {
        let mut nodes: HashMap<PathBuf, Node> = HashMap::new();
        let mut scanned: Option<Instant> = None;
        let mut report = [0u8; 4096];
        while !stop.load(Ordering::Relaxed) {
            if scanned.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
                for entry in fs::read_dir("/sys/class/hidraw").into_iter().flatten().flatten() {
                    if let Entry::Vacant(slot) = nodes.entry(entry.path()) {
                        if let Some(node) = open(slot.key()) {
                            slot.insert(node);
                        }
                    }
                }
                scanned = Some(Instant::now());
            }
            let paths: Vec<PathBuf> = nodes.keys().cloned().collect();
            let mut fds: Vec<libc::pollfd> = paths
                .iter()
                .map(|path| libc::pollfd { fd: nodes[path].file.as_raw_fd(), events: libc::POLLIN, revents: 0 })
                .collect();
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 2000) } <= 0 {
                continue;
            }
            let mut moved_keys: Vec<String> = Vec::new();
            for (path, fd) in paths.iter().zip(&fds) {
                if fd.revents == 0 {
                    continue;
                }
                let Some(node) = nodes.get_mut(path) else { continue };
                let mut gone = fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
                let mut moved = false;
                loop {
                    match node.file.read(&mut report) {
                        Ok(0) => break,
                        Ok(read) => moved |= is_activity(&report[..read], &node.ids),
                        Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                        Err(error) => {
                            gone |= error.kind() != ErrorKind::WouldBlock;
                            break;
                        }
                    }
                }
                if moved && !moved_keys.contains(&node.key) {
                    moved_keys.push(node.key.clone());
                }
                if gone {
                    nodes.remove(path);
                }
            }
            if !moved_keys.is_empty() {
                mark(&moved_keys);
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::{Arc, Weak};
    use std::{cell::{Cell, RefCell}, collections::HashMap, mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::{Input::*, WindowsAndMessaging::*}};

    thread_local! {
        static NAMES: RefCell<HashMap<usize, Option<String>>> = RefCell::new(HashMap::new());
        // Fast-path handle cache so high-polling-rate mice (1k-8k Hz) avoid
        // HashMap lookups, String clones, and Mutex locks on every WM_INPUT.
        static LAST_HANDLE: Cell<usize> = const { Cell::new(0) };
        static LAST_MINUTE: Cell<(usize, u64)> = const { Cell::new((0, 0)) };
    }
    static SHARED: Mutex<Option<Weak<Inner>>> = Mutex::new(None);

    struct Inner { window: usize, worker: Option<std::thread::JoinHandle<()>> }
    pub struct Monitor { _inner: Arc<Inner> }
    impl Monitor {
        pub fn start() -> std::io::Result<Self> {
            let mut shared = SHARED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(inner) = shared.as_ref().and_then(Weak::upgrade) {
                return Ok(Self { _inner: inner });
            }
            set_last(None);
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let worker = std::thread::Builder::new().name("active-mouse".into()).spawn(move || unsafe {
                let name: Vec<u16> = "OpenMouse.ActiveMouse\0".encode_utf16().collect();
                let instance = GetModuleHandleW(std::ptr::null());
                let class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: name.as_ptr(), ..Default::default() };
                if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    let _ = tx.send(Err(std::io::Error::last_os_error())); return;
                }
                let window = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), instance, std::ptr::null());
                if window.is_null() { let _ = tx.send(Err(std::io::Error::last_os_error())); return; }
                let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, hwndTarget: window };
                if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                    let error = std::io::Error::last_os_error(); DestroyWindow(window); let _ = tx.send(Err(error)); return;
                }
                if tx.send(Ok(window as usize)).is_err() { DestroyWindow(window); return; }
                let mut message = MSG::default();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 { TranslateMessage(&message); DispatchMessageW(&message); }
                let remove = RAWINPUTDEVICE { dwFlags: RIDEV_REMOVE, hwndTarget: null_mut(), ..device };
                RegisterRawInputDevices(&remove, 1, size_of::<RAWINPUTDEVICE>() as u32);
            })?;
            match rx.recv() {
                Ok(Ok(window)) => {
                    let inner = Arc::new(Inner { window, worker: Some(worker) });
                    *shared = Some(Arc::downgrade(&inner));
                    Ok(Self { _inner: inner })
                }
                Ok(Err(error)) => { let _ = worker.join(); Err(error) },
                Err(_) => { let _ = worker.join(); Err(std::io::Error::other("Mouse activity monitor stopped")) },
            }
        }
    }
    impl Drop for Inner {
        fn drop(&mut self) {
            unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0); }
            if let Some(worker) = self.worker.take() { let _ = worker.join(); }
            set_last(None);
        }
    }
    unsafe fn name_for(device: HANDLE) -> Option<String> {
        let mut length = 0;
        if GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, null_mut(), &mut length) == u32::MAX || length == 0 || length > 4096 { return None; }
        let mut name = vec![0u16; length as usize + 1];
        if GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, name.as_mut_ptr().cast(), &mut length) == u32::MAX { return None; }
        device_key(&String::from_utf16_lossy(&name[..length as usize]))
    }
    unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_INPUT => {
                let mut input = RAWINPUT::default();
                let mut length = size_of::<RAWINPUT>() as u32;
                let read = GetRawInputData(lparam as HRAWINPUT, RID_INPUT, (&mut input as *mut RAWINPUT).cast(), &mut length, size_of::<RAWINPUTHEADER>() as u32);
                if read != u32::MAX && read >= size_of::<RAWINPUTHEADER>() as u32 && input.header.dwType == RIM_TYPEMOUSE && !input.header.hDevice.is_null() {
                    let mouse = input.data.mouse;
                    // Empty reports and injected events do not switch devices.
                    if mouse.lLastX != 0 || mouse.lLastY != 0 || mouse.Anonymous.Anonymous.usButtonFlags != 0 {
                        let now_ms = note_activity();
                        let handle = input.header.hDevice as usize;
                        if LAST_HANDLE.with(|h| h.replace(handle) != handle) {
                            let key = NAMES.with(|names| names.borrow_mut().entry(handle).or_insert_with(|| name_for(input.header.hDevice)).clone());
                            set_last(Some(key.unwrap_or_default()));
                        }
                        let minute = now_ms / 60_000;
                        if LAST_MINUTE.with(|m| m.replace((handle, minute)) != (handle, minute)) {
                            NAMES.with(|names| {
                                if let (Some(Some(key)), Ok(mut used)) = (names.borrow().get(&handle), USED.lock()) {
                                    credit(&mut used, key, minute);
                                }
                            });
                        }
                    }
                }
            }
            WM_INPUT_DEVICE_CHANGE if wparam == GIDC_REMOVAL as usize => {
                let handle = lparam as usize;
                NAMES.with(|names| names.borrow_mut().remove(&handle));
                if LAST_HANDLE.with(|h| h.get() == handle) {
                    LAST_HANDLE.with(|h| h.set(0));
                }
            }
            WM_CLOSE => { DestroyWindow(window); return 0; }
            WM_DESTROY => { PostQuitMessage(0); return 0; }
            _ => {},
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_key_matches_receiver_family_suffix_but_not_keyboard() {
        assert!(key_matches_active("046d:c547", "046d:c547"));
        assert!(key_matches_active("046d:c547#8&160c9d34", "046d:c547"));
        assert!(!key_matches_active("046d:c547#8&235a1e6b/keyboard", "046d:c547"));
        assert!(!key_matches_active("046d:c548#8&160c9d34", "046d:c547"));
        // A base key shared by two mouse functions is ambiguous: no match.
        assert_eq!(pick_active(&[("046d:c547", true), ("046d:c547#8&160c9d34", true)], "046d:c547"), None);
        assert_eq!(pick_active(&[("046d:c547#8&160c9d34", true)], "046d:c547"), Some(0));
        assert_eq!(pick_active(&[("046d:c547#8&160c9d34", false)], "046d:c547"), None);
        assert_eq!(pick_active(&[("046d:c547/keyboard", true)], "046d:c547"), None);
    }

    #[test]
    fn quiet_only_after_the_idle_window_and_when_never_active() {
        assert!(quiet_for_ms(0, 10_000, 600));
        assert!(!quiet_for_ms(10_000, 10_599, 600));
        assert!(quiet_for_ms(10_000, 10_600, 600));
        // A clock step backwards reads as not-yet-quiet, never as idle.
        assert!(!quiet_for_ms(10_000, 9_000, 600));
    }

    #[test]
    fn identifies_composite_mouse_paths_without_confusing_interface_numbers() {
        assert_eq!(device_key(r"\\?\HID#VID_36A7&PID_A860&MI_00#instance"), Some("36a7:a860".into()));
        assert_eq!(device_key(r"\\?\HID#vid_3367&pid_1964&mi_01&col02#instance"), Some("3367:1964".into()));
        assert_eq!(device_key("ROOT#RDP_MOU"), None);
        assert_eq!(device_key("VID_ZZZZ&PID_1234"), None);
    }

    #[test]
    fn linux_hidraw_key_comes_from_the_hid_id() {
        assert_eq!(hid_key("DRIVER=hid-generic\nHID_ID=0003:00001532:000000AB\nHID_NAME=Razer\n"), Some("1532:00ab".into()));
        assert_eq!(hid_key("HID_ID=0005:0000046D:0000B023"), Some("046d:b023".into()));
        assert_eq!(hid_key("HID_ID=0003:00011532:000000AB"), None);
        assert_eq!(hid_key("HID_NAME=Razer"), None);
    }

    #[test]
    fn linux_hidraw_nodes_take_the_key_of_their_usb_device() {
        let root = std::env::temp_dir().join(format!("openmouse-active-mouse-sysfs-{}", std::process::id()));
        let receiver = root.join("usb1");
        let child = receiver.join("interface2").join("receiver-hid").join("dj-child").join("hidraw").join("hidraw5");
        std::fs::create_dir_all(child.join("device")).unwrap();
        for (file, text) in [("bNumInterfaces", " 3"), ("idVendor", "046d"), ("idProduct", "c52b")] {
            std::fs::write(receiver.join(file), format!("{text}\n")).unwrap();
        }
        std::fs::write(child.join("device").join("uevent"), "HID_ID=0003:0000046D:00004082\n").unwrap();
        let bluetooth = root.join("bluetooth").join("hidraw").join("hidraw6");
        std::fs::create_dir_all(bluetooth.join("device")).unwrap();
        std::fs::write(bluetooth.join("device").join("uevent"), "HID_ID=0005:0000046D:0000B023\n").unwrap();
        let keys = (node_key(&child), node_key(&bluetooth));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(keys, (Some("046d:c52b".into()), Some("046d:b023".into())));
    }

    #[test]
    fn only_non_empty_mouse_reports_are_activity() {
        assert!(is_activity(&[0x00, 0x03, 0x00, 0x00], &[]));
        assert!(!is_activity(&[0x00, 0x00, 0x00, 0x00], &[]));
        assert!(is_activity(&[0x02, 0x00, 0x05, 0x00], &[0x02]));
        assert!(!is_activity(&[0x02, 0x00, 0x00, 0x00], &[0x02]));
        assert!(!is_activity(&[0x11, 0xff, 0x08, 0x00], &[0x02]));
        assert!(!is_activity(&[], &[0x02]));
    }

    #[test]
    fn credit_counts_each_minute_once() {
        let mut used = HashMap::new();
        credit(&mut used, "046d:c547", 10);
        credit(&mut used, "046d:c547", 10);
        assert_eq!(used["046d:c547"].1, 1);
        credit(&mut used, "046d:c547", 11);
        assert_eq!(used["046d:c547"].1, 2);
        credit(&mut USED.lock().expect("used minutes"), "test:credited", 3);
        assert_eq!(used_secs("test:credited"), Some(60));
        assert_eq!(used_secs("test:never"), None);
    }
    #[cfg(windows)]
    #[test]
    fn mouse_monitor_can_release_and_register_again() {
        drop(Monitor::start().expect("start raw mouse listener"));
        drop(Monitor::start().expect("restart raw mouse listener"));
    }
}
