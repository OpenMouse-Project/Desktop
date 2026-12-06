use crate::profiles::{GameProfile, Profiles};
use crate::write_queue::{QueuedEdit, WriteQueue, is_busy_retryable, is_mismatch};
use crate::write_safety::{self, PendingWarning};
use openmouse_protocol::{DeviceDriver, DeviceKey, DeviceReadout, GroupTransport};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex as StdMutex, mpsc::{self, Receiver, Sender}};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OmarchyThemeSeed {
    pub theme_name: String,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub accent: [u8; 3],
    pub is_light: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusSnapshot {
    pub connected: bool,
    pub device_name: Option<String>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub dpi: Option<u32>,
    pub polling_hz: Option<u32>,
    pub active_game: Option<String>,
    pub low_battery_threshold: u8,
    pub event: Option<String>,
}

pub type SharedStatus = Arc<(StdMutex<StatusSnapshot>, Condvar)>;

pub fn publish_status(shared: &SharedStatus, snapshot: StatusSnapshot) {
    let (lock, cvar) = &**shared;
    let mut guard = match lock.lock() { Ok(g) => g, Err(p) => p.into_inner() };
    *guard = snapshot;
    cvar.notify_all();
}

fn compute_status(engine: &Engine, event: Option<String>) -> StatusSnapshot {
    let mut snap = StatusSnapshot {
        low_battery_threshold: engine.low_battery_threshold,
        active_game: engine.active_game.clone(),
        event,
        ..Default::default()
    };
    if let Some(ro) = engine.tiles.get(engine.selected_key.as_deref().unwrap_or("")).and_then(|t| t.readout()) {
        snap.connected = true;
        snap.device_name = Some(ro.name.clone());
        snap.battery_pct = ro.battery_pct;
        snap.charging = ro.is_charging.unwrap_or(false);
        snap.dpi = ro.value("dpi").and_then(|v| v.as_f64()).map(|f| f as u32);
        snap.polling_hz = ro.value("polling_rate").and_then(|v| v.as_f64()).map(|f| f as u32);
        if snap.event.is_none() {
            if let Some(pct) = snap.battery_pct {
                if pct <= snap.low_battery_threshold { snap.event = Some("battery_low".into()); }
            }
        }
    }
    snap
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TileState {
    Idle,
    Connecting,
    Connected(DeviceReadout),
    Failed(String),
}

impl TileState {
    pub fn readout(&self) -> Option<&DeviceReadout> {
        match self { TileState::Connected(r) => Some(r), _ => None }
    }
}

#[derive(Debug, Clone)]
pub enum EngineCmd {
    Refresh { quiet: bool, force: bool },
    Select { key: String },
    Write { key: String, control_id: String, value: Value, confirmed: bool },
    SaveSettings(crate::AppSettings),
    Rescan,
    ActiveGame(Option<String>),
    FocusActive(bool),
    ShutdownAndRestore(std::sync::mpsc::SyncSender<()>),
    SetProfile { game: String, device_key: String, profile: GameProfile },
    DeleteProfile { game: String, device_key: String },
    SetProfileOverride { game: String, device_key: String, overridden: bool },
    Shutdown,
    /// USB topology changed (sysfs enumeration may differ; emitted by the daemon/UI hotplug watcher).
    UsbTopologyChanged,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Snapshot { tiles: Vec<(String, TileState)>, selected: Option<String> },
    Warning(PendingWarning),
    WriteFinished { key: String, control_id: String, ok: bool, message: String },
    Toast(String),
    ProfilesChanged(Profiles),
    OmarchyThemeChanged(Option<OmarchyThemeSeed>),
    ActiveGameChanged(Option<String>),
    PacketDiff { device_key: String, lines: Vec<String> },
    ConflictsChanged(Vec<String>),
    UsbTopologyChanged,
    DaemonDisconnected,
    LabSample { interval_ms: f64, switch_intervals: Vec<f64>, motion_counts: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome { Queued, Rerouted }

pub struct Engine {
    pub tiles: BTreeMap<String, TileState>,
    pub selected_key: Option<String>,
    pub ignored_keys: HashSet<String>,
    pub queue: WriteQueue,
    pub profiles: Profiles,
    pub low_battery_threshold: u8,
    pub active_game: Option<String>,
    pub restores: crate::profiles::Restores,
    pub focus_active: bool,
    pub polling_layers: crate::rules::PollingLayers,
    /// Last-used device (persisted via settings on Select), preferred on startup/reconnect.
    pub last_device_id: Option<String>,
    pub focus_switching: bool,
    pub battery_saver_polling: bool,
    pub battery_saver_threshold: u8,
}

impl Engine {
    pub fn new() -> Self {
        Self { tiles: BTreeMap::new(), selected_key: None, ignored_keys: HashSet::new(),
               queue: WriteQueue::new(), profiles: Profiles::loaded(),
               low_battery_threshold: 20, active_game: None,
               restores: crate::profiles::Restores::new(),
               focus_active: true, polling_layers: crate::rules::PollingLayers::new(), last_device_id: None, focus_switching: true,
               battery_saver_polling: true, battery_saver_threshold: 25 }
    }
    pub fn snapshot(&self) -> Vec<(String, TileState)> {
        self.tiles.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
    pub fn refresh(&mut self, found: Vec<DeviceReadout>, quiet: bool) {
        let found_keys: HashSet<String> = found.iter().map(|r| r.key.as_str().to_string()).collect();
        if quiet {
            // Quiet refresh (game launch etc.): a device whose re-read failed is simply
            // absent from `found` — keep its existing Connected tile instead of dropping it.
            self.tiles.retain(|k, t| found_keys.contains(k) || matches!(t, TileState::Connected(_)));
        } else {
            // Full refresh: prune tiles for devices that are no longer enumerated.
            self.tiles.retain(|k, _| found_keys.contains(k));
        }
        for readout in found {
            let key = readout.key.as_str().to_string();
            if self.ignored_keys.contains(&key) { continue; }
            self.tiles.insert(key, TileState::Connected(readout));
        }
        let selected_ok = self
            .selected_key
            .as_deref()
            .map(|k| matches!(self.tiles.get(k), Some(TileState::Connected(_))))
            .unwrap_or(false);
        if !selected_ok {
            self.selected_key = self
                .last_device_id
                .clone()
                .filter(|id| matches!(self.tiles.get(id), Some(TileState::Connected(_))))
                .or_else(|| self.tiles.keys().find(|k| self.tiles[*k].readout().is_some()).cloned());
            self.queue.set_selected(self.selected_key.clone());
        }
    }
    pub fn apply_failure(&mut self, key: &str, message: &str, quiet: bool) {
        if message.contains("is not a mouse") {
            self.ignored_keys.insert(key.to_string());
            self.tiles.remove(key);
            if self.selected_key.as_deref() == Some(key) { self.selected_key = None; }
            return;
        }
        if quiet && matches!(self.tiles.get(key), Some(TileState::Connected(_))) {
            return;
        }
        self.tiles.insert(key.to_string(), TileState::Failed(message.to_string()));
    }
    pub fn select(&mut self, key: &str) {
        self.selected_key = Some(key.to_string());
        self.queue.set_selected(Some(key.to_string()));
    }
    pub fn pending_warning(&self, key: &str, control_id: &str, value: &Value) -> Option<PendingWarning> {
        let readout = self.tiles.get(key).and_then(|t| t.readout())?;
        let current = readout.value(control_id).cloned().unwrap_or(Value::Null);
        write_safety::warning(control_id, value, &current, &readout.brand)
            .map(|message| PendingWarning { key: key.into(), control_id: control_id.into(), value: value.clone(), message })
    }
    pub fn override_game_for(&self, device_key: &str) -> Option<String> {
        self.profiles.store.iter()
            .find(|(g, devices)| devices.contains_key(device_key) && self.profiles.overrides.contains(&crate::profiles::restore_key(g, device_key)))
            .map(|(g, _)| g.clone())
    }

    pub fn begin_game(&mut self, game: &str, device_key: &str) -> Option<GameProfile> {
        let profile = self.profiles.get(game, device_key)?.clone();
        let key = crate::profiles::restore_key(game, device_key);
        if !self.restores.contains_key(&key) {
            if let Some(ro) = self.tiles.get(device_key).and_then(|t| t.readout()) {
                let snap = snapshot_values(ro, &profile.values);
                self.restores.insert(key, snap);
            }
        }
        Some(profile)
    }

    pub fn end_game(&self, game: &str, device_key: &str) -> Option<GameProfile> {
        self.restores.get(&crate::profiles::restore_key(game, device_key)).cloned()
    }

    pub fn clear_restore(&mut self, game: &str, device_key: &str) {
        self.restores.remove(&crate::profiles::restore_key(game, device_key));
    }

    pub fn take_orphaned_restores(&self, connected: &[String]) -> Vec<(String, String, GameProfile)> {
        self.restores
            .iter()
            .filter_map(|(key, prof)| {
                let (game, dk) = key.split_once('|')?;
                if connected.iter().any(|c| c == dk) && self.active_game.as_deref() != Some(game) {
                    Some((game.to_string(), dk.to_string(), prof.clone()))
                } else {
                    None
                }
            })
            .collect()
}
    pub fn plan_write(&mut self, key: &str, control_id: &str, value: Value, confirmed: bool) -> Result<PlanOutcome, PendingWarning> {
        // Active game override redirects writes to the profile, not hardware.
        if let Some(game) = self.override_game_for(key) {
            if let Some(mut prof) = self.profiles.get(&game, key).cloned() {
                prof.values.insert(control_id.to_string(), value);
                self.profiles.set(&game, key, prof);
                return Ok(PlanOutcome::Rerouted);
            }
        }
        if !confirmed {
            if let Some(w) = self.pending_warning(key, control_id, &value) { return Err(w); }
        }
        self.queue.push(QueuedEdit { key: key.into(), control_id: control_id.into(), value });
        Ok(PlanOutcome::Queued)
    }    pub fn set_profile(&mut self, game: &str, device_key: &str, profile: GameProfile) {
        self.profiles.set(game, device_key, profile);
    }
    pub fn delete_profile(&mut self, game: &str, device_key: &str) {
        self.profiles.remove(game, device_key);
    }
    pub fn set_profile_override(&mut self, game: &str, device_key: &str, overridden: bool) {
        if overridden { self.profiles.mark_override(game, device_key); }
        else { self.profiles.clear_override(game, device_key); }
    }
}

impl Default for Engine { fn default() -> Self { Self::new() } }
struct DeviceSession {
    driver: Box<dyn DeviceDriver>,
    transport: Option<GroupTransport>,
    /// HID paths enumerated when this session was established (cache key).
    paths: Vec<String>,
}

fn same_paths(a: &[String], b: &[String]) -> bool {
    let mut x = a.to_vec();
    x.sort();
    let mut y = b.to_vec();
    y.sort();
    x == y
}

pub struct DeviceWorker {
    pub cmd_tx: Sender<EngineCmd>,
    pub event_rx: std::sync::Arc<std::sync::Mutex<Receiver<EngineEvent>>>,
    pub status: SharedStatus,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Collapse queued Refresh/Rescan commands behind `cmd` into it
/// (quiet = AND, force = OR); all other commands keep FIFO order in `pending`.
fn coalesce_pending_refresh(rx: &Receiver<EngineCmd>, cmd: &mut EngineCmd, pending: &mut VecDeque<EngineCmd>) {
    let EngineCmd::Refresh { quiet, force } = cmd else { return };
    while let Ok(next) = rx.try_recv() {
        match next {
            EngineCmd::Refresh { quiet: q, force: f } => {
                *quiet = *quiet && q;
                *force = *force || f;
            }
            EngineCmd::Rescan => *force = true,
            other => pending.push_back(other),
        }
    }
}

impl DeviceWorker {
    pub fn spawn() -> Self {
        let (mock_readouts, suppress) = openmouse_protocol::mock_devices_from_env();
        Self::spawn_inner(mock_readouts, suppress, true)
    }
    pub fn spawn_with_mocks(readouts: Vec<DeviceReadout>) -> Self {
        Self::spawn_inner(readouts, true, false)
    }
    fn spawn_inner(mock_readouts: Vec<DeviceReadout>, suppress_real: bool, use_real: bool) -> Self {
        let shared_status: SharedStatus = Arc::new((StdMutex::new(StatusSnapshot::default()), Condvar::new()));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<EngineEvent>();
        let shared_status_thread = shared_status.clone();
        let handle = std::thread::Builder::new()
            .name("openmouse-core-worker".into())
            .spawn(move || {
                let mut engine = Engine::new();
                engine.last_device_id = crate::settings::load_settings().last_device_id;
                engine.restores = crate::profiles::load_restores();
                let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                let mut sessions: BTreeMap<String, DeviceSession> = BTreeMap::new();
                publish_status(&shared_status_thread, StatusSnapshot::default());
                let mut pending_cmds: VecDeque<EngineCmd> = VecDeque::new();
                loop {
                    let mut cmd = match pending_cmds.pop_front() {
                        Some(c) => c,
                        None => match cmd_rx.recv() { Ok(c) => c, Err(_) => break },
                    };
                    if matches!(cmd, EngineCmd::Rescan) { cmd = EngineCmd::Refresh { quiet: false, force: true }; }
                    coalesce_pending_refresh(&cmd_rx, &mut cmd, &mut pending_cmds);
                    match cmd {
                        EngineCmd::Rescan => {}
                        EngineCmd::UsbTopologyChanged => {
                            let _ = ev_tx.send(EngineEvent::UsbTopologyChanged);
                        }
                        EngineCmd::Shutdown => break,
                        EngineCmd::ActiveGame(game) => {
                            let _ = restore_active_profile(&mut engine, &mut sessions, &mock_readouts, &ev_tx);
                            let mut event = None;
                            if let Some(g) = &game {
                                if let Some(dk) = engine.selected_key.clone() {
                                    if let Some(profile) = engine.begin_game(g, &dk) {
                                        persist_restores(&engine.restores);
                                        if apply_values(&mut engine, &mut sessions, &mock_readouts, &dk, &profile.values) {
                                            if let Some(hz) = profile.values.get("polling_rate").and_then(|v| v.as_f64()) {
                                                engine.polling_layers.game_target = Some(hz as u32);
                                                engine.polling_layers.last_applied = Some(hz as u32);
                                            }
                                            event = Some("profile_applied".to_string());
                                            send_snapshot(&engine, &ev_tx);
                                        }
                                    }
                                }
                            }
                            engine.active_game = game.clone();
                            let _ = ev_tx.send(EngineEvent::ActiveGameChanged(game));
                            publish_status(&shared_status_thread, compute_status(&engine, event));
                        }                        EngineCmd::FocusActive(active) => {
                            engine.focus_active = active;
                            if engine.focus_switching {
                                let event = apply_rules(&mut engine, &mut sessions, &mock_readouts);
                                publish_status(&shared_status_thread, compute_status(&engine, event));
                                send_snapshot(&engine, &ev_tx);
                            }
                        }
                        EngineCmd::ShutdownAndRestore(done_tx) => {
                            let _ = restore_active_profile(&mut engine, &mut sessions, &mock_readouts, &ev_tx);
                            engine.active_game = None;
                            let _ = done_tx.send(());
                            break;
                        }
                        EngineCmd::SaveSettings(settings) => {
                            engine.low_battery_threshold = settings.low_battery_threshold;
                            engine.focus_switching = settings.focus_switching;
                            engine.battery_saver_polling = settings.battery_saver_polling;
                            engine.battery_saver_threshold = settings.battery_saver_threshold;
                            if let Err(e) = crate::settings::save_settings(&settings) {
                                crate::logging::log_line(&format!("save settings: {e}"));
                            }
                            publish_status(&shared_status_thread, compute_status(&engine, None));
                        }
                        EngineCmd::SetProfile { game, device_key, profile } => {
                            engine.profiles.set(&game, &device_key, profile);
                            persist_profiles(&engine.profiles);
                            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                        }
                        EngineCmd::DeleteProfile { game, device_key } => {
                            engine.profiles.remove(&game, &device_key);
                            persist_profiles(&engine.profiles);
                            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                        }
                        EngineCmd::SetProfileOverride { game, device_key, overridden } => {
                            if overridden { engine.profiles.mark_override(&game, &device_key); }
                            else { engine.profiles.clear_override(&game, &device_key); }
                            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                        }
                        EngineCmd::Select { key } => {
                            engine.select(&key);
                            engine.last_device_id = Some(key.clone());
                            {
                                let mut st = crate::settings::load_settings();
                                st.last_device_id = Some(key.clone());
                                if let Err(e) = crate::settings::save_settings(&st) {
                                    crate::logging::log_line(&format!("save last_device_id: {e}"));
                                }
                            }
                            send_snapshot(&engine, &ev_tx);

                            publish_status(&shared_status_thread, compute_status(&engine, None));
                        }
                        EngineCmd::Refresh { quiet, force } => {
                            let found = collect_readouts(&mock_readouts, suppress_real, use_real, &mut sessions, &engine.tiles, force);
                            let keys: Vec<String> = found.iter().map(|r| r.key.as_str().to_string()).collect();
                            if engine.profiles.adopt_all_legacy(&found) {
                                persist_profiles(&engine.profiles);
                            }
                            engine.refresh(found, quiet);
                            let orphans = engine.take_orphaned_restores(&keys);
                            for (game, dk, snap) in orphans {
                                if apply_values(&mut engine, &mut sessions, &mock_readouts, &dk, &snap.values) {
                                    engine.clear_restore(&game, &dk);
                                    persist_restores(&engine.restores);
                                }
                            }
                            let rule_event = apply_rules(&mut engine, &mut sessions, &mock_readouts);
                            publish_status(&shared_status_thread, compute_status(&engine, rule_event));
                            send_snapshot(&engine, &ev_tx);
                            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                        }
                        EngineCmd::Write { key, control_id, value, confirmed } => {
                            match engine.plan_write(&key, &control_id, value.clone(), confirmed) {
                                Err(w) => { let _ = ev_tx.send(EngineEvent::Warning(w)); }
                                Ok(PlanOutcome::Rerouted) => {
                                    persist_profiles(&engine.profiles);
                                    let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                                    send_snapshot(&engine, &ev_tx);
                                }
                                Ok(PlanOutcome::Queued) => {
                                    execute_next_write(&mut engine, &mut sessions, &mock_readouts, &ev_tx);
                                    publish_status(&shared_status_thread, compute_status(&engine, None));
                                    send_snapshot(&engine, &ev_tx);
                                }
                            }
                        }
                    }
                }
            })
            .expect("spawn openmouse-core-worker");
        Self { cmd_tx, event_rx: std::sync::Arc::new(std::sync::Mutex::new(ev_rx)), status: shared_status, handle: Some(handle) }
    }
    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
        if let Some(h) = self.handle.take() { let _ = h.join(); }
    }
}

impl Drop for DeviceWorker {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
    }
}

fn persist_profiles(profiles: &Profiles) {
    if let Err(e) = crate::profiles::save_store(&profiles.store) {
        crate::logging::log_line(&format!("save profiles: {e}"));
    }
}
fn send_snapshot(engine: &Engine, ev_tx: &Sender<EngineEvent>) {
    let _ = ev_tx.send(EngineEvent::Snapshot { tiles: engine.snapshot(), selected: engine.selected_key.clone() });
}

fn fresh_driver_for(vid: u16, pid: u16, product: &str) -> Option<Box<dyn DeviceDriver>> {
    use openmouse_protocol::drivers::{generic::GenericMouseDriver, keyboard::{MchoseKeyboardDriver, WuqueKeyboardDriver}, logitech::LogitechDriver, razer::RazerDriver, via::ViaKeyboardDriver};
    let mut candidates: Vec<(u32, Box<dyn DeviceDriver>)> = vec![
        (openmouse_protocol::engines::compx::CompxEngine::default().score(vid, pid, product).unwrap_or(0), Box::new(openmouse_protocol::engines::compx::CompxEngine::default()) as Box<dyn DeviceDriver>),
        (LogitechDriver::for_pid(pid).score(vid, pid, product).unwrap_or(0), Box::new(LogitechDriver::for_pid(pid)) as Box<dyn DeviceDriver>),
        (RazerDriver::default().score(vid, pid, product).unwrap_or(0), Box::new(RazerDriver::default())),
        (ViaKeyboardDriver.score(vid, pid, product).unwrap_or(0), Box::new(ViaKeyboardDriver)),
        (MchoseKeyboardDriver.score(vid, pid, product).unwrap_or(0), Box::new(MchoseKeyboardDriver)),
        (WuqueKeyboardDriver.score(vid, pid, product).unwrap_or(0), Box::new(WuqueKeyboardDriver)),
        (GenericMouseDriver.score(vid, pid, product).unwrap_or(0), Box::new(GenericMouseDriver)),
    ];
    candidates.retain(|(s, _)| *s > 0);
    candidates.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    candidates.into_iter().next().map(|(_, d)| d)
}

fn collect_readouts(
    mock_readouts: &[DeviceReadout],
    suppress_real: bool,
    use_real: bool,
    sessions: &mut BTreeMap<String, DeviceSession>,
    tiles: &BTreeMap<String, TileState>,
    force: bool,
) -> Vec<DeviceReadout> {
    if !mock_readouts.is_empty() || suppress_real {
        return mock_readouts.to_vec();
    }
    if !use_real { return Vec::new(); }
    let mut out = Vec::new();
    let mut enumerated_keys: Vec<String> = Vec::new();
    let mut by_key: BTreeMap<(u16, u16), Vec<openmouse_hid::DeviceInfo>> = BTreeMap::new();
    for d in openmouse_hid::enumerate_devices() { by_key.entry((d.vid, d.pid)).or_default().push(d); }
    for ((vid, pid), infos) in by_key {
        let key = DeviceKey::from_vid_pid(vid, pid).as_str().to_string();
        enumerated_keys.push(key.clone());
        let paths: Vec<String> = infos.iter().map(|i| i.path.clone()).collect();
        if !force {
            if let Some(TileState::Connected(cached)) = tiles.get(&key) {
                if let Some(sess) = sessions.get(&key) {
                    if sess.transport.is_some() && same_paths(&sess.paths, &paths) {
                        out.push(cached.clone());
                        continue;
                    }
                }
            }
        }
        let Some(info) = infos.first() else { continue };
        let product = info.product.clone().unwrap_or_default();
        let Some(mut driver) = fresh_driver_for(vid, pid, &product) else { continue };
        let group = match openmouse_hid::hid_open(vid, pid) {
            Ok(g) => g,
            Err(e) => {
                crate::logging::log_line(&format!("hid_open {vid:04x}:{pid:04x}: {e}"));
                continue;
            }
        };
        let mut transport = GroupTransport(group);
        match driver.connect_and_read(&mut transport, info) {
            Ok(readout) => {
                let key = readout.key.as_str().to_string();
                sessions.insert(key, DeviceSession { driver, transport: Some(transport), paths });
                out.push(readout);
            }
            Err(e) => {
                crate::logging::log_line(&format!("connect_and_read {vid:04x}:{pid:04x}: {e}"));
                continue;
            }
        }
    }
    // Devices no longer enumerated: drop their sessions, closing the HID
    // group when no remaining session shares the same VID:PID.
    let stale: Vec<String> = sessions.keys().filter(|k| !enumerated_keys.contains(*k)).cloned().collect();
    for k in stale {
        sessions.remove(&k);
        if let Some(vp) = DeviceKey::parse(&k) {
            let shared = sessions.keys().any(|other| DeviceKey::parse(other) == Some(vp));
            if !shared { openmouse_hid::hid_close(&k); }
        }
    }
    out
}
fn tile_device_info(engine: &Engine, key: &str) -> Option<openmouse_hid::DeviceInfo> {
    let readout = engine.tiles.get(key).and_then(|t| t.readout())?;
    let (vid, pid) = DeviceKey::parse(readout.key.as_str())?;
    Some(openmouse_hid::DeviceInfo { vid, pid, product: Some(readout.name.clone()), path: String::new(), usage_page: 1, usage: 2 })
}

fn snapshot_values(ro: &DeviceReadout, keys: &BTreeMap<String, Value>) -> GameProfile {
    let mut values = BTreeMap::new();
    for k in keys.keys() {
        if let Some(v) = ro.value(k) {
            values.insert(k.clone(), v.clone());
        }
    }
    GameProfile { values, auto_apply: false }
}

fn persist_restores(restores: &crate::profiles::Restores) {
    if let Err(e) = crate::profiles::save_restores(restores) {
        crate::logging::log_line(&format!("save restores: {e}"));
    }
}

fn apply_values(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    key: &str,
    values: &BTreeMap<String, Value>,
) -> bool {
    let mock_ro = mock_readouts.iter().find(|r| r.key.as_str() == key).cloned();
    if mock_ro.is_some() {
        let tile_ro = engine.tiles.get(key).and_then(|t| t.readout()).cloned();
        let Some(mut updated) = tile_ro.or(mock_ro) else { return false };
        for (cid, v) in values {
            if let Some(slot) = updated.values.get_mut(cid) {
                *slot = v.clone();
            }
            if let Some(c) = updated.controls.iter_mut().find(|c| c.id == *cid) {
                c.current = v.clone();
            }
            updated.written.insert(cid.clone(), v.clone());
        }
        engine.tiles.insert(key.to_string(), TileState::Connected(updated));
        return true;
    }
    let Some(session) = sessions.get_mut(key) else { return false };
    let Some(transport) = session.transport.as_mut() else { return false };
    for (cid, v) in values {
        if session.driver.write_control(transport, cid, v).is_err() {
            return false;
        }
    }
    if let Some(info) = tile_device_info(engine, key) {
        if let Ok(readback) = session.driver.connect_and_read(transport, &info) {
            engine.tiles.insert(key.to_string(), TileState::Connected(readback));
        }
    }
    true
}
fn apply_rules(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
) -> Option<String> {
    let dk = engine.selected_key.clone()?;
    let ro = engine.tiles.get(&dk).and_then(|t| t.readout())?.clone();
    let polling = ro.value("polling_rate").and_then(|v| v.as_f64()).unwrap_or(0.0) as u32;
    if polling > 0 {
        engine.polling_layers.observe_baseline(polling);
    }
    engine.polling_layers.focus_away_cap =
        if engine.active_game.is_some() && !engine.focus_active {
            Some(crate::rules::DESKTOP_POLLING as u32)
        } else {
            None
        };
    engine.polling_layers.battery_cap =
        if engine.battery_saver_polling
            && !ro.is_charging.unwrap_or(false)
            && ro.battery_pct.map(|b| b <= engine.battery_saver_threshold).unwrap_or(false)
        {
            Some(crate::rules::DESKTOP_POLLING as u32)
        } else {
            None
        };
    let target = engine.polling_layers.next_write()?;
    let saver_active = engine.polling_layers.battery_cap.is_some();
    let vals = BTreeMap::from([("polling_rate".to_string(), serde_json::json!(target))]);
    if apply_values(engine, sessions, mock_readouts, &dk, &vals) {
        engine.polling_layers.mark_applied(target);
        if saver_active {
            return Some("battery_saver".to_string());
        }
    }
    None
}

fn restore_active_profile(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
) -> bool {
    let Some(prev) = engine.active_game.clone() else { return false };
    let Some(dk) = engine.selected_key.clone() else { return false };
    let Some(snapshot) = engine.end_game(&prev, &dk) else { return false };
    if apply_values(engine, sessions, mock_readouts, &dk, &snapshot.values) {
        engine.clear_restore(&prev, &dk);
        persist_restores(&engine.restores);
        if let Some(hz) = snapshot.values.get("polling_rate").and_then(|v| v.as_f64()) {
            engine.polling_layers.last_applied = Some(hz as u32);
        }
        engine.polling_layers.game_target = None;
        send_snapshot(engine, ev_tx);
        true
    } else {
        false
    }
}
/// Outcome of the post-write read-back: a failed re-read is a verification failure
/// (`UnverifiedReadback`), never a silent success.
fn check_readback(
    result: Result<DeviceReadout, openmouse_protocol::ProtocolError>,
    control_id: &str,
    value: &Value,
) -> Result<DeviceReadout, String> {
    let readback = result.map_err(|e| format!("UnverifiedReadback: read-back verification failed: {e}"))?;
    if is_mismatch(&readback, control_id, value) {
        return Err("read-back mismatch".into());
    }
    Ok(readback)
}

fn execute_next_write(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
) {
    let Some(edit) = engine.queue.begin_next() else { return };
    // Fail closed: no driver writes to a device whose values are not verified
    // (explicit override OPENMOUSE_ALLOW_UNVERIFIED=1, mirroring the compx gate).
    let allow_unverified = std::env::var("OPENMOUSE_ALLOW_UNVERIFIED").as_deref() == Ok("1");
    let verified = engine
        .tiles
        .get(&edit.key)
        .and_then(|t| t.readout())
        .map(|r| r.values_verified)
        .unwrap_or(false)
        || mock_readouts
            .iter()
            .find(|r| r.key.as_str() == edit.key)
            .map(|r| r.values_verified)
            .unwrap_or(false);
    if !verified && !allow_unverified {
        engine.queue.finish(false);
        let _ = ev_tx.send(EngineEvent::WriteFinished {
            key: edit.key.clone(),
            control_id: edit.control_id.clone(),
            ok: false,
            message: "UnverifiedDevice: writes disabled until device values are verified (override OPENMOUSE_ALLOW_UNVERIFIED=1)".into(),
        });
        return;
    }
    if let Some(mock) = mock_readouts.iter().find(|r| r.key.as_str() == edit.key) {
        // Start from the CURRENT tile (which carries earlier writes), not the pristine
        // mock fixture — otherwise each write resets every other field to mock defaults
        // (e.g. a dpi write silently reset polling to 1000).
        let mut updated = engine
            .tiles
            .get(&edit.key)
            .and_then(|t| t.readout())
            .cloned()
            .unwrap_or_else(|| mock.clone());
        if let Some(v) = updated.values.get_mut(&edit.control_id) { *v = edit.value.clone(); }
        if let Some(c) = updated.controls.iter_mut().find(|c| c.id == edit.control_id) { c.current = edit.value.clone(); }
        updated.written.insert(edit.control_id.clone(), edit.value.clone());
        engine.tiles.insert(edit.key.clone(), TileState::Connected(updated));
        if edit.control_id == "polling_rate" {
            if let Some(hz) = edit.value.as_u64() {
                engine.polling_layers.user_set(hz as u32);
                engine.polling_layers.mark_applied(hz as u32);
            }
        }
        engine.queue.finish(true);
        let _ = ev_tx.send(EngineEvent::WriteFinished { key: edit.key.clone(), control_id: edit.control_id.clone(), ok: true, message: "written".into() });
        return;
    }
    let finish = |engine: &mut Engine, ok: bool, message: String| {
        if ok && edit.control_id == "polling_rate" {
            if let Some(hz) = edit.value.as_u64() {
                engine.polling_layers.user_set(hz as u32);
                engine.polling_layers.mark_applied(hz as u32);
            }
        }
        engine.queue.finish(ok);
        let _ = ev_tx.send(EngineEvent::WriteFinished { key: edit.key.clone(), control_id: edit.control_id.clone(), ok, message });
    };
    let Some(session) = sessions.get_mut(&edit.key) else {
        finish(engine, false, "device not connected".into());
        return;
    };
    let Some(transport) = session.transport.as_mut() else {
        finish(engine, false, "no transport".into());
        return;
    };
    let mut ok = false;
    let mut last_err = String::new();
    let mut best_err: Option<String> = None;
    for _ in 0..=crate::write_queue::BUSY_RETRY_COUNT {
        match session.driver.write_control(transport, &edit.control_id, &edit.value) {
            Ok(()) => { ok = true; break; }
            Err(e) if is_busy_retryable(&e) => { last_err = e.to_string(); std::thread::sleep(Duration::from_millis(crate::write_queue::BUSY_RETRY_MS)); }
            Err(e) => {
                let msg = e.to_string();
                if best_err.is_none() && !matches!(e, openmouse_protocol::ProtocolError::Unsupported(_)) { best_err = Some(msg.clone()); }
                last_err = msg; break;
            }
        }
    }
    if !ok {
        let raw = best_err.unwrap_or(last_err);
        finish(engine, false, crate::write_safety::problem(&raw));
        return;
    }
    std::thread::sleep(Duration::from_millis(crate::write_queue::SETTLE_MS));
    if let Some(info) = tile_device_info(engine, &edit.key) {
        let base_ro = engine.tiles.get(&edit.key).and_then(|t| t.readout()).cloned();
        let readback_result = match &base_ro {
            Some(base) => session.driver.read_control_back(transport, &edit.control_id, base),
            None => session.driver.connect_and_read(transport, &info),
        };
        match check_readback(readback_result, &edit.control_id, &edit.value) {
            Ok(readback) => {
                engine.tiles.insert(edit.key.clone(), TileState::Connected(readback));
            }
            Err(msg) => {
                finish(engine, false, msg);
                return;
            }
        }
    }
    finish(engine, true, "written".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_protocol::{ControlSpec, DeviceKey as DK};
    use serde_json::json;
    fn readout(key: &str, dpi: f64) -> DeviceReadout {
        let mut r = DeviceReadout::new(DK(key.into()), "Mouse", "Logitech", "logitech", false);
        r.values_verified = true;
        r.controls = vec![ControlSpec::number("dpi", "DPI", "Sensor", dpi, 50.0, 25600.0, 50.0)];
        r.finish()
    }
    #[test]
    fn orphaned_restore_applied_on_boot_connect() {
        let mut e = Engine::new();
        let ro = readout("046d:c547", 1600.0);
        e.refresh(vec![ro.clone()], false);
        e.restores.insert("VALORANT|046d:c547".into(), GameProfile::new(BTreeMap::from([("dpi".into(), json!(800.0))])));
        let orphans = e.take_orphaned_restores(&["046d:c547".into()]);
        assert_eq!(orphans.len(), 1);
        let (game, dk, snap) = orphans.into_iter().next().expect("orphan");
        let mut sessions = BTreeMap::new();
        assert!(apply_values(&mut e, &mut sessions, &[ro], &dk, &snap.values));
        e.clear_restore(&game, &dk);
        assert!(e.restores.is_empty(), "restore cleared on success");
        assert_eq!(e.tiles["046d:c547"].readout().expect("tile").value("dpi"), Some(&json!(800.0)));
    }
    #[test]
    fn fresh_driver_picks_compx_for_r1() {
        let d = fresh_driver_for(0x1D57, 0xFA60, "2.4G Wireless Device").expect("a driver");
        assert_eq!(d.name(), "compx", "R1 must route to the Compx engine, not generic");
        let g = fresh_driver_for(0x9999, 0x0001, "Mystery").expect("generic fallback");
        assert_eq!(g.name(), "generic");
    }

    #[test]
    fn unverified_mock_write_fails_closed() {
        std::env::remove_var("OPENMOUSE_ALLOW_UNVERIFIED");
        let mut e = Engine::new();
        let mut ro = readout("046d:c547", 1600.0);
        ro.values_verified = false;
        let ro = ro.finish();
        e.refresh(vec![ro.clone()], false);
        assert_eq!(e.plan_write("046d:c547", "dpi", json!(800), true), Ok(PlanOutcome::Queued));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sessions = BTreeMap::new();
        execute_next_write(&mut e, &mut sessions, &[ro], &tx);
        match rx.try_recv() {
            Ok(EngineEvent::WriteFinished { ok, message, .. }) => {
                assert!(!ok);
                assert!(message.contains("UnverifiedDevice"), "{message}");
            }
            other => panic!("expected WriteFinished failure, got {other:?}"),
        }
        assert_eq!(e.tiles["046d:c547"].readout().expect("tile").value("dpi"), Some(&json!(1600.0)));
    }

    #[test]
    fn readback_outcomes() {
        let err = check_readback(
            Err(openmouse_protocol::ProtocolError::Transport("boom".into())),
            "dpi",
            &json!(800),
        );
        assert!(err.unwrap_err().contains("UnverifiedReadback"));
        let ok_ro = readout("046d:c547", 800.0);
        assert!(check_readback(Ok(ok_ro), "dpi", &json!(800)).is_ok());
        let bad_ro = readout("046d:c547", 800.0);
        let mismatch = check_readback(Ok(bad_ro), "dpi", &json!(1600));
        assert!(mismatch.unwrap_err().contains("read-back mismatch"));
    }

    #[test]
    fn refresh_prunes_stale_and_prefers_last_device() {
        let mut e = Engine::new();
        e.last_device_id = Some("1532:0091".into());
        e.refresh(vec![readout("046d:c547", 1600.0), readout("1532:0091", 800.0)], false);
        assert_eq!(e.selected_key.as_deref(), Some("1532:0091"), "last device preferred");
        e.refresh(vec![readout("046d:c547", 1600.0)], false);
        assert!(!e.tiles.contains_key("1532:0091"), "stale tile pruned");
        assert_eq!(e.selected_key.as_deref(), Some("046d:c547"), "selection falls back");
        // Quiet refresh preserves Connected tiles missing from `found` (failed re-read).
        e.refresh(vec![readout("046d:c547", 1600.0), readout("1532:0091", 800.0)], false);
        e.refresh(vec![readout("046d:c547", 1600.0)], true);
        assert!(e.tiles.contains_key("1532:0091"), "quiet refresh preserves Connected tile");
    }

    #[test]
    fn engine_profile_crud_and_override() {
        let mut e = Engine::new();
        e.set_profile("game", "046d:c547", GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])));
        assert!(e.profiles.get("game", "046d:c547").is_some());
        e.set_profile_override("game", "046d:c547", true);
        assert!(e.profiles.overrides.contains("game|046d:c547"));
        assert!(!e.profiles.try_begin_apply("game", "046d:c547"));
        e.delete_profile("game", "046d:c547");
        assert!(e.profiles.get("game", "046d:c547").is_none());
    }
    #[test]
    fn engine_refresh_and_quiet_preservation() {
        let mut e = Engine::new();
        e.refresh(vec![readout("046d:c547", 800.0)], false);
        assert_eq!(e.selected_key.as_deref(), Some("046d:c547"));
        e.apply_failure("046d:c547", "timeout", true);
        assert!(e.tiles["046d:c547"].readout().is_some());
        e.apply_failure("046d:c547", "timeout", false);
        assert!(matches!(e.tiles["046d:c547"], TileState::Failed(_)));
    }
    #[test]
    fn engine_ignored_suppression() {
        let mut e = Engine::new();
        e.apply_failure("046d:c001", "046d:c001 is not a mouse", false);
        assert!(e.ignored_keys.contains("046d:c001"));
        e.refresh(vec![readout("046d:c001", 800.0)], false);
        assert!(!e.tiles.contains_key("046d:c001"));
    }
    #[test]
    fn engine_plan_write_gates_left_click() {
        let mut e = Engine::new();
        let mut r = readout("046d:c547", 800.0);
        r.controls.push(ControlSpec::choice("button.0", "Left button", "Buttons", json!("Left click"), vec![(json!("Right click"), "Right click".into())]));
        let r = r.finish();
        e.refresh(vec![r], false);
        let gated = e.plan_write("046d:c547", "button.0", json!("Right click"), false);
        assert!(gated.is_err());
        assert!(e.plan_write("046d:c547", "button.0", json!("Right click"), true).is_ok());
        assert_eq!(e.queue.pending_len(), 1);
    }
    #[test]
    fn profile_apply_restore_lifecycle() {
        let mut e = Engine::new();
        e.refresh(vec![readout("046d:c547", 800.0)], false);
        e.set_profile("game", "046d:c547", GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])));
        let prof = e.begin_game("game", "046d:c547").expect("profile");
        assert_eq!(prof.values.get("dpi"), Some(&json!(1600)));
        let snap = e.end_game("game", "046d:c547").expect("restore snapshot");
        assert_eq!(snap.values.get("dpi"), Some(&json!(800.0)), "snapshot captured pre-apply value");
        e.refresh(vec![readout("046d:c547", 1600.0)], false);
        let _ = e.begin_game("game", "046d:c547");
        let snap2 = e.end_game("game", "046d:c547").expect("restore");
        assert_eq!(snap2.values.get("dpi"), Some(&json!(800.0)), "existing restore wins");
        e.clear_restore("game", "046d:c547");
        assert!(e.end_game("game", "046d:c547").is_none());
    }

    #[test]
    fn locked_write_reroutes_into_profile() {
        let mut e = Engine::new();
        e.refresh(vec![readout("046d:c547", 800.0)], false);
        e.set_profile("game", "046d:c547", GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])));
        e.set_profile_override("game", "046d:c547", true);
        let outcome = e.plan_write("046d:c547", "dpi", json!(3200), true).expect("rerouted");
        assert_eq!(outcome, PlanOutcome::Rerouted);
        assert_eq!(e.profiles.get("game", "046d:c547").expect("profile").values.get("dpi"), Some(&json!(3200)));
        assert_eq!(e.queue.pending_len(), 0, "hardware queue untouched");
    }
    #[test]
    fn worker_mock_roundtrip() {
        let worker = DeviceWorker::spawn_with_mocks(vec![readout("046d:c547", 800.0)]);
        worker.cmd_tx.send(EngineCmd::Refresh { quiet: false, force: true }).expect("send refresh");
        let rx = worker.event_rx.lock().expect("rx lock");
        let mut ev = rx.recv_timeout(Duration::from_secs(5)).expect("first event");
        if matches!(ev, EngineEvent::ProfilesChanged(_)) {
            ev = rx.recv_timeout(Duration::from_secs(5)).expect("snapshot event");
        }
        match ev {
            EngineEvent::Snapshot { tiles, .. } => {
                assert_eq!(tiles.len(), 1);
                assert!(tiles[0].1.readout().is_some());
            }
            other => panic!("unexpected event {other:?}"),
        }
        drop(rx);
        worker.shutdown();
    }
    #[test]
    fn coalesce_collapses_refreshes_and_preserves_write_fifo() {
        let (tx, rx) = mpsc::channel::<EngineCmd>();
        for _ in 0..10 {
            tx.send(EngineCmd::Refresh { quiet: true, force: false }).unwrap();
        }
        tx.send(EngineCmd::Write { key: "k".into(), control_id: "dpi".into(), value: json!(1600), confirmed: false }).unwrap();
        tx.send(EngineCmd::Refresh { quiet: false, force: true }).unwrap();
        let mut cmd = EngineCmd::Refresh { quiet: true, force: false };
        let mut pending: VecDeque<EngineCmd> = VecDeque::new();
        coalesce_pending_refresh(&rx, &mut cmd, &mut pending);
        match cmd {
            EngineCmd::Refresh { quiet, force } => {
                assert!(!quiet, "a non-quiet refresh collapses quiet to false");
                assert!(force, "a forced refresh collapses force to true");
            }
            other => panic!("unexpected cmd {other:?}"),
        }
        assert_eq!(pending.len(), 1, "only the Write stays queued");
        assert!(matches!(pending.front(), Some(EngineCmd::Write { .. })));
    }
    #[test]
    fn same_paths_is_order_insensitive() {
        assert!(same_paths(&["b".into(), "a".into()], &["a".into(), "b".into()]));
        assert!(!same_paths(&["a".into()], &["a".into(), "b".into()]));
        assert!(same_paths(&[], &[]));
    }
}
