pub mod inject;
#[cfg(target_os = "linux")]
mod inject_linux;
#[cfg(target_os = "macos")]
mod inject_macos;
pub mod keymap;
pub mod library;
pub mod player;
pub mod triggers;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::hid::TakeoverEvent;
use inject::KeyEvent;
use player::{Mode, Player, Step};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(from = "StoredMacro", into = "StoredMacro")]
pub struct TakeoverMacro {
    pub steps: Vec<Step>,
    pub mode: Mode,
    pub hold: Vec<Step>,
    pub release: Vec<Step>,
}

#[derive(Serialize, Deserialize)]
struct StoredMacro {
    steps: Vec<Step>,
    #[serde(default)]
    mode: Mode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hold: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    release: Vec<Step>,
    #[serde(default)]
    delays: String,
}

impl From<StoredMacro> for TakeoverMacro {
    fn from(stored: StoredMacro) -> Self {
        let order = |part: Vec<Step>| if stored.delays == "after" { part } else { after_order(part) };
        TakeoverMacro { steps: order(stored.steps), mode: stored.mode, hold: order(stored.hold), release: order(stored.release) }
    }
}

impl From<TakeoverMacro> for StoredMacro {
    fn from(m: TakeoverMacro) -> Self {
        StoredMacro { steps: m.steps, mode: m.mode, hold: m.hold, release: m.release, delays: "after".to_string() }
    }
}

fn after_order(steps: Vec<Step>) -> Vec<Step> {
    let lead = steps.first().map_or(0, |step| step.delay);
    let next: Vec<u32> = steps.iter().skip(1).map(|step| step.delay).chain([0]).collect();
    let pause = (lead > 0).then(|| Step { key: player::PAUSE.to_string(), down: false, delay: lead });
    pause.into_iter().chain(steps.into_iter().zip(next).map(|(step, delay)| Step { key: keymap::typing_key(&step.key), delay, ..step })).collect()
}

pub type Macros = BTreeMap<u16, TakeoverMacro>;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Plan {
    pub controls: Vec<u16>,
    #[serde(rename = "hostButtons")]
    pub host_buttons: Vec<u16>,
    #[serde(rename = "fromHost")]
    pub from_host: bool,
}

pub trait Link: Send + Sync + 'static {
    fn sync(&self, device: &str, plan: &Plan) -> Result<(), String>;
    fn drain(&self, device: &str) -> Result<Vec<TakeoverEvent>, String>;
    fn stop(&self, device: &str) -> bool;
    fn send(&self, event: KeyEvent);
    fn name(&self, control: u16) -> String {
        match control {
            0x08 => "Back".into(),
            0x10 => "Forward".into(),
            _ => format!("button 0x{control:02x}"),
        }
    }
}

pub struct MacroStore {
    path: Option<PathBuf>,
    devices: BTreeMap<String, Macros>,
}

impl MacroStore {
    pub fn load() -> Self {
        Self::read(dirs::config_dir().map(|dir| dir.join("openmouse").join("logitech-macros.json")))
    }

    pub fn at(path: Option<PathBuf>) -> Self {
        MacroStore { path, devices: BTreeMap::new() }
    }

    pub fn read(path: Option<PathBuf>) -> Self {
        let devices = path.as_deref().and_then(crate::settings::read_json).unwrap_or_default();
        MacroStore { path, devices }
    }

    pub fn get(&self, device: &str) -> Macros {
        self.devices.get(device).cloned().unwrap_or_default()
    }

    pub fn devices(&self) -> impl Iterator<Item = &String> {
        self.devices.keys()
    }

    pub fn set(&mut self, device: &str, control: u16, m: Option<TakeoverMacro>) {
        let macros = self.devices.entry(device.to_string()).or_default();
        match m {
            Some(m) => macros.insert(control, m),
            None => macros.remove(&control),
        };
        if macros.is_empty() {
            self.devices.remove(device);
        }
        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.devices) {
            if let Err(error) = crate::settings::write_atomic(path, &text) {
                crate::logging::log(&format!("[macros] could not save macros: {error}"));
            }
        }
    }
}

pub const HOST_BUTTONS: [u16; 2] = [0x08, 0x10];

pub fn stored_row(control: u16) -> Option<usize> {
    (control.is_power_of_two() && control >= 4).then(|| control.trailing_zeros() as usize)
}

pub fn needs_key(control: u16) -> bool {
    stored_row(control).is_some() && !HOST_BUTTONS.contains(&control)
}
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(30);

const STOP_TRIES: u32 = 6;

fn retry_after(failures: u32) -> Duration {
    RETRY.saturating_mul(2u32.saturating_pow(failures)).min(RETRY_MOST)
}

#[derive(Default)]
struct Seen(BTreeMap<String, String>);

impl Seen {
    fn fresh(&mut self, device: &str, error: &str) -> bool {
        self.0.insert(device.to_string(), error.to_string()).as_deref() != Some(error)
    }

    fn clear(&mut self, device: &str) {
        self.0.remove(device);
    }
}

pub struct HostMarks {
    path: Option<PathBuf>,
    marks: BTreeMap<String, String>,
}

impl HostMarks {
    pub fn load() -> Self {
        Self::read(dirs::config_dir().map(|dir| dir.join("openmouse").join("takeover-host.json")))
    }

    pub fn read(path: Option<PathBuf>) -> Self {
        let marks = path.as_deref().and_then(crate::settings::read_json).unwrap_or_default();
        HostMarks { path, marks }
    }

