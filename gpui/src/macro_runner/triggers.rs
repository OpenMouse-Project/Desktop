use super::inject::{self, KeyEvent};
use super::library::without_sector;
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
    picked: BTreeSet<u8>,
}

impl Keys {
    fn load() -> Self {
        Self::read(dirs::config_dir().map(|dir| dir.join("openmouse").join("logitech-trigger-keys.json")))
    }

    fn read(path: Option<std::path::PathBuf>) -> Self {
        let taken = path.as_deref().and_then(crate::settings::read_json).unwrap_or_default();
        Keys { path, taken, picked: BTreeSet::new() }
    }

    fn get(&self, place: &str) -> Option<u8> {
        self.taken.get(place).or_else(|| self.taken.get(&without_sector(place)?)).copied()
    }

    fn pick(&mut self, place: &str, bridge: &BTreeSet<u8>) -> Option<u8> {
        let own = self.get(place).filter(|key| !bridge.contains(key));
        let key = own.or_else(|| {
            (F13..F13 + KEYS).find(|k| !bridge.contains(k) && !self.picked.contains(k) && !self.taken.values().any(|t| t == k))
        })?;
        self.picked.insert(key);
        Some(key)
    }

    fn settle(&mut self, place: &str, key: Option<u8>) -> Vec<u8> {
        let old = [Some(place.to_string()), without_sector(place)].into_iter().flatten();
        let freed: Vec<u8> = old.filter_map(|p| self.taken.remove(&p)).filter(|old| Some(*old) != key).collect();
        if let Some(key) = key {
            self.picked.remove(&key);
            self.taken.insert(place.to_string(), key);
        }
        if key.is_some() || !freed.is_empty() {
            self.save();
        }
        freed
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

fn bridge_config() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("OPENMOUSE_BRIDGE_CONFIG") {
        return Some(path.into());
    }
    let folder = if cfg!(target_os = "windows") {
        "OpenMouse/OpenMouse Bridge/config"
    } else if cfg!(target_os = "macos") {
        "io.OpenMouse.OpenMouse-Bridge"
    } else {
        "openmousebridge"
    };
    Some(dirs::config_dir()?.join(folder).join("config.json"))
}

fn bridge_keys(path: Option<std::path::PathBuf>) -> BTreeSet<u8> {
    let config: serde_json::Value =
        path.and_then(|p| std::fs::read(p).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let stored = config.pointer("/defaultProfile/settings/snapshot/triggerMacros").and_then(|v| v.as_object());
    stored.into_iter().flat_map(|macros| macros.keys()).filter_map(|key| key.parse().ok()).collect()
}

pub fn toggle_key(place: &str) -> Option<u8> {
    let bridge = bridge_keys(bridge_config());
    keys().pick(place, &bridge)
}

pub fn toggle_failed(key: u8) {
    keys().picked.remove(&key);
}

pub fn toggle_on(device: &str, place: &str, key: u8, body: super::TakeoverMacro) {
    let freed = keys().settle(place, Some(key));
    global().set_device_macro(device, u16::from(key), Some(body));
    for old in freed {
        global().set_device_macro(device, u16::from(old), None);
    }
}

pub fn toggle_change(place: &str, body: &super::TakeoverMacro) -> bool {
    let key = keys().get(place);
    if let (Some(key), Some(device)) = (key, place.split('/').next()) {
        global().set_device_macro(device, u16::from(key), Some(body.clone()));
    }
    key.is_some()
}

pub fn toggle_body(place: &str) -> Option<super::TakeoverMacro> {
    let key = keys().get(place)?;
    global().device_macros(place.split('/').next()?).remove(&u16::from(key))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn in_use() -> bool {
    !keys().taken.is_empty()
}

pub fn toggle_off(device: &str, place: &str) {
    let freed = keys().settle(place, None);
    for key in freed {
        global().set_device_macro(device, u16::from(key), None);
    }
}

pub fn all_toggles_off(device: &str) {
    let places: Vec<String> = keys().taken.keys().filter(|place| place.split('/').next() == Some(device)).cloned().collect();
    for place in places {
        toggle_off(device, &place);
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
            taken.push(TakeoverEvent { control: u16::from(*usage), down: *down, age_ms, stored: None });
            false
        });
        Ok(taken)
    }

    fn stop(&self, device: &str) -> bool {
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        devices.remove(device);
        self.rewatch(&devices);
        true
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
        Plan { controls: keys.iter().map(|k| u16::from(*k)).collect(), host_buttons: vec![], from_host: false }
    }

    #[test]
    fn every_button_on_every_mouse_gets_its_own_spare_key() {
        let path = std::env::temp_dir().join(format!("openmouse-trigger-keys-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut keys = Keys::read(Some(path.clone()));
        let none = BTreeSet::new();
        let take = |keys: &mut Keys, place: &str| {
            let key = keys.pick(place, &none)?;
            keys.settle(place, Some(key));
            Some(key)
        };
        let a3 = take(&mut keys, "a/1/3").unwrap();
        let b3 = take(&mut keys, "b/1/3").unwrap();
        assert_ne!(a3, b3);
        assert_eq!(take(&mut keys, "a/1/3"), Some(a3));
        let again = Keys::read(Some(path.clone()));
        assert_eq!(again.get("b/1/3"), Some(b3));
        let mut keys = again;
        assert_eq!(keys.settle("a/1/3", None), [a3]);
        assert!(keys.settle("a/1/3", None).is_empty());
        assert_eq!(take(&mut keys, "c/1/5"), Some(a3));
        for n in 0..(KEYS - 2) {
            assert!(take(&mut keys, &format!("d/1/{n}")).is_some());
        }
        assert_eq!(take(&mut keys, "d/1/99"), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn each_onboard_profile_keeps_its_own_toggle_and_an_old_entry_is_replaced() {
        let none = BTreeSet::new();
        let mut keys = Keys { taken: BTreeMap::from([("046d:c54f/3".to_string(), 0x68)]), ..Keys::read(None) };
        assert_eq!(keys.pick("046d:c54f/1/3", &none), Some(0x68));
        assert!(keys.settle("046d:c54f/1/3", Some(0x68)).is_empty());
        assert_eq!(keys.taken.keys().collect::<Vec<_>>(), ["046d:c54f/1/3"]);
        assert_eq!(keys.pick("046d:c54f/2/3", &none), Some(0x69));
        assert!(keys.settle("046d:c54f/2/3", Some(0x69)).is_empty());
        assert_eq!(keys.settle("046d:c54f/2/3", None), [0x69]);
        assert_eq!(keys.get("046d:c54f/1/3"), Some(0x68));
        keys.taken.insert("046d:c54f/4".to_string(), 0x6a);
        assert_eq!(keys.settle("046d:c54f/1/4", None), [0x6a]);
        assert_eq!(keys.get("046d:c54f/1/4"), None);
    }

    #[test]
    fn a_key_bridge_plays_is_never_used_and_the_old_one_stays_until_the_mouse_is_written() {
        let bridge = BTreeSet::from([0x68, 0x6a]);
        let mut keys = Keys { taken: BTreeMap::from([("a/3".to_string(), 0x68)]), ..Keys::read(None) };
        assert_eq!(keys.pick("a/1/3", &bridge), Some(0x69));
        assert_eq!(keys.get("a/1/3"), Some(0x68));
        assert_eq!(keys.pick("a/1/4", &bridge), Some(0x6b));
        keys.picked.remove(&0x6b);
        assert_eq!(keys.settle("a/1/3", Some(0x69)), [0x68]);
        assert_eq!(keys.pick("a/1/4", &bridge), Some(0x6b));
    }

    #[test]
    fn bridge_keys_come_from_its_default_profile_and_a_broken_file_has_none() {
        let path = std::env::temp_dir().join(format!("openmouse-bridge-config-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"defaultProfile":{"settings":{"snapshot":{"triggerMacros":{"104":{"steps":[]},"115":{}}}}}}"#).unwrap();
        assert_eq!(bridge_keys(Some(path.clone())), BTreeSet::from([104, 115]));
        std::fs::write(&path, r#"{"defaultProfile":null}"#).unwrap();
        assert!(bridge_keys(Some(path.clone())).is_empty());
        std::fs::write(&path, "{nope").unwrap();
        assert!(bridge_keys(Some(path.clone())).is_empty());
        std::fs::remove_file(&path).unwrap();
        assert!(bridge_keys(Some(path)).is_empty());
        assert!(bridge_keys(None).is_empty());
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
