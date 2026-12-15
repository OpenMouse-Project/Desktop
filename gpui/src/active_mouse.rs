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
pub const SUPPORTED: bool = cfg!(windows);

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

pub fn used_secs(key: &str) -> Option<u64> {
    USED.lock().ok()?.get(key).map(|&(_, minutes)| minutes * 60)
}

#[cfg(any(windows, test))]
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

#[cfg(windows)]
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

#[cfg(windows)]
pub use win::Monitor;
#[cfg(not(windows))]
pub struct Monitor;
#[cfg(not(windows))]
impl Monitor { pub fn start() -> std::io::Result<Self> { Ok(Self) } }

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
                let removed = NAMES.with(|names| names.borrow_mut().remove(&handle)).flatten();
                if LAST_HANDLE.with(|h| h.get() == handle) {
                    LAST_HANDLE.with(|h| h.set(0));
                }
                if removed.is_some() && last_key() == removed {
                    set_last(None);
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