    pub fn get(&self, device: &str) -> Option<String> {
        self.marks.get(device).cloned()
    }

    pub fn devices(&self) -> impl Iterator<Item = &String> {
        self.marks.keys()
    }

    pub fn set(&mut self, device: &str, mode: &str) {
        self.marks.insert(device.to_string(), mode.to_string());
        self.save();
    }

    pub fn remove(&mut self, device: &str) {
        if self.marks.remove(device).is_some() {
            self.save();
        }
    }

    pub fn pending(&self, store: &MacroStore) -> Vec<(String, String)> {
        self.marks
            .iter()
            .filter(|(device, _)| !store.get(device).keys().any(|c| HOST_BUTTONS.contains(c)))
            .map(|(d, m)| (d.clone(), m.clone()))
            .collect()
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.marks) {
            if let Err(error) = crate::settings::write_atomic(path, &text) {
                crate::logging::log(&format!("[macros] could not save the take-over marks: {error}"));
            }
        }
    }
}
const IDLE: Duration = Duration::from_millis(50);

struct Shared {
    store: MacroStore,
    game: BTreeMap<String, Macros>,
    hosts: BTreeSet<String>,
    keyed: BTreeSet<String>,
    woke: BTreeSet<String>,
    active: Vec<String>,
    quit: bool,
}

enum Msg {
    Changed,
    Woke(String),
    Event(String, TakeoverEvent),
    Gone(String),
    Quit,
}

pub struct MacroRunner {
    shared: Arc<Mutex<Shared>>,
    wake: Arc<std::sync::Condvar>,
    tx: Mutex<mpsc::Sender<Msg>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn player_for(m: &TakeoverMacro) -> Player {
    match m.mode {
        Mode::Sequence => Player::sequence(events(&m.steps), events(&m.hold), events(&m.release)),
        mode => Player::new(events(&m.steps), mode),
    }
}

fn events(steps: &[Step]) -> Vec<(KeyEvent, u32)> {
    steps
        .iter()
        .filter_map(|step| {
            let usage = if step.key == player::PAUSE { Some(0) } else { keymap::usage_of(&step.key).map(u16::from) };
            if usage.is_none() {
                crate::logging::log(&format!("[macros] skipping key {} the app cannot press", step.key));
            }
            Some((KeyEvent { usage: usage?, down: step.down }, step.delay))
        })
        .collect()
}

fn side_button_presses(control: u16, stored: Option<[u8; 4]>) -> Vec<u16> {
    let click = match control {
        0x08 => inject::BACK,
        0x10 => inject::FORWARD,
        _ => return Vec::new(),
    };
    match stored {
        Some([0x80, 0x01, 0, 0x08]) => vec![inject::BACK],
        Some([0x80, 0x01, 0, 0x10]) => vec![inject::FORWARD],
        Some([0x80, 0x02, modifiers, key]) if keymap::can_press(key) || key == 0 && modifiers != 0 => (0..8)
            .filter(|bit| modifiers & (1 << bit) != 0)
            .map(|bit| 0xe0 + bit)
            .chain((key != 0).then_some(u16::from(key)))
            .collect(),
        Some([0x80, 0x03, 0, usage]) if keymap::media_key(usage).is_some() => vec![inject::MEDIA | u16::from(usage)],
        _ => vec![click],
    }
}

fn plan_for(macros: &Macros, from_host: bool) -> Plan {
    let (host_buttons, controls) = macros.keys().copied().partition(|c| HOST_BUTTONS.contains(c));
    Plan { controls, host_buttons, from_host }
}

impl MacroRunner {
    pub fn start(link: Arc<dyn Link>, store: MacroStore) -> Self {
        let shared = Arc::new(Mutex::new(Shared { store, game: BTreeMap::new(), hosts: BTreeSet::new(), keyed: BTreeSet::new(), woke: BTreeSet::new(), active: Vec::new(), quit: false }));
        let wake = Arc::new(std::sync::Condvar::new());
        let (tx, rx) = mpsc::channel();
        let player = {
            let (link, shared, wake) = (link.clone(), shared.clone(), wake.clone());
            std::thread::Builder::new()
                .name("openmouse-macros".into())
                .spawn(move || play(link, shared, wake, rx))
                .expect("spawn macro thread")
        };
        let drainer = {
            let (shared, wake, tx) = (shared.clone(), wake.clone(), tx.clone());
            std::thread::Builder::new()
                .name("openmouse-macro-buttons".into())
                .spawn(move || drain(link, shared, wake, tx))
                .expect("spawn macro button thread")
        };
        let _ = tx.send(Msg::Changed);
        MacroRunner { shared, wake, tx: Mutex::new(tx), threads: Mutex::new(vec![player, drainer]) }
    }

    pub fn set_device_macro(&self, device: &str, control: u16, m: Option<TakeoverMacro>) {
        lock(&self.shared).store.set(device, control, m);
        let _ = lock(&self.tx).send(Msg::Changed);
    }

    pub fn set_game_macros(&self, device: &str, macros: Option<Macros>) {
        {
            let mut shared = lock(&self.shared);
            match macros {
                Some(m) if !m.is_empty() => shared.game.insert(device.to_string(), m),
                _ => shared.game.remove(device),
            };
        }
        let _ = lock(&self.tx).send(Msg::Changed);
    }

