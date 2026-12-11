use super::inject::{self, KeyEvent};
use super::{Link, MacroRunner, MacroStore, Plan};
use crate::hid::TakeoverEvent;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const F13: u8 = 0x68;
const VK_F13: u32 = 0x7c;
pub const KEYS: u8 = if cfg!(target_os = "macos") { 8 } else { 12 };
const WAIT: Duration = Duration::from_millis(50);
const STALE: Duration = Duration::from_secs(1);

pub struct Keys {
    path: Option<std::path::PathBuf>,
    taken: BTreeMap<String, u8>,
}

impl Keys {
    fn load() -> Self {
        Self::read(dirs::config_dir().map(|dir| dir.join("openmouse").join("logitech-trigger-keys.json")))
    }

    fn read(path: Option<std::path::PathBuf>) -> Self {
        let taken = path.as_deref().and_then(crate::settings::read_json).unwrap_or_default();
        Keys { path, taken }
    }

    fn get(&self, device: &str, button: i64) -> Option<u8> {
        self.taken.get(&format!("{device}/{button}")).copied()
    }

    fn take(&mut self, device: &str, button: i64) -> Option<u8> {
        if let Some(key) = self.get(device, button) {
            return Some(key);
        }
        let key = (F13..F13 + KEYS).find(|k| !self.taken.values().any(|t| t == k))?;
        self.taken.insert(format!("{device}/{button}"), key);
        self.save();
        Some(key)
    }

    fn give_back(&mut self, device: &str, button: i64) -> Option<u8> {
        let key = self.taken.remove(&format!("{device}/{button}"))?;
        self.save();
        Some(key)
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.taken) {
            if let Err(error) = crate::settings::write_atomic(path, &text) {
                crate::logging::log(&format!("[macros] could not save the toggle keys: {error}"));
            }
        }
    }
}

static KEYS_TAKEN: OnceLock<Mutex<Keys>> = OnceLock::new();