    pub fn set_all_game_macros(&self, all: BTreeMap<String, Macros>, hosts: BTreeSet<String>) {
        self.set_games(all, hosts, BTreeSet::new());
    }

    pub fn set_games(&self, all: BTreeMap<String, Macros>, hosts: BTreeSet<String>, keyed: BTreeSet<String>) {
        {
            let mut shared = lock(&self.shared);
            shared.game = all.into_iter().filter(|(_, m)| !m.is_empty()).collect();
            shared.hosts = hosts;
            shared.keyed = keyed;
        }
        let _ = lock(&self.tx).send(Msg::Changed);
    }

    pub fn woke(&self, device: &str) {
        lock(&self.shared).woke.insert(device.to_string());
        let _ = lock(&self.tx).send(Msg::Woke(device.to_string()));
    }

    pub fn left(&self, device: &str) {
        let _ = lock(&self.tx).send(Msg::Gone(device.to_string()));
    }

    pub fn device_macros(&self, device: &str) -> Macros {
        lock(&self.shared).store.get(device)
    }

    pub fn host_macros(&self, device: &str) -> Macros {
        let mut macros = self.device_macros(device);
        macros.retain(|control, _| HOST_BUTTONS.contains(control));
        macros
    }

    pub fn shutdown(&self) {
        lock(&self.shared).quit = true;
        self.wake.notify_all();
        let _ = lock(&self.tx).send(Msg::Quit);
        for thread in lock(&self.threads).drain(..) {
            let _ = thread.join();
        }
    }
}

fn drain(
    link: Arc<dyn Link>,
    shared: Arc<Mutex<Shared>>,
    wake: Arc<std::sync::Condvar>,
    tx: mpsc::Sender<Msg>,
) {
    let mut backoff: BTreeMap<String, (Instant, u32)> = BTreeMap::new();
    let mut seen = Seen::default();
    loop {
        let devices = {
            let mut guard = lock(&shared);
            while guard.active.is_empty() && !guard.quit {
                guard = wake.wait(guard).unwrap_or_else(PoisonError::into_inner);
            }
            if guard.quit {
                return;
            }
            for device in std::mem::take(&mut guard.woke) {
                backoff.remove(&device);
            }
            guard.active.clone()
        };
        let mut drained = false;
        for device in devices {
            if backoff.get(&device).is_some_and(|(until, _)| Instant::now() < *until) {
                continue;
            }
            drained = true;
            match link.drain(&device) {
                Ok(events) => {
                    backoff.remove(&device);
                    seen.clear(&device);
                    for event in events {
                        let _ = tx.send(Msg::Event(device.clone(), event));
                    }
                }
                Err(error) => {
                    if seen.fresh(&device, &error) {
                        crate::logging::log(&format!("[macros] lost the buttons of {device}: {error}"));
                    }
                    let _ = tx.send(Msg::Gone(device.clone()));
                    let failures = backoff.get(&device).map_or(0, |(_, n)| n + 1);
                    backoff.insert(device, (Instant::now() + retry_after(failures), failures));
                }
            }
        }
        if !drained {
            std::thread::sleep(IDLE);
        }
    }
}

fn play(
    link: Arc<dyn Link>,
    shared: Arc<Mutex<Shared>>,
    wake: Arc<std::sync::Condvar>,
    rx: mpsc::Receiver<Msg>,
) {
    let mut applied: BTreeMap<String, (Macros, bool)> = BTreeMap::new();
    let mut players: BTreeMap<String, BTreeMap<u16, Player>> = BTreeMap::new();
    let mut owed: BTreeMap<String, Option<(Instant, u32)>> = BTreeMap::new();
    let mut heard: BTreeSet<(String, u16)> = BTreeSet::new();
    let hand_back = |owed: &mut BTreeMap<String, Option<(Instant, u32)>>, device: String, tries: Option<u32>| {
        if link.stop(&device) {
            owed.remove(&device);
        } else {
            let again = tries.filter(|n| *n < STOP_TRIES).map(|n| (Instant::now() + retry_after(n), n + 1));
            owed.insert(device, again);
        }
    };
    let release = |players: &mut BTreeMap<u16, Player>| {
        for player in players.values_mut() {
            for event in player.stop() {
                link.send(event);
            }
        }
    };
    loop {
        let mut first = None;
        let now = Instant::now();
        let next = players
            .values()
            .flat_map(|m| m.values())
            .filter_map(Player::next_deadline)
            .chain(owed.values().flatten().map(|(at, _)| *at))
            .min();
        let received = match next {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(now)),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(Msg::Changed) => {
                let mut wanted: BTreeMap<String, (Macros, bool)> = BTreeMap::new();
                {
                    let shared = lock(&shared);
                    for device in shared.store.devices() {
                        let mut own = shared.store.get(device);
                        own.retain(|control, _| !shared.keyed.contains(device) || !HOST_BUTTONS.contains(control));
                        if !own.is_empty() {
                            wanted.entry(device.clone()).or_default().0 = own;
                        }
                    }
                    for (device, macros) in &shared.game {
                        wanted.entry(device.clone()).or_default().0.extend(macros.clone());
                    }
                    for (device, (_, from_host)) in &mut wanted {
                        *from_host = shared.hosts.contains(device);
                    }
                }
                for device in applied.keys().cloned().collect::<Vec<_>>() {
                    if !wanted.contains_key(&device) {
                        release(players.entry(device.clone()).or_default());
                        players.remove(&device);
                        applied.remove(&device);
                        hand_back(&mut owed, device, None);
                    }
                }
                for (device, (macros, from_host)) in wanted {
                    if applied.get(&device).is_some_and(|(m, h)| *m == macros && *h == from_host) {
                        continue;
                    }
                    release(players.entry(device.clone()).or_default());
                    owed.remove(&device);
                    if let Err(error) = link.sync(&device, &plan_for(&macros, from_host)) {
                        crate::logging::log(&format!("[macros] could not take over {device}: {error}"));
                    }
                    if !macros.is_empty() {
                        let names: Vec<String> = macros.keys().map(|control| link.name(*control)).collect();
                        crate::logging::log(&format!("[macros] {device}: waiting for {}", names.join(", ")));
                    }
                    heard.retain(|(known, _)| *known != device);
                    players.insert(device.clone(), macros.iter().map(|(c, m)| (*c, player_for(m))).collect());
                    applied.insert(device, (macros, from_host));
                }
                lock(&shared).active = applied.keys().cloned().collect();
                wake.notify_all();
            }
            Ok(Msg::Woke(device)) => {
                if owed.contains_key(&device) {
                    hand_back(&mut owed, device, Some(0));
                }
            }
            Ok(Msg::Event(device, event)) => {
                let Some(((macros, _), players)) = applied.get(&device).zip(players.get_mut(&device)) else { continue };
                if !macros.contains_key(&event.control) {
                    for up in players.remove(&event.control).map_or_else(Vec::new, |mut held| held.stop()) {
                        link.send(up);
                    }
                    if event.down {
                        let held = side_button_presses(event.control, event.stored);
                        for &usage in &held {
                            link.send(KeyEvent { usage, down: true });
                        }
                        players.insert(event.control, Player::holding(held));
                    }
                } else if let Some(player) = players.get_mut(&event.control) {
                    let at = Instant::now();
                    if event.down {
                        let fresh = heard.insert((device.clone(), event.control));
                        first = fresh.then(|| (device.clone(), event.control, macros[&event.control] == TakeoverMacro::default()));
                        player.press(at);
                    } else {
                        player.release(at);
                    }
                }
            }
            Ok(Msg::Gone(device)) => {
                if let Some(device_players) = players.get_mut(&device) {
                    release(device_players);
                }
            }
            Ok(Msg::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                for device_players in players.values_mut() {
                    release(device_players);
                }
                for device in applied.keys() {
                    link.stop(device);
                }
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let due = owed.iter().filter_map(|(device, again)| again.filter(|(at, _)| *at <= now).map(|(_, n)| (device.clone(), n)));
        for (device, tries) in due.collect::<Vec<_>>() {
            hand_back(&mut owed, device, Some(tries));
        }
        for player in players.values_mut().flat_map(|m| m.values_mut()) {
            for event in player.due(now) {
                link.send(event);
            }
        }
        if let Some((device, control, empty)) = first {
            let what = if empty { "it has no macro right now" } else { "its macro plays" };
            crate::logging::log(&format!("[macros] {device}: {} arrived, {what}", link.name(control)));
        }
    }
}

struct HidLink(crate::hid::HidService, Mutex<HostMarks>);

impl HidLink {
    fn restore(&self, device: &str, mode: &str) -> bool {
        match futures::executor::block_on(self.0.takeover_restore(device, mode)) {
            Ok(Ok(())) => {
                lock(&self.1).remove(device);
                crate::logging::log(&format!("[macros] put {device} back in {mode} mode"));
                true
            }
            _ => false,
        }
    }
}

impl Link for HidLink {
    fn sync(&self, device: &str, plan: &Plan) -> Result<(), String> {
        let value = serde_json::to_value(plan).map_err(|e| e.to_string())?;
        let synced = futures::executor::block_on(self.0.takeover_sync(device, value)).map_err(|e| e.to_string())??;
        if plan.from_host {
            lock(&self.1).remove(device);
        }
        let from = synced.get("hostFrom").and_then(|v| v.as_str()).filter(|m| *m != "Host");
        if let (false, Some(from)) = (plan.host_buttons.is_empty(), from) {
            let mut marks = lock(&self.1);
            if marks.get(device).is_none() {
                marks.set(device, from);
            }
        }
        Ok(())
    }

    fn drain(&self, device: &str) -> Result<Vec<TakeoverEvent>, String> {
        futures::executor::block_on(self.0.takeover_drain(device)).map_err(|e| e.to_string())?
    }

    fn stop(&self, device: &str) -> bool {
        let restore = lock(&self.1).get(device);
        match futures::executor::block_on(self.0.takeover_stop(device, restore.as_deref())) {
            Ok(Ok(())) => {
                lock(&self.1).remove(device);
                return true;
            }
            Ok(Err(error)) => crate::logging::log(&format!("[macros] could not hand {device} back: {error}")),
            Err(_) => {}
        }
        false
    }

    fn send(&self, event: KeyEvent) {
        inject::send(event);
    }
}

static RUNNER: OnceLock<MacroRunner> = OnceLock::new();
static HID: OnceLock<crate::hid::HidService> = OnceLock::new();
static ROUTES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

pub fn set_routes(routes: BTreeMap<String, String>) {
    *lock(&ROUTES) = routes;
}

fn give_buttons_back() {
    let Some(hid) = HID.get() else { return };
    let keys = triggers::game_keys();
    for (device, mut restore) in crate::profiles::restores() {
        if !keys.contains_key(&device) && !restore.stored_records() {
            continue;
        }
        let mut stored = restore.take_stored_buttons().to_js();
        stored["leaving"] = serde_json::json!(true);
        let route = lock(&ROUTES).get(&device).cloned();
        let back = route.into_iter().chain([device.clone()]).any(|way| {
            let done = futures::executor::block_on(hid.apply_profile(&way, stored.clone()));
            if !matches!(done, Ok(Ok(_))) {
                crate::logging::log(&format!("[macros] {device} did not take its buttons back through {way}: {done:?}"));
            }
            matches!(done, Ok(Ok(_)))
        });
        if back {
            triggers::keep_game_keys(&device, &BTreeSet::new());
            crate::profiles::set_restore(&device, restore.is_meaningful().then_some(restore));
        }
    }
}

pub fn global(hid: &crate::hid::HidService) -> &'static MacroRunner {
    RUNNER.get_or_init(|| {
        let _ = HID.set(hid.clone());
        let store = MacroStore::load();
        let marks = HostMarks::load();
        let pending = marks.pending(&store);
        let link = Arc::new(HidLink(hid.clone(), Mutex::new(marks)));
        if !pending.is_empty() {
            let link = link.clone();
            std::thread::spawn(move || {
                let mut pending = pending;
                for _ in 0..120 {
                    pending.retain(|(device, mode)| !link.restore(device, mode));
                    if pending.is_empty() {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
        }
        MacroRunner::start(link, store)
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn plays_macros() -> bool {
    MacroStore::load().devices().next().is_some() || triggers::in_use() || crate::profiles::Profiles::load().has_macros()
}

pub fn running() -> Option<&'static MacroRunner> {
    RUNNER.get()
}

static LEAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn leaving() -> bool {
    LEAVING.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn shutdown() {
    static BUTTONS: std::sync::Once = std::sync::Once::new();
    LEAVING.store(true, std::sync::atomic::Ordering::Relaxed);
    BUTTONS.call_once(give_buttons_back);
    triggers::shutdown();
    if let Some(runner) = RUNNER.get() {
        runner.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn a_stored_button_has_a_number_of_its_own_and_only_back_and_forward_work_without_a_key() {
        assert_eq!((2..16).map(|row| stored_row(1 << row)).collect::<Vec<_>>(), (2..16).map(Some).collect::<Vec<_>>());
        assert_eq!([0, 1, 2, 0x50, 0xc3, 0xfd].map(stored_row), [None; 6]);
        assert_eq!([0x04, 0x08, 0x10, 0x20, 0x400, 0xc3].map(needs_key), [true, false, false, true, true, false]);
    }

    #[test]
    fn a_borrowed_key_without_a_macro_presses_nothing() {
        let mut player = player_for(&TakeoverMacro::default());
        let now = Instant::now();
        player.press(now);
        assert!(player.due(now).is_empty() && player.next_deadline().is_none());
        player.release(now);
        assert!(player.due(now).is_empty());
    }
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct FakeLink {
        log: Mutex<Vec<String>>,
        pending: Mutex<Vec<(String, TakeoverEvent)>>,
        sent: Mutex<Vec<KeyEvent>>,
        slow: Duration,
        asleep: AtomicBool,
    }

    impl FakeLink {
        fn press(&self, device: &str, control: u16, down: bool) {
            self.press_stored(device, control, down, None);
        }
        fn press_stored(&self, device: &str, control: u16, down: bool, stored: Option<[u8; 4]>) {
            self.pending.lock().unwrap().push((device.into(), TakeoverEvent { control, down, age_ms: 0, stored }));
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
        fn sent(&self) -> Vec<KeyEvent> {
            self.sent.lock().unwrap().clone()
        }
    }

    impl Link for FakeLink {
        fn sync(&self, device: &str, plan: &Plan) -> Result<(), String> {
            std::thread::sleep(self.slow);
            let host = if plan.from_host { " host" } else { "" };
            self.log.lock().unwrap().push(format!("sync {device} {:?} {:?}{host}", plan.controls, plan.host_buttons));
            Ok(())
        }
        fn drain(&self, device: &str) -> Result<Vec<TakeoverEvent>, String> {
            std::thread::sleep(Duration::from_millis(5));
            if self.asleep.load(Ordering::Relaxed) {
                self.log.lock().unwrap().push("asleep".into());
                return Err("asleep".into());
            }
            let mut pending = self.pending.lock().unwrap();
            let (mine, rest): (Vec<_>, Vec<_>) = pending.drain(..).partition(|(d, _)| d == device);
            *pending = rest;
            Ok(mine.into_iter().map(|(_, e)| e).collect())
        }
        fn stop(&self, device: &str) -> bool {
            self.log.lock().unwrap().push(format!("stop {device}"));
            !self.asleep.load(Ordering::Relaxed)
        }
        fn send(&self, event: KeyEvent) {
            self.sent.lock().unwrap().push(event);
        }
    }

    fn wait_for(what: impl Fn() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn tap(key: &str, mode: Mode) -> TakeoverMacro {
        TakeoverMacro {
            steps: vec![
                Step { key: key.into(), down: true, delay: 5 },
                Step { key: key.into(), down: false, delay: 0 },
            ],
            mode,
            hold: vec![],
            release: vec![],
        }
    }

    const A: KeyEvent = KeyEvent { usage: 0x04, down: true };
    const B: KeyEvent = KeyEvent { usage: 0x05, down: true };

    fn runner() -> (Arc<FakeLink>, MacroRunner) {
        let link = Arc::new(FakeLink::default());
        let runner = MacroRunner::start(link.clone(), MacroStore::at(None));
        (link, runner)
    }

    #[test]
    fn a_device_macro_takes_its_button_over_and_plays() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x00c3, Some(tap("A", Mode::Once)));
        assert!(wait_for(|| link.log().iter().any(|l| l == "sync m [195] []")), "{:?}", link.log());
        link.press("m", 0x00c3, true);
        assert!(wait_for(|| link.sent().len() == 2), "{:?}", link.sent());
        assert_eq!(link.sent()[0], A);
        runner.shutdown();
    }

    #[test]
    fn a_sequence_plays_its_release_part_when_the_button_lets_go() {
        let (link, runner) = runner();
        let sequence = TakeoverMacro { mode: Mode::Sequence, release: tap("B", Mode::Once).steps, ..tap("A", Mode::Once) };
        runner.set_device_macro("m", 0x00c3, Some(sequence));
        assert!(wait_for(|| link.log().iter().any(|l| l.starts_with("sync m"))));
        link.press("m", 0x00c3, true);
        assert!(wait_for(|| link.sent().len() == 2), "{:?}", link.sent());
        assert_eq!(link.sent()[0], A);
        link.press("m", 0x00c3, false);
        assert!(wait_for(|| link.sent().len() == 4), "{:?}", link.sent());
        assert_eq!(link.sent()[2], B);
        runner.shutdown();
    }

    #[test]
    fn host_mode_is_restored_only_where_no_saved_macro_needs_it() {
        let path = std::env::temp_dir().join(format!("openmouse-host-marks-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut marks = HostMarks::read(Some(path.clone()));
        marks.set("a", "Onboard");
        marks.set("b", "Onboard");
        let mut store = MacroStore::at(None);
        store.set("b", 0x08, Some(tap("A", Mode::Once)));
        store.set("a", 0x00c3, Some(tap("A", Mode::Once)));
        let again = HostMarks::read(Some(path.clone()));
        assert_eq!(again.pending(&store), vec![("a".to_string(), "Onboard".to_string())]);
        let mut again = again;
        again.remove("a");
        assert_eq!(HostMarks::read(Some(path.clone())).get("a"), None);
        assert_eq!(HostMarks::read(Some(path.clone())).get("b").as_deref(), Some("Onboard"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn the_same_error_is_logged_once_until_it_changes() {
        let mut seen = Seen::default();
        assert!(seen.fresh("m", "gone"));
        assert!(!seen.fresh("m", "gone"));
        assert!(seen.fresh("m", "busy"));
        assert!(seen.fresh("n", "gone"));
        seen.clear("m");
        assert!(seen.fresh("m", "busy"));
    }

    #[test]
    fn retries_slow_down_while_a_mouse_stays_away() {
        assert_eq!(retry_after(0), Duration::from_secs(1));
        assert_eq!(retry_after(1), Duration::from_secs(2));
        assert_eq!(retry_after(3), Duration::from_secs(8));
        assert_eq!(retry_after(20), Duration::from_secs(30));
    }

    #[test]
    fn side_buttons_go_through_host_mode() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x08, Some(tap("A", Mode::Once)));
        assert!(wait_for(|| link.log().iter().any(|l| l == "sync m [] [8]")), "{:?}", link.log());
        runner.shutdown();
    }

    #[test]
    fn a_side_button_without_a_macro_keeps_its_normal_press_until_it_is_let_go() {
        let (link, runner) = runner();
        runner.set_all_game_macros(BTreeMap::from([("m".to_string(), Macros::from([(0x08, tap("A", Mode::Once))]))]), BTreeSet::new());
        assert!(wait_for(|| link.log().iter().any(|l| l == "sync m [] [8]")), "{:?}", link.log());
        link.press("m", 0x10, true);
        assert!(wait_for(|| link.sent().len() == 1), "{:?}", link.sent());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(link.sent(), [KeyEvent { usage: inject::FORWARD, down: true }]);
        link.press("m", 0x10, false);
        assert!(wait_for(|| link.sent().len() == 2), "{:?}", link.sent());
        assert_eq!(link.sent()[1], KeyEvent { usage: inject::FORWARD, down: false });
        link.press_stored("m", 0x10, true, Some([0x80, 0x02, 0x05, 0x06]));
        assert!(wait_for(|| link.sent().len() == 5), "{:?}", link.sent());
        runner.set_all_game_macros(BTreeMap::new(), BTreeSet::new());
        assert!(wait_for(|| link.sent().len() == 8), "{:?}", link.sent());
        let keys: Vec<_> = link.sent()[2..].iter().map(|e| (e.usage, e.down)).collect();
        assert_eq!(keys, [(0xe0, true), (0xe2, true), (0x06, true), (0x06, false), (0xe2, false), (0xe0, false)]);
        runner.shutdown();
    }

    #[test]
    fn a_side_button_without_a_macro_does_what_the_mouse_stores_where_the_app_can() {
        let presses = |stored| side_button_presses(0x10, stored);
        assert_eq!(presses(None), [inject::FORWARD]);
        assert_eq!(presses(Some([0x80, 0x01, 0, 0x08])), [inject::BACK]);
        assert_eq!(presses(Some([0x80, 0x02, 0x01, 0x06])), [0xe0, 0x06]);
        assert_eq!(presses(Some([0x80, 0x02, 0x02, 0])), [0xe1]);
        let mute = if cfg!(target_os = "macos") { inject::FORWARD } else { inject::MEDIA | 0xe2 };
        assert_eq!(presses(Some([0x80, 0x03, 0, 0xe2])), [mute]);
        for other in [[0xff; 4], [0x90, 0x05, 0, 0], [0, 3, 0, 0], [0x80, 0x02, 0, 0], [0x80, 0x03, 0x01, 0xe2]] {
            assert_eq!(presses(Some(other)), [inject::FORWARD]);
        }
        assert!(side_button_presses(0x00c3, None).is_empty());
    }

    #[test]
    fn game_macros_override_device_macros() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x00c3, Some(tap("A", Mode::Once)));
        runner.set_game_macros("m", Some(Macros::from([(0x00c3, tap("B", Mode::Once))])));
        assert!(wait_for(|| link.log().iter().any(|l| l.starts_with("sync m"))));
        link.press("m", 0x00c3, true);
        assert!(wait_for(|| !link.sent().is_empty()));
        assert_eq!(link.sent()[0], B);
        runner.shutdown();
    }

    #[test]
    fn game_exit_restores_device_macros() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x00c3, Some(tap("A", Mode::Once)));
        runner.set_all_game_macros(BTreeMap::from([("m".to_string(), Macros::from([(0x00c3, tap("B", Mode::Hold))]))]), BTreeSet::new());
        runner.set_all_game_macros(BTreeMap::new(), BTreeSet::new());
        assert!(wait_for(|| link.log().iter().filter(|l| l.starts_with("sync m")).count() >= 1));
        std::thread::sleep(Duration::from_millis(50));
        link.press("m", 0x00c3, true);
        assert!(wait_for(|| !link.sent().is_empty()));
        assert_eq!(link.sent()[0], A);
        runner.shutdown();
    }

    #[test]
    fn a_mouse_whose_buttons_moved_to_spare_keys_is_handed_back_until_the_game_ends() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x08, Some(tap("A", Mode::Once)));
        assert!(wait_for(|| link.log() == ["sync m [] [8]"]), "{:?}", link.log());
        let keyed = || BTreeSet::from(["m".to_string()]);
        runner.set_games(BTreeMap::new(), BTreeSet::new(), keyed());
        assert!(wait_for(|| link.log().last().is_some_and(|l| l == "stop m")), "{:?}", link.log());
        assert_eq!(runner.host_macros("m").len(), 1);
        runner.set_all_game_macros(BTreeMap::new(), BTreeSet::new());
        assert!(wait_for(|| link.log() == ["sync m [] [8]", "stop m", "sync m [] [8]"]), "{:?}", link.log());
        runner.set_device_macro("m", 0x00c3, Some(tap("B", Mode::Once)));
        runner.set_games(BTreeMap::new(), BTreeSet::new(), keyed());
        assert!(wait_for(|| link.log().last().is_some_and(|l| l == "sync m [195] []")), "{:?}", link.log());
        runner.shutdown();
    }

    #[test]
    fn a_game_macro_on_a_new_device_takes_it_over() {
        let (link, runner) = runner();
        runner.set_all_game_macros(BTreeMap::from([("g".to_string(), Macros::from([(0x0053, tap("B", Mode::Once))]))]), BTreeSet::new());
        assert!(wait_for(|| link.log().iter().any(|l| l == "sync g [83] []")), "{:?}", link.log());
        runner.set_all_game_macros(BTreeMap::new(), BTreeSet::new());
        assert!(wait_for(|| link.log().iter().any(|l| l == "stop g")), "{:?}", link.log());
        runner.shutdown();
    }

    #[test]
    fn the_mouse_is_told_again_when_the_user_takes_it_out_of_host_mode_during_a_game() {
        let (link, runner) = runner();
        let macros = || BTreeMap::from([("m".to_string(), Macros::from([(0x08, tap("A", Mode::Once))]))]);
        runner.set_all_game_macros(macros(), BTreeSet::from(["m".to_string()]));
        assert!(wait_for(|| link.log() == ["sync m [] [8] host"]), "{:?}", link.log());
        runner.set_all_game_macros(macros(), BTreeSet::new());
        assert!(wait_for(|| link.log() == ["sync m [] [8] host", "sync m [] [8]"]), "{:?}", link.log());
        runner.shutdown();
    }

    #[test]
    fn a_mouse_that_slept_is_handed_back_when_it_wakes() {
        let (link, runner) = runner();
        let count = |what: &str| link.log().iter().filter(|l| *l == what).count();
        runner.set_game_macros("m", Some(Macros::from([(0x08, tap("A", Mode::Once))])));
        assert!(wait_for(|| count("sync m [] [8]") == 1), "{:?}", link.log());
        link.asleep.store(true, Ordering::Relaxed);
        runner.set_game_macros("m", None);
        assert!(wait_for(|| count("stop m") == 1), "{:?}", link.log());
        runner.woke("m");
        assert!(wait_for(|| count("stop m") == 2), "{:?}", link.log());
        link.asleep.store(false, Ordering::Relaxed);
        assert!(wait_for(|| count("stop m") == 3), "{:?}", link.log());
        runner.woke("m");
        std::thread::sleep(Duration::from_millis(50));
        runner.shutdown();
        assert_eq!(count("stop m"), 3);
    }

    #[test]
    fn a_macro_held_on_a_mouse_that_is_unplugged_stops() {
        let (link, runner) = runner();
        runner.set_game_macros("m", Some(Macros::from([(0x68, tap("A", Mode::Hold))])));
        runner.set_game_macros("n", Some(Macros::from([(0x69, tap("B", Mode::Hold))])));
        assert!(wait_for(|| link.log().len() == 2), "{:?}", link.log());
        link.press("m", 0x68, true);
        link.press("n", 0x69, true);
        let count = |key: KeyEvent| link.sent().iter().filter(|e| **e == key).count();
        assert!(wait_for(|| count(A) > 2 && count(B) > 2), "{:?}", link.sent());
        runner.left("m");
        std::thread::sleep(Duration::from_millis(50));
        let (a, b) = (count(A), count(B));
        assert!(wait_for(|| count(B) > b + 2), "{:?}", link.sent());
        assert_eq!(count(A), a);
        assert_eq!(count(KeyEvent { down: false, ..A }), a);
        link.press("m", 0x68, true);
        assert!(wait_for(|| count(A) > a), "{:?}", link.sent());
        runner.shutdown();
    }

    #[test]
    fn a_mouse_that_wakes_is_listened_to_again_at_once() {
        let (link, runner) = runner();
        link.asleep.store(true, Ordering::Relaxed);
        runner.set_game_macros("m", Some(Macros::from([(0x08, tap("A", Mode::Once))])));
        let tries = || link.log().iter().filter(|l| *l == "asleep").count();
        assert!(wait_for(|| tries() == 1), "{:?}", link.log());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(tries(), 1);
        runner.woke("m");
        assert!(wait_for(|| tries() == 2), "{:?}", link.log());
        runner.shutdown();
    }

    #[test]
    fn a_slow_mouse_never_holds_up_the_window() {
        let link = Arc::new(FakeLink { slow: Duration::from_millis(400), ..Default::default() });
        let runner = MacroRunner::start(link.clone(), MacroStore::at(None));
        runner.set_device_macro("m", 0x00c3, Some(tap("A", Mode::Once)));
        std::thread::sleep(Duration::from_millis(100));
        let asked = Instant::now();
        runner.set_device_macro("m", 0x0053, Some(tap("B", Mode::Once)));
        assert_eq!(runner.device_macros("m").len(), 2);
        assert!(asked.elapsed() < Duration::from_millis(150), "waited {:?}", asked.elapsed());
        runner.shutdown();
    }

    #[test]
    fn removing_last_macro_stops_takeover() {
        let (link, runner) = runner();
        runner.set_device_macro("m", 0x00c3, Some(tap("A", Mode::Once)));
        assert!(wait_for(|| link.log().iter().any(|l| l.starts_with("sync m"))));
        runner.set_device_macro("m", 0x00c3, None);
        assert!(wait_for(|| link.log().iter().any(|l| l == "stop m")), "{:?}", link.log());
        assert!(runner.device_macros("m").is_empty());
        runner.shutdown();
    }

    #[test]
    fn shutdown_releases_everything() {
        let (link, runner) = runner();
        let hold = TakeoverMacro { steps: vec![Step { key: "A".into(), down: true, delay: 1000 }, Step { key: "A".into(), down: false, delay: 0 }], mode: Mode::Hold, hold: vec![], release: vec![] };
        runner.set_device_macro("m", 0x00c3, Some(hold));
        assert!(wait_for(|| link.log().iter().any(|l| l.starts_with("sync m"))));
        link.press("m", 0x00c3, true);
        assert!(wait_for(|| link.sent() == vec![A]));
        runner.shutdown();
        assert_eq!(link.sent(), vec![A, KeyEvent { usage: 0x04, down: false }]);
        assert!(link.log().iter().any(|l| l == "stop m"));
    }

    #[test]
    fn store_round_trips_and_ignores_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("openmouse-macros-{}", std::process::id()));
        let path = dir.join("logitech-macros.json");
        let mut store = MacroStore::at(Some(path.clone()));
        store.set("m", 0x00c3, Some(tap("A", Mode::Toggle)));
        assert_eq!(MacroStore::read(Some(path.clone())).get("m"), Macros::from([(0x00c3, tap("A", Mode::Toggle))]));
        std::fs::write(&path, "{ not json").unwrap();
        assert!(MacroStore::read(Some(path)).get("m").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn macros_saved_with_the_wait_before_each_step_keep_their_timing() {
        let old = r#"{"mode":"hold","steps":[{"key":"A","down":true,"delay":15},{"key":"A","down":false,"delay":30},{"key":"Y","down":true,"delay":100},{"key":"Y","down":false,"delay":40}]}"#;
        let loaded: TakeoverMacro = serde_json::from_str(old).unwrap();
        let step = |key: &str, down, delay| Step { key: key.into(), down, delay };
        let y = keymap::typing_key("Y");
        assert_eq!(
            loaded.steps,
            [step(player::PAUSE, false, 15), step("A", true, 30), step("A", false, 100), step(&y, true, 40), step(&y, false, 0)]
        );
        let again: TakeoverMacro = serde_json::from_str(&serde_json::to_string(&loaded).unwrap()).unwrap();
        assert_eq!(again, loaded);
    }
}