fn keys() -> std::sync::MutexGuard<'static, Keys> {
    KEYS_TAKEN.get_or_init(|| Mutex::new(Keys::load())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn toggle_on(device: &str, button: i64, body: super::TakeoverMacro) -> Option<u8> {
    let key = keys().take(device, button)?;
    global().set_device_macro(device, u16::from(key), Some(body));
    Some(key)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn in_use() -> bool {
    !keys().taken.is_empty()
}

pub fn toggle_off(device: &str, button: i64) {
    if let Some(key) = keys().give_back(device, button) {
        global().set_device_macro(device, u16::from(key), None);
    }
}

fn usage_of_vk(vk: u32) -> Option<u8> {
    let index = u8::try_from(vk.checked_sub(VK_F13)?).ok()?;
    (index < KEYS).then(|| F13 + index)
}

#[derive(Default)]
struct Queue {
    events: Mutex<VecDeque<(u8, bool, Instant)>>,
    ready: Condvar,
    watched: AtomicU16,
}

impl Queue {
    fn push(&self, usage: u8, down: bool) -> bool {
        let Some(bit) = usage.checked_sub(F13).filter(|i| *i < KEYS) else { return false };
        if self.watched.load(Ordering::Relaxed) & (1 << bit) == 0 {
            return false;
        }
        let mut events = self.events.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        events.retain(|(_, _, at)| now.duration_since(*at) < STALE);
        events.push_back((usage, down, now));
        self.ready.notify_all();
        true
    }
}

struct KeyLink {
    queue: Arc<Queue>,
    devices: Mutex<BTreeMap<String, BTreeSet<u16>>>,
    hook: bool,
}

impl KeyLink {
    fn new(queue: Arc<Queue>) -> Self {
        KeyLink { queue, devices: Mutex::new(BTreeMap::new()), hook: false }
    }

    fn rewatch(&self, devices: &BTreeMap<String, BTreeSet<u16>>) {
        let bits = devices
            .values()
            .flatten()
            .filter_map(|c| u8::try_from(*c).ok()?.checked_sub(F13).filter(|i| *i < KEYS))
            .fold(0u16, |bits, i| bits | (1 << i));
        self.queue.watched.store(bits, Ordering::Relaxed);
    }
}

impl Link for KeyLink {
    fn sync(&self, device: &str, plan: &Plan) -> Result<(), String> {
        if self.hook {
            hook::install();
        }
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        devices.insert(device.to_string(), plan.controls.iter().copied().collect());
        self.rewatch(&devices);
        Ok(())
    }

    fn drain(&self, device: &str) -> Result<Vec<TakeoverEvent>, String> {
        let mine = self.devices.lock().unwrap_or_else(|e| e.into_inner()).get(device).cloned().unwrap_or_default();
        let events = self.queue.events.lock().unwrap_or_else(|e| e.into_inner());
        let (mut events, _) = self
            .queue
            .ready
            .wait_timeout_while(events, WAIT, |events| !events.iter().any(|(u, _, _)| mine.contains(&u16::from(*u))))
            .unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut taken = Vec::new();
        events.retain(|(usage, down, at)| {
            if !mine.contains(&u16::from(*usage)) {
                return true;
            }
            let age_ms = u64::try_from(now.duration_since(*at).as_millis()).unwrap_or(u64::MAX);
            taken.push(TakeoverEvent { control: u16::from(*usage), down: *down, age_ms });
            false
        });
        Ok(taken)
    }

    fn stop(&self, device: &str) {
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        devices.remove(device);
        self.rewatch(&devices);
    }

    fn send(&self, event: KeyEvent) {
        inject::send(event);
    }
}

static QUEUE: OnceLock<Arc<Queue>> = OnceLock::new();
static RUNNER: OnceLock<MacroRunner> = OnceLock::new();

pub fn global() -> &'static MacroRunner {
    RUNNER.get_or_init(|| {
        let queue = QUEUE.get_or_init(Default::default).clone();
        let link = KeyLink { hook: true, ..KeyLink::new(queue) };
        let path = dirs::config_dir().map(|dir| dir.join("openmouse").join("logitech-triggers.json"));
        MacroRunner::start(Arc::new(link), MacroStore::read(path))
    })
}

pub fn shutdown() {
    if let Some(runner) = RUNNER.get() {
        runner.shutdown();
    }
}

#[cfg(target_os = "windows")]
mod hook {
    use super::{usage_of_vk, QUEUE};
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, SetWindowsHookExW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL,
        WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    static INSTALL: Once = Once::new();

    pub fn install() {
        INSTALL.call_once(|| {
            std::thread::spawn(|| unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0);
                if hook.is_null() {
                    crate::logging::log("[macros] could not watch the toggle keys");
                    return;
                }
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            });
        });
    }

    unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            if info.flags & LLKHF_INJECTED == 0 {
                if let (Some(usage), Some(queue)) = (usage_of_vk(info.vkCode), QUEUE.get()) {
                    let down = wparam == WM_KEYDOWN as WPARAM || wparam == WM_SYSKEYDOWN as WPARAM;
                    if queue.push(usage, down) {
                        return 1;
                    }
                }
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod hook {
    use super::QUEUE;
    #[cfg(target_os = "linux")]
    use crate::macro_runner::inject_linux::watch;
    #[cfg(target_os = "macos")]
    use crate::macro_runner::inject_macos::watch;

    fn on_key(usage: u8, down: bool) -> bool {
        QUEUE.get().is_some_and(|queue| queue.push(usage, down))
    }

    pub fn install() {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| watch(on_key));
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod hook {
    pub fn install() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(keys: &[u8]) -> Plan {
        Plan { controls: keys.iter().map(|k| u16::from(*k)).collect(), host_buttons: vec![] }
    }

    #[test]
    fn every_button_on_every_mouse_gets_its_own_spare_key() {
        let path = std::env::temp_dir().join(format!("openmouse-trigger-keys-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut keys = Keys::read(Some(path.clone()));
        let a3 = keys.take("a", 3).unwrap();
        let b3 = keys.take("b", 3).unwrap();
        assert_ne!(a3, b3);
        assert_eq!(keys.take("a", 3), Some(a3));
        let again = Keys::read(Some(path.clone()));
        assert_eq!(again.get("b", 3), Some(b3));
        let mut keys = again;
        assert_eq!(keys.give_back("a", 3), Some(a3));
        assert_eq!(keys.give_back("a", 3), None);
        assert_eq!(keys.take("c", 5), Some(a3));
        for n in 0..(KEYS - 2).into() {
            assert!(keys.take("d", n).is_some());
        }
        assert_eq!(keys.take("d", 99), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_f13_and_up_are_triggers() {
        assert_eq!(usage_of_vk(0x7c), Some(0x68));
        assert_eq!(usage_of_vk(0x7b + u32::from(KEYS)), Some(F13 + KEYS - 1));
        assert_eq!(usage_of_vk(0x7c + u32::from(KEYS)), None);
        assert_eq!(usage_of_vk(0x7b), None);
        assert_eq!(usage_of_vk(0x41), None);
    }

    #[test]
    fn keys_nobody_asked_for_pass_through() {
        let queue = Arc::new(Queue::default());
        let link = KeyLink::new(queue.clone());
        assert!(!queue.push(0x68, true));
        link.sync("m", &plan(&[0x68])).unwrap();
        assert!(queue.push(0x68, true));
        assert!(!queue.push(0x69, true));
        link.stop("m");
        assert!(!queue.push(0x68, true));
    }

    #[test]
    fn each_mouse_gets_only_its_own_trigger_presses() {
        let queue = Arc::new(Queue::default());
        let link = KeyLink::new(queue.clone());
        link.sync("a", &plan(&[0x68])).unwrap();
        link.sync("b", &plan(&[0x69])).unwrap();
        queue.push(0x68, true);
        queue.push(0x69, true);
        queue.push(0x68, false);
        let a: Vec<_> = link.drain("a").unwrap().into_iter().map(|e| (e.control, e.down)).collect();
        assert_eq!(a, vec![(0x68, true), (0x68, false)]);
        let b: Vec<_> = link.drain("b").unwrap().into_iter().map(|e| (e.control, e.down)).collect();
        assert_eq!(b, vec![(0x69, true)]);
    }

    #[test]
    fn an_idle_drain_waits_briefly_and_returns_nothing() {
        let link = KeyLink::new(Arc::new(Queue::default()));
        link.sync("a", &plan(&[0x68])).unwrap();
        let started = Instant::now();
        assert!(link.drain("a").unwrap().is_empty());
        assert!(started.elapsed() < Duration::from_millis(500));
    }
}
