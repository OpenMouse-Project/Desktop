use crate::device_cache::{DeviceCache, load_cache, merge_cached_controls, save_cache};
use crate::profiles::{GameProfile, Profiles, RestoreEntry, Restores};
use crate::rules::PollingLayers;
use crate::write_queue::{QueuedEdit, WriteQueue, is_busy_retryable, is_mismatch};
use crate::write_safety::{self, PendingWarning};
use openmouse_hid::{HidError, InterfaceFilter, wake::WakeMonitor};
use openmouse_protocol::{
    ControlKind, DeviceDriver, DeviceKey, DeviceReadout, GroupTransport, HidTransport,
    ProtocolError,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{
    Arc, Condvar, Mutex as StdMutex,
    mpsc::{self, Receiver, RecvTimeoutError, Sender},
};
use std::time::{Duration, Instant};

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
    let mut guard = match lock.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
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
    if let Some(ro) = engine
        .tiles
        .get(engine.selected_key.as_deref().unwrap_or(""))
        .and_then(|t| t.readout())
    {
        snap.connected = true;
        snap.device_name = Some(ro.name.clone());
        snap.battery_pct = ro.battery_pct;
        snap.charging = ro.is_charging.unwrap_or(false);
        snap.dpi = ro.value("dpi").and_then(|v| v.as_f64()).map(|f| f as u32);
        snap.polling_hz = ro
            .value("polling_rate")
            .and_then(|v| v.as_f64())
            .map(|f| f as u32);
        if snap.event.is_none() {
            if let Some(pct) = snap.battery_pct {
                if pct <= snap.low_battery_threshold {
                    snap.event = Some("battery_low".into());
                }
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
    Asleep {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last: Option<Box<DeviceReadout>>,
        message: String,
    },
    PermissionDenied(String),
    Disconnected,
    Failed(String),
}

impl TileState {
    pub fn readout(&self) -> Option<&DeviceReadout> {
        match self {
            TileState::Connected(r) => Some(r),
            _ => None,
        }
    }
    pub fn last_readout(&self) -> Option<&DeviceReadout> {
        match self {
            TileState::Connected(r) => Some(r),
            TileState::Asleep { last: Some(r), .. } => Some(r),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOutcome {
    pub ok: bool,
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum EngineCmd {
    Refresh { quiet: bool, force: bool },
    /// Emitted automatically by `WakeMonitor` the instant an asleep mouse reports activity.
    DeviceWoke { key: String },
    Select { key: String },
    Write { key: String, control_id: String, value: Value, confirmed: bool },
    WriteSync {
        key: String,
        control_id: String,
        value: Value,
        confirmed: bool,
        reply: std::sync::mpsc::SyncSender<WriteOutcome>,
    },
    WriteBatch {
        key: String,
        edits: Vec<(String, Value)>,
        confirmed: bool,
    },
    WriteBatchSync {
        key: String,
        edits: Vec<(String, Value)>,
        confirmed: bool,
        reply: std::sync::mpsc::SyncSender<WriteOutcome>,
    },
    SaveSettings(crate::AppSettings),
    Rescan,
    ActiveGame(Option<String>),
    ReleaseProfile,
    FocusActive(bool),
    SystemResumed,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOutcome {
    Queued,
    Rerouted,
    Rejected(String),
}

pub struct Engine {
    pub tiles: BTreeMap<String, TileState>,
    pub selected_key: Option<String>,
    pub ignored_keys: HashSet<String>,
    pub queue: WriteQueue,
    pub profiles: Profiles,
    pub low_battery_threshold: u8,
    pub active_game: Option<String>,
    pub restores: Restores,
    pub focus_active: bool,
    /// Per-device polling rate layer state so high-rate mice never bleed into 1 kHz mice.
    pub polling_layers: BTreeMap<String, PollingLayers>,
    /// Last-used device (persisted via settings on Select), preferred on startup/reconnect.
    pub last_device_id: Option<String>,
    pub focus_switching: bool,
    pub battery_saver_polling: bool,
    pub battery_saver_threshold: u8,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            tiles: BTreeMap::new(),
            selected_key: None,
            ignored_keys: HashSet::new(),
            queue: WriteQueue::new(),
            profiles: Profiles::loaded(),
            low_battery_threshold: 20,
            active_game: None,
            restores: Restores::new(),
            focus_active: true,
            polling_layers: BTreeMap::new(),
            last_device_id: None,
            focus_switching: true,
            battery_saver_polling: true,
            battery_saver_threshold: 25,
        }
    }

    pub fn snapshot(&self) -> Vec<(String, TileState)> {
        self.tiles.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    fn ensure_selection(&mut self) {
        let is_good_tile = |t: &TileState| match t {
            TileState::Connected(r) => r.driver != "generic",
            TileState::Asleep { last: Some(r), .. } => r.driver != "generic",
            _ => false,
        };
        let is_usable = |t: &TileState| matches!(t, TileState::Connected(_) | TileState::Asleep { .. });
        let selected_ok = self
            .selected_key
            .as_deref()
            .and_then(|k| self.tiles.get(k))
            .map(|t| {
                let selected_is_generic = t
                    .last_readout()
                    .map(|r| r.driver == "generic")
                    .unwrap_or(false);
                if selected_is_generic && self.tiles.values().any(is_good_tile) {
                    false
                } else {
                    is_usable(t)
                }
            })
            .unwrap_or(false);
        if !selected_ok {
            self.selected_key = self
                .last_device_id
                .clone()
                .filter(|id| self.tiles.get(id).map(is_usable).unwrap_or(false))
                .or_else(|| {
                    self.tiles
                        .iter()
                        .find(|(_, t)| matches!(t, TileState::Connected(r) if r.driver != "generic"))
                        .map(|(k, _)| k.clone())
                })
                .or_else(|| {
                    self.tiles
                        .iter()
                        .find(|(_, t)| matches!(t, TileState::Asleep { .. }))
                        .map(|(k, _)| k.clone())
                })
                .or_else(|| self.tiles.keys().find(|k| self.tiles[*k].readout().is_some()).cloned());
            self.queue.set_selected(self.selected_key.clone());
        }
    }

    pub fn refresh(&mut self, found: Vec<DeviceReadout>, quiet: bool) {
        let found_keys: HashSet<String> = found.iter().map(|r| r.key.as_str().to_string()).collect();
        if quiet {
            // Quiet refresh: keep existing Connected/Asleep tiles not re-returned.
            self.tiles.retain(|k, t| {
                found_keys.contains(k) || matches!(t, TileState::Connected(_) | TileState::Asleep { .. })
            });
        } else {
            // Full refresh: prune tiles for devices no longer present.
            self.tiles.retain(|k, _| found_keys.contains(k));
        }
        for readout in found {
            let key = readout.key.as_str().to_string();
            if self.ignored_keys.contains(&key) {
                continue;
            }
            self.tiles.insert(key, TileState::Connected(readout));
        }
        self.ensure_selection();
    }

    fn apply_collect(&mut self, res: CollectResult, quiet: bool) {
        // Prune keys that disappeared from USB enumeration completely.
        let enumerated = &res.enumerated_keys;
        if quiet {
            self.tiles.retain(|k, t| {
                enumerated.contains(k)
                    || (!res.disconnected.contains(k) && matches!(t, TileState::Connected(_)))
            });
        } else {
            self.tiles.retain(|k, _| enumerated.contains(k));
        }
        for k in &res.disconnected {
            self.tiles.remove(k);
            self.polling_layers.remove(k);
        }
        for readout in res.readouts {
            let key = readout.key.as_str().to_string();
            if self.ignored_keys.contains(&key) {
                continue;
            }
            self.tiles.insert(key, TileState::Connected(readout));
        }
        for (key, message) in res.asleep {
            if self.ignored_keys.contains(&key) {
                continue;
            }
            let prev = self
                .tiles
                .get(&key)
                .and_then(|t| t.last_readout())
                .cloned()
                .or_else(|| res.cached_asleep.get(&key).cloned())
                .map(Box::new);
            self.tiles.insert(key, TileState::Asleep { last: prev, message });
        }
        for (key, message) in res.permission_denied {
            if self.ignored_keys.contains(&key) {
                continue;
            }
            self.tiles.insert(key, TileState::PermissionDenied(message));
        }
        for (key, message) in res.failed {
            self.apply_failure(&key, &message, quiet);
        }
        self.ensure_selection();
    }

    pub fn apply_failure(&mut self, key: &str, message: &str, quiet: bool) {
        if message.contains("is not a mouse") {
            self.ignored_keys.insert(key.to_string());
            self.tiles.remove(key);
            if self.selected_key.as_deref() == Some(key) {
                self.selected_key = None;
                self.queue.set_selected(None);
            }
            return;
        }
        if quiet && matches!(self.tiles.get(key), Some(TileState::Connected(_))) {
            return;
        }
        self.tiles
            .insert(key.to_string(), TileState::Failed(message.to_string()));
    }

    pub fn select(&mut self, key: &str) {
        self.selected_key = Some(key.to_string());
        self.queue.set_selected(Some(key.to_string()));
    }

    pub fn pending_warning(&self, key: &str, control_id: &str, value: &Value) -> Option<PendingWarning> {
        let readout = self.tiles.get(key).and_then(|t| t.readout())?;
        let current = readout.value(control_id).cloned().unwrap_or(Value::Null);
        write_safety::warning(control_id, value, &current, &readout.brand).map(|message| PendingWarning {
            key: key.into(),
            control_id: control_id.into(),
            value: value.clone(),
            message,
        })
    }

    pub fn override_game_for(&self, device_key: &str) -> Option<String> {
        self.profiles
            .store
            .iter()
            .find(|(g, devices)| {
                devices.contains_key(device_key) && self.profiles.is_overridden(g, device_key)
            })
            .map(|(g, _)| g.clone())
    }

    /// Snapshot baseline values and record a write-ahead restore entry for `(game, device_key)`.
    /// Refuses to apply if no connected readout exists, if any profile control cannot be snapshotted,
    /// if the device is overridden, or if the 64-entry restoration journal is full.
    pub fn begin_game(&mut self, game: &str, device_key: &str) -> Option<GameProfile> {
        self.begin_game_checked(game, device_key, false)
    }

    pub fn begin_game_checked(
        &mut self,
        game: &str,
        device_key: &str,
        require_auto_apply: bool,
    ) -> Option<GameProfile> {
        let profile = self.profiles.get(game, device_key)?.clone();
        if require_auto_apply && !profile.auto_apply {
            return None;
        }
        if self.profiles.is_overridden(game, device_key) {
            return None;
        }
        if profile.values.is_empty() {
            return None;
        }
        let ro = self.tiles.get(device_key).and_then(|t| t.readout())?;
        if !self.restores.contains(game, device_key) {
            let baseline = snapshot_values(ro, &profile.values)?;
            let entry = RestoreEntry {
                game: game.to_string(),
                device_key: device_key.to_string(),
                baseline,
                intended: profile.values.clone(),
            };
            if let Err(e) = self.restores.insert_if_absent(entry) {
                crate::logging::log_line(&format!("begin_game({game}, {device_key}): {e}"));
                return None;
            }
        }
        Some(profile)
    }

    pub fn end_game(&self, game: &str, device_key: &str) -> Option<GameProfile> {
        self.restores
            .get(game, device_key)
            .map(|e| e.baseline.clone())
    }

    pub fn clear_restore(&mut self, game: &str, device_key: &str) {
        self.restores.remove(game, device_key);
    }

    pub fn take_orphaned_restores(&self, connected: &[String]) -> Vec<RestoreEntry> {
        self.restores
            .orphaned_for_devices(connected, self.active_game.as_deref())
    }

    pub fn plan_write(
        &mut self,
        key: &str,
        control_id: &str,
        value: Value,
        confirmed: bool,
    ) -> Result<PlanOutcome, PendingWarning> {
        // Active game override redirects writes to the profile, not hardware.
        if let Some(game) = self.override_game_for(key) {
            if let Some(mut prof) = self.profiles.get(&game, key).cloned() {
                prof.values.insert(control_id.to_string(), value);
                self.profiles.set(&game, key, prof);
                return Ok(PlanOutcome::Rerouted);
            }
        }
        if !confirmed {
            if let Some(w) = self.pending_warning(key, control_id, &value) {
                return Err(w);
            }
        }
        let pushed = self.queue.push(QueuedEdit {
            key: key.into(),
            control_id: control_id.into(),
            value,
        });
        if pushed {
            Ok(PlanOutcome::Queued)
        } else {
            Ok(PlanOutcome::Rejected(
                "write rejected: device is not selected or write queue is full".into(),
            ))
        }
    }

    pub fn set_profile(&mut self, game: &str, device_key: &str, profile: GameProfile) {
        self.profiles.set(game, device_key, profile);
    }
    pub fn delete_profile(&mut self, game: &str, device_key: &str) {
        self.profiles.remove(game, device_key);
    }
    pub fn set_profile_override(&mut self, game: &str, device_key: &str, overridden: bool) {
        if overridden {
            self.profiles.mark_override(game, device_key);
        } else {
            self.profiles.clear_override(game, device_key);
        }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

struct DeviceSession {
    driver: Box<dyn DeviceDriver>,
    transport: Option<GroupTransport>,
    /// HID paths enumerated when this session was established (cache key).
    paths: Vec<String>,
    generation: u64,
    /// True after `connect_fast()` until incremental `enrich_step()` finishes.
    needs_enrich: bool,
    /// Last time passive telemetry (`poll_passive`) ran for this session.
    last_passive_poll: Instant,
}

#[derive(Debug, Clone)]
struct PendingVerify {
    edits: Vec<(String, Value)>,
    base_before: DeviceReadout,
    due_at: Instant,
}

#[derive(Default)]
struct CollectResult {
    readouts: Vec<DeviceReadout>,
    asleep: Vec<(String, String)>,
    cached_asleep: BTreeMap<String, DeviceReadout>,
    permission_denied: Vec<(String, String)>,
    failed: Vec<(String, String)>,
    disconnected: Vec<String>,
    enumerated_keys: HashSet<String>,
}

/// Zero-I/O dummy transport for non-HID-opening drivers (e.g. `GenericMouseDriver`).
struct NoopTransport;

impl HidTransport for NoopTransport {
    fn feature(&mut self, _payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
        Err(ProtocolError::Unsupported("no HID transport opened".into()))
    }
    fn get_feature(&mut self, _report_id: u8, _len: usize) -> Result<Vec<u8>, ProtocolError> {
        Err(ProtocolError::Unsupported("no HID transport opened".into()))
    }
    fn set_feature(&mut self, _payload: &[u8]) -> Result<(), ProtocolError> {
        Err(ProtocolError::Unsupported("no HID transport opened".into()))
    }
    fn output(&mut self, _payload: &[u8]) -> Result<(), ProtocolError> {
        Err(ProtocolError::Unsupported("no HID transport opened".into()))
    }
    fn input(&mut self, _timeout_ms: u32) -> Result<Option<Vec<u8>>, ProtocolError> {
        Ok(None)
    }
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

/// Collapse ONLY adjacent queued Refresh/Rescan commands immediately following `cmd`
/// (quiet = AND, force = OR). Stop immediately at the first non-refresh barrier so
/// commands are NEVER reordered across Write, Select, ActiveGame, or Shutdown.
fn coalesce_pending_refresh(
    rx: &Receiver<EngineCmd>,
    cmd: &mut EngineCmd,
    pending: &mut VecDeque<EngineCmd>,
) {
    let EngineCmd::Refresh { quiet, force } = cmd else {
        return;
    };
    while let Ok(next) = rx.try_recv() {
        match next {
            EngineCmd::Refresh { quiet: q, force: f } => {
                *quiet = *quiet && q;
                *force = *force || f;
            }
            EngineCmd::Rescan => {
                *quiet = false;
                *force = true;
            }
            other => {
                pending.push_back(other);
                break;
            }
        }
    }
}

fn json_to_u32(v: &Value) -> Option<u32> {
    let f = v.as_f64()?;
    if !f.is_finite() || f < 0.0 || f > f64::from(u32::MAX) {
        return None;
    }
    Some(f.round() as u32)
}

fn sync_wake_monitor(wake_monitor: &Option<WakeMonitor>, engine: &Engine) {
    let Some(wm) = wake_monitor else { return };
    let asleep_keys: Vec<String> = engine
        .tiles
        .iter()
        .filter(|(_, t)| matches!(t, TileState::Asleep { .. }))
        .map(|(k, _)| k.clone())
        .collect();
    wm.set_watching(asleep_keys);
}

fn upsert_device_cache(cache: &mut DeviceCache, ro: &DeviceReadout) {
    if cache.upsert(ro) {
        if let Err(e) = save_cache(cache) {
            crate::logging::log_line(&format!("save device cache: {e}"));
        }
    }
}

fn push_dedup_edits(dst: &mut Vec<(String, Value)>, incoming: Vec<(String, Value)>) {
    for (cid, val) in incoming {
        dst.retain(|(existing, _)| existing != &cid);
        dst.push((cid, val));
    }
}

fn coalesce_adjacent_writes(
    rx: &Receiver<EngineCmd>,
    key: &str,
    confirmed: &mut bool,
    edits: &mut Vec<(String, Value)>,
    pending: &mut VecDeque<EngineCmd>,
) {
    while let Ok(next) = rx.try_recv() {
        match next {
            EngineCmd::Write { key: k, control_id, value, confirmed: c } if k == key => {
                *confirmed = *confirmed || c;
                push_dedup_edits(edits, vec![(control_id, value)]);
            }
            EngineCmd::WriteBatch { key: k, edits: more, confirmed: c } if k == key => {
                *confirmed = *confirmed || c;
                push_dedup_edits(edits, more);
            }
            other => {
                pending.push_back(other);
                break;
            }
        }
    }
}

fn next_idle_timeout(
    pending_verifies: &BTreeMap<String, PendingVerify>,
    sessions: &BTreeMap<String, DeviceSession>,
    engine: &Engine,
) -> Option<Duration> {
    let now = Instant::now();
    let mut earliest: Option<Duration> = None;
    let mut bump = |d: Duration| {
        earliest = Some(match earliest {
            Some(prev) => prev.min(d),
            None => d,
        });
    };
    for pv in pending_verifies.values() {
        bump(pv.due_at.saturating_duration_since(now));
    }
    let any_enrich = sessions
        .iter()
        .any(|(k, s)| s.needs_enrich && matches!(engine.tiles.get(k), Some(TileState::Connected(_))));
    if any_enrich {
        bump(Duration::from_millis(50));
    }
    let any_wireless_connected = sessions.iter().any(|(k, s)| {
        s.transport.is_some()
            && matches!(engine.tiles.get(k), Some(TileState::Connected(r)) if r.is_wireless)
    });
    if any_wireless_connected {
        bump(Duration::from_millis(300));
    }
    earliest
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
        let shared_status: SharedStatus =
            Arc::new((StdMutex::new(StatusSnapshot::default()), Condvar::new()));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<EngineEvent>();
        let shared_status_thread = shared_status.clone();
        let wake_cmd_tx = cmd_tx.clone();
        let handle = std::thread::Builder::new()
            .name("openmouse-core-worker".into())
            .spawn(move || {
                let mut engine = Engine::new();
                let loaded = crate::settings::load_settings();
                engine.last_device_id = loaded.last_device_id;
                engine.low_battery_threshold = loaded.low_battery_threshold;
                engine.focus_switching = loaded.focus_switching;
                engine.battery_saver_polling = loaded.battery_saver_polling;
                engine.battery_saver_threshold = loaded.battery_saver_threshold;
                engine.restores = crate::profiles::load_restores();
                let mut device_cache = if use_real && !suppress_real && mock_readouts.is_empty() {
                    load_cache()
                } else {
                    DeviceCache::default()
                };
                let mut wake_monitor = if use_real && !suppress_real && mock_readouts.is_empty() {
                    let tx = wake_cmd_tx.clone();
                    Some(WakeMonitor::spawn(move |key| {
                        crate::logging::log_line(&format!("wake_monitor: activity detected for {key}"));
                        let _ = tx.send(EngineCmd::DeviceWoke { key });
                    }))
                } else {
                    None
                };
                let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                let mut sessions: BTreeMap<String, DeviceSession> = BTreeMap::new();
                let mut pending_verifies: BTreeMap<String, PendingVerify> = BTreeMap::new();
                let mut pending_wake_writes: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
                publish_status(&shared_status_thread, StatusSnapshot::default());
                let mut pending_cmds: VecDeque<EngineCmd> = VecDeque::new();
                loop {
                    let cmd_opt = match pending_cmds.pop_front() {
                        Some(c) => Some(c),
                        None => match next_idle_timeout(&pending_verifies, &sessions, &engine) {
                            None => match cmd_rx.recv() {
                                Ok(c) => Some(c),
                                Err(_) => break,
                            },
                            Some(timeout) => match cmd_rx.recv_timeout(timeout) {
                                Ok(c) => Some(c),
                                Err(RecvTimeoutError::Timeout) => None,
                                Err(RecvTimeoutError::Disconnected) => break,
                            },
                        },
                    };

                    let Some(mut cmd) = cmd_opt else {
                        let now = Instant::now();
                        let due_keys: Vec<String> = pending_verifies
                            .iter()
                            .filter(|&(_, pv)| pv.due_at <= now)
                            .map(|(k, _)| k.clone())
                            .collect();
                        for dk in due_keys {
                            if let Some(pv) = pending_verifies.remove(&dk) {
                                run_deferred_verify(
                                    &mut engine,
                                    &mut sessions,
                                    &mut device_cache,
                                    &ev_tx,
                                    &shared_status_thread,
                                    &dk,
                                    pv,
                                );
                                sync_wake_monitor(&wake_monitor, &engine);
                            }
                            if let Ok(next) = cmd_rx.try_recv() {
                                pending_cmds.push_back(next);
                                break;
                            }
                        }
                        if !pending_cmds.is_empty() {
                            continue;
                        }

                        let enrich_key = sessions
                            .iter()
                            .find_map(|(k, s)| {
                                (s.needs_enrich
                                    && !pending_verifies.contains_key(k)
                                    && matches!(engine.tiles.get(k), Some(TileState::Connected(_))))
                                .then(|| k.clone())
                            });
                        if let Some(dk) = enrich_key {
                            run_one_enrich_step(
                                &mut engine,
                                &mut sessions,
                                &mut device_cache,
                                &ev_tx,
                                &shared_status_thread,
                                &dk,
                            );
                            sync_wake_monitor(&wake_monitor, &engine);
                            continue;
                        }

                        let passive_keys: Vec<String> = sessions
                            .iter()
                            .filter(|&(k, s)| {
                                s.transport.is_some()
                                    && s.last_passive_poll.elapsed() >= Duration::from_millis(280)
                                    && matches!(engine.tiles.get(k), Some(TileState::Connected(r)) if r.is_wireless)
                            })
                            .map(|(k, _)| k.clone())
                            .collect();
                        for dk in passive_keys {
                            if let (Some(sess), Some(TileState::Connected(base))) =
                                (sessions.get_mut(&dk), engine.tiles.get(&dk).cloned())
                            {
                                sess.last_passive_poll = Instant::now();
                                if let Some(transport) = sess.transport.as_mut() {
                                    match sess.driver.poll_passive(transport, &base) {
                                        Ok(Some(updated)) => {
                                            upsert_device_cache(&mut device_cache, &updated);
                                            engine.tiles.insert(dk.clone(), TileState::Connected(updated));
                                            publish_status(&shared_status_thread, compute_status(&engine, None));
                                            send_snapshot(&engine, &ev_tx);
                                        }
                                        Err(ProtocolError::Disconnected(_)) => {
                                            sessions.remove(&dk);
                                            openmouse_hid::hid_close(&dk);
                                            engine.tiles.insert(dk.clone(), TileState::Disconnected);
                                            send_snapshot(&engine, &ev_tx);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        continue;
                    };

                    if matches!(cmd, EngineCmd::Rescan) {
                        cmd = EngineCmd::Refresh { quiet: false, force: true };
                    }
                    if pending_cmds.is_empty() {
                        coalesce_pending_refresh(&cmd_rx, &mut cmd, &mut pending_cmds);
                    }
                    match cmd {
                        EngineCmd::Rescan => {}
                        EngineCmd::UsbTopologyChanged => {
                            let _ = ev_tx.send(EngineEvent::UsbTopologyChanged);
                        }
                        EngineCmd::SystemResumed => {
                            pending_verifies.clear();
                            for k in sessions.keys() {
                                openmouse_hid::hid_close(k);
                            }
                            sessions.clear();
                            for tile in engine.tiles.values_mut() {
                                if matches!(tile, TileState::Connected(_) | TileState::Asleep { .. }) {
                                    *tile = TileState::Disconnected;
                                }
                            }
                            sync_wake_monitor(&wake_monitor, &engine);
                            send_snapshot(&engine, &ev_tx);
                            pending_cmds.push_front(EngineCmd::Refresh { quiet: false, force: true });
                        }
                        EngineCmd::Shutdown => break,
                        EngineCmd::DeviceWoke { key } => {
                            if !use_real || suppress_real || !mock_readouts.is_empty() {
                                continue;
                            }
                            if !matches!(engine.tiles.get(&key), Some(TileState::Asleep { .. })) {
                                continue;
                            }
                            if probe_single_woken_device(
                                &key,
                                &mut engine,
                                &mut sessions,
                                &mut device_cache,
                            ) {
                                sync_wake_monitor(&wake_monitor, &engine);
                                let orphans = engine.take_orphaned_restores(std::slice::from_ref(&key));
                                for entry in orphans {
                                    let to_restore = filter_restore_values(&engine, &entry);
                                    let (ok, _) = apply_verified_batch(
                                        &mut engine,
                                        &mut sessions,
                                        &mock_readouts,
                                        &entry.device_key,
                                        &to_restore,
                                        None,
                                    );
                                    if ok {
                                        engine.clear_restore(&entry.game, &entry.device_key);
                                        persist_restores(&engine.restores);
                                    }
                                }
                                if let Some(queued) = pending_wake_writes.remove(&key) {
                                    if !queued.is_empty() {
                                        let _ = handle_interactive_batch(
                                            &mut engine,
                                            &mut sessions,
                                            &mock_readouts,
                                            &mut device_cache,
                                            &mut pending_verifies,
                                            &mut pending_wake_writes,
                                            &ev_tx,
                                            &shared_status_thread,
                                            key.clone(),
                                            queued,
                                            true,
                                        );
                                        let _ = ev_tx.send(EngineEvent::Toast(
                                            "Mouse woke \u{2014} applied queued changes".into(),
                                        ));
                                    }
                                }
                                let rule_event = apply_rules(&mut engine, &mut sessions, &mock_readouts);
                                publish_status(&shared_status_thread, compute_status(&engine, rule_event));
                                send_snapshot(&engine, &ev_tx);
                            } else {
                                sync_wake_monitor(&wake_monitor, &engine);
                            }
                        }
                        EngineCmd::ReleaseProfile => {
                            let restored = restore_active_profile(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &ev_tx,
                            );
                            if restored || engine.active_game.is_none() {
                                engine.active_game = None;
                            }
                            let _ = ev_tx.send(EngineEvent::ActiveGameChanged(engine.active_game.clone()));
                            publish_status(
                                &shared_status_thread,
                                compute_status(
                                    &engine,
                                    restored.then(|| "profile_restored".to_string()),
                                ),
                            );
                        }
                        EngineCmd::ActiveGame(game) => {
                            let prev_restored = restore_active_profile(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &ev_tx,
                            );
                            if engine.active_game.is_some() && !prev_restored {
                                crate::logging::log_line(
                                    "ActiveGame: previous profile restore incomplete; keeping restore journal entries",
                                );
                            }
                            let mut event = None;
                            if let Some(g) = &game {
                                let connected_keys: Vec<String> = engine
                                    .tiles
                                    .iter()
                                    .filter_map(|(k, t)| t.readout().map(|_| k.clone()))
                                    .collect();
                                for dk in connected_keys {
                                    finish_enrichment_for(
                                        &mut engine,
                                        &mut sessions,
                                        &mut device_cache,
                                        &dk,
                                    );
                                    if !engine.profiles.try_begin_apply(g, &dk) {
                                        continue;
                                    }
                                    let apply_res = if let Some(profile) = engine.begin_game(g, &dk) {
                                        persist_restores(&engine.restores);
                                        let baseline_vals = engine
                                            .restores
                                            .get(g, &dk)
                                            .map(|e| e.baseline.values.clone());
                                        let (ok, rolled_back) = apply_verified_batch(
                                            &mut engine,
                                            &mut sessions,
                                            &mock_readouts,
                                            &dk,
                                            &profile.values,
                                            baseline_vals.as_ref(),
                                        );
                                        if ok {
                                            if let Some(hz) = profile
                                                .values
                                                .get("polling_rate")
                                                .and_then(json_to_u32)
                                            {
                                                let layers =
                                                    engine.polling_layers.entry(dk.clone()).or_default();
                                                layers.game_target = Some(hz);
                                                layers.mark_applied(hz);
                                            }
                                            true
                                        } else {
                                            if rolled_back {
                                                engine.clear_restore(g, &dk);
                                                persist_restores(&engine.restores);
                                            }
                                            false
                                        }
                                    } else {
                                        false
                                    };
                                    engine.profiles.end_apply(g, &dk);
                                    if apply_res {
                                        event = Some("profile_applied".to_string());
                                        send_snapshot(&engine, &ev_tx);
                                    }
                                }
                            }
                            engine.active_game = game.clone();
                            let _ = ev_tx.send(EngineEvent::ActiveGameChanged(game));
                            publish_status(&shared_status_thread, compute_status(&engine, event));
                        }
                        EngineCmd::FocusActive(active) => {
                            engine.focus_active = active;
                            if engine.focus_switching {
                                let event = apply_rules(&mut engine, &mut sessions, &mock_readouts);
                                publish_status(&shared_status_thread, compute_status(&engine, event));
                                send_snapshot(&engine, &ev_tx);
                            }
                        }
                        EngineCmd::ShutdownAndRestore(done_tx) => {
                            wake_monitor = None;
                            pending_verifies.clear();
                            openmouse_protocol::set_pacing_cancelled(false);
                            let _ = restore_active_profile(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &ev_tx,
                            );
                            engine.active_game = None;
                            for k in sessions.keys() {
                                openmouse_hid::hid_close(k);
                            }
                            sessions.clear();
                            crate::logging::flush_global();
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
                            if overridden {
                                engine.profiles.mark_override(&game, &device_key);
                            } else {
                                engine.profiles.clear_override(&game, &device_key);
                            }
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
                            if force {
                                pending_verifies.clear();
                            }
                            let res = collect_readouts(
                                &mock_readouts,
                                suppress_real,
                                use_real,
                                &mut sessions,
                                &engine.tiles,
                                &mut device_cache,
                                force,
                            );
                            let keys: Vec<String> = res
                                .readouts
                                .iter()
                                .map(|r| r.key.as_str().to_string())
                                .collect();
                            if engine.profiles.adopt_all_legacy(&res.readouts) {
                                persist_profiles(&engine.profiles);
                            }
                            engine.apply_collect(res, quiet);
                            sync_wake_monitor(&wake_monitor, &engine);
                            let orphans = engine.take_orphaned_restores(&keys);
                            for entry in orphans {
                                let to_restore = filter_restore_values(&engine, &entry);
                                let (ok, _) = apply_verified_batch(
                                    &mut engine,
                                    &mut sessions,
                                    &mock_readouts,
                                    &entry.device_key,
                                    &to_restore,
                                    None,
                                );
                                if ok {
                                    engine.clear_restore(&entry.game, &entry.device_key);
                                    persist_restores(&engine.restores);
                                }
                            }
                            let rule_event = apply_rules(&mut engine, &mut sessions, &mock_readouts);
                            publish_status(&shared_status_thread, compute_status(&engine, rule_event));
                            send_snapshot(&engine, &ev_tx);
                            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
                        }
                        EngineCmd::Write { key, control_id, value, mut confirmed } => {
                            let mut edits = vec![(control_id, value)];
                            if pending_cmds.is_empty() {
                                coalesce_adjacent_writes(
                                    &cmd_rx,
                                    &key,
                                    &mut confirmed,
                                    &mut edits,
                                    &mut pending_cmds,
                                );
                            }
                            let _ = handle_interactive_batch(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &mut device_cache,
                                &mut pending_verifies,
                                &mut pending_wake_writes,
                                &ev_tx,
                                &shared_status_thread,
                                key,
                                edits,
                                confirmed,
                            );
                            sync_wake_monitor(&wake_monitor, &engine);
                        }
                        EngineCmd::WriteBatch { key, mut edits, mut confirmed } => {
                            if pending_cmds.is_empty() {
                                coalesce_adjacent_writes(
                                    &cmd_rx,
                                    &key,
                                    &mut confirmed,
                                    &mut edits,
                                    &mut pending_cmds,
                                );
                            }
                            let _ = handle_interactive_batch(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &mut device_cache,
                                &mut pending_verifies,
                                &mut pending_wake_writes,
                                &ev_tx,
                                &shared_status_thread,
                                key,
                                edits,
                                confirmed,
                            );
                            sync_wake_monitor(&wake_monitor, &engine);
                        }
                        EngineCmd::WriteSync { key, control_id, value, confirmed, reply } => {
                            pending_verifies.remove(&key);
                            let outcome = handle_write_cmd(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &ev_tx,
                                &shared_status_thread,
                                key.clone(),
                                control_id,
                                value,
                                confirmed,
                            );
                            if let Some(TileState::Connected(ro)) = engine.tiles.get(&key) {
                                upsert_device_cache(&mut device_cache, ro);
                            }
                            sync_wake_monitor(&wake_monitor, &engine);
                            let _ = reply.send(outcome);
                        }
                        EngineCmd::WriteBatchSync { key, edits, confirmed, reply } => {
                            pending_verifies.remove(&key);
                            let outcome = handle_sync_batch_cmd(
                                &mut engine,
                                &mut sessions,
                                &mock_readouts,
                                &mut device_cache,
                                &ev_tx,
                                &shared_status_thread,
                                key,
                                edits,
                                confirmed,
                            );
                            sync_wake_monitor(&wake_monitor, &engine);
                            let _ = reply.send(outcome);
                        }
                    }
                }
                drop(wake_monitor);
                for k in sessions.keys() {
                    openmouse_hid::hid_close(k);
                }
                sessions.clear();
                crate::logging::flush_global();
            })
            .expect("spawn openmouse-core-worker");
        Self {
            cmd_tx,
            event_rx: std::sync::Arc::new(std::sync::Mutex::new(ev_rx)),
            status: shared_status,
            handle: Some(handle),
        }
    }

    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
        if let Some(h) = self.handle.take() {
            if std::thread::current().id() != h.thread().id() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for DeviceWorker {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
        if let Some(h) = self.handle.take() {
            if std::thread::current().id() != h.thread().id() {
                let _ = h.join();
            }
        }
    }
}

fn persist_profiles(profiles: &Profiles) {
    if let Err(e) = crate::profiles::save_store(&profiles.store) {
        crate::logging::log_line(&format!("save profiles: {e}"));
    }
}

fn send_snapshot(engine: &Engine, ev_tx: &Sender<EngineEvent>) {
    let _ = ev_tx.send(EngineEvent::Snapshot {
        tiles: engine.snapshot(),
        selected: engine.selected_key.clone(),
    });
}

fn fresh_driver_for(vid: u16, pid: u16, product: &str) -> Option<Box<dyn DeviceDriver>> {
    use openmouse_protocol::drivers::{
        generic::GenericMouseDriver,
        keyboard::{MchoseKeyboardDriver, WuqueKeyboardDriver},
        logitech::LogitechDriver,
        razer::RazerDriver,
        via::ViaKeyboardDriver,
    };
    let mut candidates: Vec<(u32, Box<dyn DeviceDriver>)> = vec![
        (
            openmouse_protocol::engines::compx::CompxEngine::default()
                .score(vid, pid, product)
                .unwrap_or(0),
            Box::new(openmouse_protocol::engines::compx::CompxEngine::default())
                as Box<dyn DeviceDriver>,
        ),
        (
            LogitechDriver::for_pid(pid).score(vid, pid, product).unwrap_or(0),
            Box::new(LogitechDriver::for_pid(pid)) as Box<dyn DeviceDriver>,
        ),
        (
            RazerDriver::default().score(vid, pid, product).unwrap_or(0),
            Box::new(RazerDriver::default()),
        ),
        (
            ViaKeyboardDriver.score(vid, pid, product).unwrap_or(0),
            Box::new(ViaKeyboardDriver),
        ),
        (
            MchoseKeyboardDriver.score(vid, pid, product).unwrap_or(0),
            Box::new(MchoseKeyboardDriver),
        ),
        (
            WuqueKeyboardDriver.score(vid, pid, product).unwrap_or(0),
            Box::new(WuqueKeyboardDriver),
        ),
        (
            GenericMouseDriver.score(vid, pid, product).unwrap_or(0),
            Box::new(GenericMouseDriver),
        ),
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
    device_cache: &mut DeviceCache,
    force: bool,
) -> CollectResult {
    let mut res = CollectResult::default();
    if !mock_readouts.is_empty() || suppress_real {
        for r in mock_readouts {
            res.enumerated_keys.insert(r.key.as_str().to_string());
            res.readouts.push(r.clone());
        }
        return res;
    }
    if !use_real {
        return res;
    }
    let mut by_key: BTreeMap<(u16, u16), Vec<openmouse_hid::DeviceInfo>> = BTreeMap::new();
    for d in openmouse_hid::enumerate_devices() {
        by_key.entry((d.vid, d.pid)).or_default().push(d);
    }
    for ((vid, pid), infos) in by_key {
        let key = DeviceKey::from_vid_pid(vid, pid).as_str().to_string();
        let paths: Vec<String> = infos.iter().map(|i| i.path.clone()).collect();
        let Some(info) = infos.first() else {
            continue;
        };
        let product = info.product.clone().unwrap_or_default();
        let Some(mut driver) = fresh_driver_for(vid, pid, &product) else {
            continue;
        };

        if !driver.requires_hid_open() {
            let is_mouse_hid = infos.iter().any(|i| i.usage_page == 0x01 && i.usage == 0x02);
            if !is_mouse_hid {
                continue;
            }
            res.enumerated_keys.insert(key.clone());
            let mut noop = NoopTransport;
            if let Ok(readout) = driver.connect_and_read(&mut noop, info) {
                res.readouts.push(readout);
            }
            continue;
        }

        res.enumerated_keys.insert(key.clone());

        if !force {
            if let Some(TileState::Connected(cached)) = tiles.get(&key) {
                if let Some(sess) = sessions.get(&key) {
                    let valid = sess
                        .transport
                        .as_ref()
                        .map(|t| !t.is_invalidated() && t.0.generation() == sess.generation)
                        .unwrap_or(false);
                    if valid && same_paths(&sess.paths, &paths) {
                        res.readouts.push(cached.clone());
                        continue;
                    }
                }
            }
        }

        if let Some(existing) = sessions.get(&key) {
            let stale_handle = existing
                .transport
                .as_ref()
                .map(|t| t.is_invalidated() || t.0.generation() != existing.generation)
                .unwrap_or(true);
            if stale_handle || !same_paths(&existing.paths, &paths) {
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
            }
        }

        let group = match openmouse_hid::hid_open_with_filter(vid, pid, InterfaceFilter::Auto) {
            Ok(g) => g,
            Err(HidError::PermissionDenied(msg)) => {
                crate::logging::log_line(&format!("hid_open {key}: permission denied: {msg}"));
                res.permission_denied.push((key, msg));
                continue;
            }
            Err(HidError::Disconnected(msg)) => {
                crate::logging::log_line(&format!("hid_open {key}: disconnected: {msg}"));
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
                res.disconnected.push(key);
                continue;
            }
            Err(e) => {
                crate::logging::log_line(&format!("hid_open {key}: {e}"));
                res.failed.push((key, e.to_string()));
                continue;
            }
        };
        let generation = group.generation();
        let mut transport = GroupTransport(group);
        match driver.connect_fast(&mut transport, info) {
            Ok((mut readout, needs_enrich)) => {
                let rkey = readout.key.as_str().to_string();
                if let Some(cached) = device_cache.get(&rkey).cloned() {
                    merge_cached_controls(&mut readout, &cached);
                }
                upsert_device_cache(device_cache, &readout);
                sessions.insert(
                    rkey,
                    DeviceSession {
                        driver,
                        transport: Some(transport),
                        paths,
                        generation,
                        needs_enrich,
                        last_passive_poll: Instant::now(),
                    },
                );
                res.readouts.push(readout);
            }
            Err(ProtocolError::Asleep(msg)) => {
                crate::logging::log_line(&format!("connect_fast {key}: asleep: {msg}"));
                if let Some(cached) = device_cache.get(&key).cloned() {
                    res.cached_asleep.insert(key.clone(), cached);
                }
                sessions.insert(
                    key.clone(),
                    DeviceSession {
                        driver,
                        transport: Some(transport),
                        paths,
                        generation,
                        needs_enrich: false,
                        last_passive_poll: Instant::now(),
                    },
                );
                res.asleep.push((key, msg));
            }
            Err(ProtocolError::PermissionDenied(msg)) => {
                crate::logging::log_line(&format!("connect_fast {key}: permission denied: {msg}"));
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
                res.permission_denied.push((key, msg));
            }
            Err(ProtocolError::Disconnected(msg)) => {
                crate::logging::log_line(&format!("connect_fast {key}: disconnected: {msg}"));
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
                res.disconnected.push(key);
            }
            Err(e) => {
                crate::logging::log_line(&format!("connect_fast {key}: {e}"));
                res.failed.push((key, e.to_string()));
            }
        }
    }

    let stale: Vec<String> = sessions
        .keys()
        .filter(|k| !res.enumerated_keys.contains(*k))
        .cloned()
        .collect();
    for k in stale {
        sessions.remove(&k);
        if let Some(vp) = DeviceKey::parse(&k) {
            let shared = sessions.keys().any(|other| DeviceKey::parse(other) == Some(vp));
            if !shared {
                openmouse_hid::hid_close(&k);
            }
        }
    }
    res
}

fn probe_single_woken_device(
    key: &str,
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    device_cache: &mut DeviceCache,
) -> bool {
    let Some((vid, pid)) = DeviceKey::parse(key) else {
        return false;
    };
    let infos: Vec<openmouse_hid::DeviceInfo> = openmouse_hid::enumerate_devices()
        .into_iter()
        .filter(|d| d.vid == vid && d.pid == pid)
        .collect();
    let Some(info) = infos.first() else {
        sessions.remove(key);
        openmouse_hid::hid_close(key);
        engine.tiles.remove(key);
        return false;
    };
    let paths: Vec<String> = infos.iter().map(|i| i.path.clone()).collect();

    let has_valid_sess = sessions.get(key).map(|s| {
        s.transport
            .as_ref()
            .map(|t| !t.is_invalidated() && t.0.generation() == s.generation)
            .unwrap_or(false)
            && same_paths(&s.paths, &paths)
    }).unwrap_or(false);

    if !has_valid_sess {
        sessions.remove(key);
        openmouse_hid::hid_close(key);
        let product = info.product.clone().unwrap_or_default();
        let Some(driver) = fresh_driver_for(vid, pid, &product) else {
            return false;
        };
        let Ok(group) = openmouse_hid::hid_open_with_filter(vid, pid, InterfaceFilter::Auto) else {
            return false;
        };
        let generation = group.generation();
        sessions.insert(
            key.to_string(),
            DeviceSession {
                driver,
                transport: Some(GroupTransport(group)),
                paths,
                generation,
                needs_enrich: false,
                last_passive_poll: Instant::now(),
            },
        );
    }

    let Some(sess) = sessions.get_mut(key) else {
        return false;
    };
    let Some(transport) = sess.transport.as_mut() else {
        return false;
    };
    sess.driver.invalidate_cache();
    match sess.driver.connect_fast(transport, info) {
        Ok((mut readout, needs_enrich)) => {
            if let Some(cached) = device_cache.get(key).cloned() {
                merge_cached_controls(&mut readout, &cached);
            }
            upsert_device_cache(device_cache, &readout);
            sess.needs_enrich = needs_enrich;
            sess.last_passive_poll = Instant::now();
            engine.tiles.insert(key.to_string(), TileState::Connected(readout));
            engine.ensure_selection();
            true
        }
        Err(ProtocolError::Disconnected(_)) => {
            sessions.remove(key);
            openmouse_hid::hid_close(key);
            engine.tiles.insert(key.to_string(), TileState::Disconnected);
            false
        }
        Err(_) => false,
    }
}

fn run_one_enrich_step(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    device_cache: &mut DeviceCache,
    ev_tx: &Sender<EngineEvent>,
    shared_status: &SharedStatus,
    key: &str,
) {
    let Some(TileState::Connected(base)) = engine.tiles.get(key).cloned() else {
        if let Some(sess) = sessions.get_mut(key) {
            sess.needs_enrich = false;
        }
        return;
    };
    let Some(sess) = sessions.get_mut(key) else {
        return;
    };
    let Some(transport) = sess.transport.as_mut() else {
        sess.needs_enrich = false;
        return;
    };
    match sess.driver.enrich_step(transport, &base) {
        Ok((updated, more)) => {
            sess.needs_enrich = more;
            sess.last_passive_poll = Instant::now();
            upsert_device_cache(device_cache, &updated);
            engine.tiles.insert(key.to_string(), TileState::Connected(updated));
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
        }
        Err(ProtocolError::Asleep(msg)) => {
            sess.needs_enrich = false;
            engine.tiles.insert(
                key.to_string(),
                TileState::Asleep { last: Some(Box::new(base)), message: msg },
            );
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
        }
        Err(ProtocolError::Disconnected(_)) => {
            sessions.remove(key);
            openmouse_hid::hid_close(key);
            engine.tiles.insert(key.to_string(), TileState::Disconnected);
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
        }
        Err(_) => {
            sess.needs_enrich = false;
        }
    }
}

fn finish_enrichment_for(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    device_cache: &mut DeviceCache,
    key: &str,
) {
    for _ in 0..4 {
        let needs = sessions.get(key).map(|s| s.needs_enrich).unwrap_or(false);
        if !needs {
            break;
        }
        let Some(TileState::Connected(base)) = engine.tiles.get(key).cloned() else {
            break;
        };
        let Some(sess) = sessions.get_mut(key) else {
            break;
        };
        let Some(transport) = sess.transport.as_mut() else {
            sess.needs_enrich = false;
            break;
        };
        match sess.driver.enrich_step(transport, &base) {
            Ok((updated, more)) => {
                sess.needs_enrich = more;
                upsert_device_cache(device_cache, &updated);
                engine.tiles.insert(key.to_string(), TileState::Connected(updated));
            }
            Err(_) => {
                sess.needs_enrich = false;
                break;
            }
        }
    }
}

fn current_control_value(ro: &DeviceReadout, control_id: &str) -> Option<Value> {
    if control_id == "dpi_active" {
        let spec = ro.control("dpi")?;
        if let ControlKind::DpiStages { active, .. } = &spec.kind {
            return Some(json!(*active));
        }
        return None;
    }
    if let Some(idx_str) = control_id.strip_prefix("dpi_stage.") {
        let idx: usize = idx_str.parse().ok()?;
        let spec = ro.control("dpi")?;
        if let ControlKind::DpiStages { stages, .. } = &spec.kind {
            return stages.get(idx).map(|s| json!(s.dpi));
        }
        return None;
    }
    ro.value(control_id).cloned()
}

fn snapshot_values(ro: &DeviceReadout, keys: &BTreeMap<String, Value>) -> Option<GameProfile> {
    let mut values = BTreeMap::new();
    for k in keys.keys() {
        let cur = current_control_value(ro, k)?;
        values.insert(k.clone(), cur);
    }
    Some(GameProfile {
        values,
        auto_apply: false,
    })
}

fn values_equal(a: &Value, b: &Value) -> bool {
    if let (Some(fa), Some(fb)) = (a.as_f64(), b.as_f64()) {
        (fa - fb).abs() < 0.005
    } else {
        a == b
    }
}

/// Re-read current tile values before restoring: leave any control untouched
/// if its current value no longer matches what the profile originally applied.
fn filter_restore_values(engine: &Engine, entry: &RestoreEntry) -> BTreeMap<String, Value> {
    if entry.intended.is_empty() {
        return entry.baseline.values.clone();
    }
    let Some(ro) = engine.tiles.get(&entry.device_key).and_then(|t| t.readout()) else {
        return entry.baseline.values.clone();
    };
    let mut out = BTreeMap::new();
    for (cid, base_val) in &entry.baseline.values {
        if let Some(intended_val) = entry.intended.get(cid) {
            if let Some(cur_val) = current_control_value(ro, cid) {
                if !values_equal(&cur_val, intended_val) {
                    // Externally changed since profile applied — leave it alone.
                    continue;
                }
            }
        }
        out.insert(cid.clone(), base_val.clone());
    }
    out
}

fn persist_restores(restores: &Restores) {
    if let Err(e) = crate::profiles::save_restores(restores) {
        crate::logging::log_line(&format!("save restores: {e}"));
    }
}

fn apply_mock_edit(updated: &mut DeviceReadout, control_id: &str, value: &Value) {
    if control_id == "dpi_active" {
        if let Some(idx) = json_to_u32(value).map(|v| v as usize) {
            if let Some(c) = updated.controls.iter_mut().find(|c| c.id == "dpi") {
                if let ControlKind::DpiStages { stages, active, .. } = &mut c.kind {
                    if idx < stages.len() {
                        *active = idx;
                        let active_dpi = json!(stages[idx].dpi);
                        c.current = active_dpi.clone();
                        updated.values.insert("dpi".into(), active_dpi);
                    }
                }
            }
        }
    } else if let Some(idx_str) = control_id.strip_prefix("dpi_stage.") {
        if let (Ok(idx), Some(dpi)) = (idx_str.parse::<usize>(), json_to_u32(value)) {
            if let Some(c) = updated.controls.iter_mut().find(|c| c.id == "dpi") {
                if let ControlKind::DpiStages { stages, active, .. } = &mut c.kind {
                    if let Some(st) = stages.get_mut(idx) {
                        st.dpi = dpi;
                        if idx == *active {
                            let active_dpi = json!(dpi);
                            c.current = active_dpi.clone();
                            updated.values.insert("dpi".into(), active_dpi);
                        }
                    }
                }
            }
        }
    } else {
        if let Some(v) = updated.values.get_mut(control_id) {
            *v = value.clone();
        }
        if let Some(c) = updated.controls.iter_mut().find(|c| c.id == control_id) {
            c.current = value.clone();
        }
    }
    updated.written.insert(control_id.to_string(), value.clone());
}

/// Outcome of the post-write read-back: a failed re-read is a verification failure
/// (`UnverifiedReadback`), never a silent success.
#[cfg(test)]
fn check_readback(
    result: Result<DeviceReadout, ProtocolError>,
    control_id: &str,
    value: &Value,
) -> Result<DeviceReadout, String> {
    let readback = result
        .map_err(|e| format!("UnverifiedReadback: read-back verification failed: {e}"))?;
    if is_mismatch(&readback, control_id, value) {
        return Err("read-back mismatch".into());
    }
    Ok(readback)
}

/// Single unified verified write executor used by interactive writes, game profiles,
/// polling rules, orphan recovery, and profile restoration.
fn execute_single_verified_write(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    key: &str,
    control_id: &str,
    value: &Value,
    check_safety: bool,
) -> Result<DeviceReadout, String> {
    let base_ro = match engine.tiles.get(key) {
        Some(TileState::Connected(r)) => r.clone(),
        Some(TileState::Asleep { message, .. }) => {
            return Err(format!("device asleep: {message}"));
        }
        Some(TileState::PermissionDenied(msg)) => {
            return Err(format!("permission denied: {msg}"));
        }
        Some(TileState::Disconnected) => return Err("device disconnected".into()),
        _ => {
            // Allow mock-only tests where tile wasn't refreshed yet only if mock fixture matches.
            if let Some(m) = mock_readouts.iter().find(|r| r.key.as_str() == key) {
                m.clone()
            } else {
                return Err("device not connected".into());
            }
        }
    };

    let allow_unverified = std::env::var("OPENMOUSE_ALLOW_UNVERIFIED").as_deref() == Ok("1");
    if !base_ro.values_verified && !allow_unverified {
        return Err(
            "UnverifiedDevice: writes disabled until device values are verified (override OPENMOUSE_ALLOW_UNVERIFIED=1)"
                .into(),
        );
    }

    if check_safety {
        let current = current_control_value(&base_ro, control_id).unwrap_or(Value::Null);
        if let Some(warning) = write_safety::warning(control_id, value, &current, &base_ro.brand) {
            return Err(format!("safety guard blocked automated write: {warning}"));
        }
    }

    if mock_readouts.iter().any(|r| r.key.as_str() == key) {
        let mut updated = base_ro;
        apply_mock_edit(&mut updated, control_id, value);
        engine
            .tiles
            .insert(key.to_string(), TileState::Connected(updated.clone()));
        return Ok(updated);
    }

    let Some(session) = sessions.get_mut(key) else {
        return Err("device not connected".into());
    };
    let Some(transport) = session.transport.as_mut() else {
        return Err("no transport".into());
    };
    if transport.is_invalidated() {
        sessions.remove(key);
        openmouse_hid::hid_close(key);
        engine.tiles.insert(key.to_string(), TileState::Disconnected);
        return Err("device handle invalidated".into());
    }

    let mut write_err: Option<ProtocolError> = None;
    for _ in 0..=crate::write_queue::BUSY_RETRY_COUNT {
        match session.driver.write_control(transport, control_id, value) {
            Ok(()) => {
                write_err = None;
                break;
            }
            Err(e) if is_busy_retryable(&e) => {
                write_err = Some(e);
                std::thread::sleep(Duration::from_millis(crate::write_queue::BUSY_RETRY_MS));
            }
            Err(e) => {
                write_err = Some(e);
                break;
            }
        }
    }
    if let Some(err) = write_err {
        let msg = err.to_string();
        match err {
            ProtocolError::Disconnected(_) => {
                sessions.remove(key);
                openmouse_hid::hid_close(key);
                engine.tiles.insert(key.to_string(), TileState::Disconnected);
            }
            ProtocolError::Asleep(m) => {
                engine.tiles.insert(
                    key.to_string(),
                    TileState::Asleep {
                        last: Some(Box::new(base_ro)),
                        message: m,
                    },
                );
            }
            ProtocolError::PermissionDenied(m) => {
                sessions.remove(key);
                openmouse_hid::hid_close(key);
                engine
                    .tiles
                    .insert(key.to_string(), TileState::PermissionDenied(m));
            }
            _ => {}
        }
        return Err(msg);
    }

    let settle = session.driver.post_write_settle_ms();
    if settle > 0 {
        std::thread::sleep(Duration::from_millis(settle));
    }
    let readback_result = session
        .driver
        .read_control_back(transport, control_id, &base_ro);
    match readback_result {
        Ok(readback) => {
            // Always update tile state to actual hardware readout BEFORE checking mismatch,
            // so UI reflects true hardware state even when rounding or rejection occurred.
            engine
                .tiles
                .insert(key.to_string(), TileState::Connected(readback.clone()));
            if is_mismatch(&readback, control_id, value) {
                return Err("read-back mismatch".into());
            }
            Ok(readback)
        }
        Err(e) => {
            if matches!(e, ProtocolError::Disconnected(_)) {
                sessions.remove(key);
                openmouse_hid::hid_close(key);
                engine.tiles.insert(key.to_string(), TileState::Disconnected);
            } else if let ProtocolError::Asleep(ref m) = e {
                engine.tiles.insert(
                    key.to_string(),
                    TileState::Asleep {
                        last: Some(Box::new(base_ro)),
                        message: m.clone(),
                    },
                );
            }
            Err(format!("UnverifiedReadback: read-back verification failed: {e}"))
        }
    }
}

fn project_edits_onto_readout(ro: &mut DeviceReadout, edits: &[(String, Value)]) {
    for (cid, val) in edits {
        apply_mock_edit(ro, cid, val);
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_interactive_batch(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    device_cache: &mut DeviceCache,
    pending_verifies: &mut BTreeMap<String, PendingVerify>,
    pending_wake_writes: &mut BTreeMap<String, Vec<(String, Value)>>,
    ev_tx: &Sender<EngineEvent>,
    shared_status: &SharedStatus,
    key: String,
    edits: Vec<(String, Value)>,
    confirmed: bool,
) -> WriteOutcome {
    if edits.is_empty() {
        return WriteOutcome { ok: true, status: "written".into(), message: "empty".into() };
    }
    // 1. Active game override redirects edits to the profile.
    if let Some(game) = engine.override_game_for(&key) {
        if let Some(mut prof) = engine.profiles.get(&game, &key).cloned() {
            for (cid, val) in edits {
                prof.values.insert(cid, val);
            }
            engine.profiles.set(&game, &key, prof);
            persist_profiles(&engine.profiles);
            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
            send_snapshot(engine, ev_tx);
            return WriteOutcome {
                ok: true,
                status: "rerouted".into(),
                message: "saved to active profile".into(),
            };
        }
    }
    // 2. Safety pre-flight across the whole batch.
    if !confirmed {
        for (cid, val) in &edits {
            if let Some(w) = engine.pending_warning(&key, cid, val) {
                let msg = w.message.clone();
                let _ = ev_tx.send(EngineEvent::Warning(w));
                return WriteOutcome { ok: false, status: "warning_required".into(), message: msg };
            }
        }
    }
    // 3. If the mouse is currently sleeping, queue edits to apply automatically on wake!
    if let Some(TileState::Asleep { last, message }) = engine.tiles.get(&key).cloned() {
        let entry = pending_wake_writes.entry(key.clone()).or_default();
        push_dedup_edits(entry, edits.clone());
        let updated_last = last.map(|mut ro| {
            project_edits_onto_readout(&mut ro, &edits);
            ro
        });
        engine.tiles.insert(
            key.clone(),
            TileState::Asleep { last: updated_last, message },
        );
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished {
                key: key.clone(),
                control_id: cid.clone(),
                ok: true,
                message: "queued for wake".into(),
            });
        }
        let _ = ev_tx.send(EngineEvent::Toast(
            "Mouse sleeping \u{2014} change queued and will apply automatically on wake".into(),
        ));
        send_snapshot(engine, ev_tx);
        return WriteOutcome {
            ok: true,
            status: "queued_for_wake".into(),
            message: "queued for wake".into(),
        };
    }

    // 4. Mock device fast path.
    if mock_readouts.iter().any(|r| r.key.as_str() == key) {
        let mut updated = match engine.tiles.get(&key).and_then(|t| t.readout()).cloned() {
            Some(r) => r,
            None => mock_readouts.iter().find(|r| r.key.as_str() == key).cloned().unwrap(),
        };
        project_edits_onto_readout(&mut updated, &edits);
        for (cid, val) in &edits {
            if cid == "polling_rate" {
                if let Some(hz) = json_to_u32(val) {
                    let layers = engine.polling_layers.entry(key.clone()).or_default();
                    layers.user_set(hz);
                    layers.mark_applied(hz);
                }
            }
            let _ = ev_tx.send(EngineEvent::WriteFinished {
                key: key.clone(),
                control_id: cid.clone(),
                ok: true,
                message: "written".into(),
            });
        }
        engine.tiles.insert(key.clone(), TileState::Connected(updated));
        publish_status(shared_status, compute_status(engine, None));
        send_snapshot(engine, ev_tx);
        return WriteOutcome { ok: true, status: "written".into(), message: "written".into() };
    }

    // 5. Real hardware: write immediately (batched!), emit optimistic Snapshot, defer verification!
    let base_ro = match engine.tiles.get(&key) {
        Some(TileState::Connected(r)) => r.clone(),
        Some(TileState::PermissionDenied(m)) => {
            let msg = format!("permission denied: {m}");
            for (cid, _) in &edits {
                let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
            }
            return WriteOutcome { ok: false, status: "failed".into(), message: msg };
        }
        _ => {
            let msg = "device not connected".to_string();
            for (cid, _) in &edits {
                let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
            }
            return WriteOutcome { ok: false, status: "failed".into(), message: msg };
        }
    };

    let allow_unverified = std::env::var("OPENMOUSE_ALLOW_UNVERIFIED").as_deref() == Ok("1");
    if !base_ro.values_verified && !allow_unverified {
        let msg = "UnverifiedDevice: writes disabled until device values are verified (override OPENMOUSE_ALLOW_UNVERIFIED=1)".to_string();
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
        }
        return WriteOutcome { ok: false, status: "failed".into(), message: msg };
    }

    let Some(session) = sessions.get_mut(&key) else {
        let msg = "device not connected".to_string();
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
        }
        return WriteOutcome { ok: false, status: "failed".into(), message: msg };
    };
    let Some(transport) = session.transport.as_mut() else {
        let msg = "no transport".to_string();
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
        }
        return WriteOutcome { ok: false, status: "failed".into(), message: msg };
    };
    if transport.is_invalidated() {
        sessions.remove(&key);
        openmouse_hid::hid_close(&key);
        engine.tiles.insert(key.clone(), TileState::Disconnected);
        send_snapshot(engine, ev_tx);
        let msg = "device handle invalidated".to_string();
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished { key: key.clone(), control_id: cid.clone(), ok: false, message: msg.clone() });
        }
        return WriteOutcome { ok: false, status: "failed".into(), message: msg };
    }

    let mut write_err: Option<ProtocolError> = None;
    for _ in 0..=crate::write_queue::BUSY_RETRY_COUNT {
        match session.driver.write_batch(transport, &edits) {
            Ok(()) => {
                write_err = None;
                break;
            }
            Err(e) if is_busy_retryable(&e) => {
                write_err = Some(e);
                std::thread::sleep(Duration::from_millis(crate::write_queue::BUSY_RETRY_MS));
            }
            Err(e) => {
                write_err = Some(e);
                break;
            }
        }
    }

    if let Some(err) = write_err {
        let raw = err.to_string();
        let friendly = crate::write_safety::problem(&raw);
        match err {
            ProtocolError::Disconnected(_) => {
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
                engine.tiles.insert(key.clone(), TileState::Disconnected);
            }
            ProtocolError::Asleep(m) => {
                // Mouse fell asleep right as the user clicked: queue it automatically for wake!
                let entry = pending_wake_writes.entry(key.clone()).or_default();
                push_dedup_edits(entry, edits.clone());
                let mut preview = base_ro.clone();
                project_edits_onto_readout(&mut preview, &edits);
                engine.tiles.insert(
                    key.clone(),
                    TileState::Asleep { last: Some(Box::new(preview)), message: m },
                );
                let _ = ev_tx.send(EngineEvent::Toast(
                    "Mouse sleeping \u{2014} change queued and will apply automatically on wake".into(),
                ));
                for (cid, _) in &edits {
                    let _ = ev_tx.send(EngineEvent::WriteFinished {
                        key: key.clone(),
                        control_id: cid.clone(),
                        ok: true,
                        message: "queued for wake".into(),
                    });
                }
                publish_status(shared_status, compute_status(engine, None));
                send_snapshot(engine, ev_tx);
                return WriteOutcome { ok: true, status: "queued_for_wake".into(), message: "queued for wake".into() };
            }
            ProtocolError::PermissionDenied(m) => {
                sessions.remove(&key);
                openmouse_hid::hid_close(&key);
                engine.tiles.insert(key.clone(), TileState::PermissionDenied(m));
            }
            _ => {}
        }
        for (cid, _) in &edits {
            let _ = ev_tx.send(EngineEvent::WriteFinished {
                key: key.clone(),
                control_id: cid.clone(),
                ok: false,
                message: friendly.clone(),
            });
        }
        publish_status(shared_status, compute_status(engine, None));
        send_snapshot(engine, ev_tx);
        return WriteOutcome { ok: false, status: "failed".into(), message: friendly };
    }

    // Hardware write succeeded immediately! Project optimistic readout + emit Snapshot RIGHT NOW (~15 ms on desk!),
    // and schedule coalesced deferred verification so rapid DPI clicks stay 100% responsive.
    let settle_ms = session.driver.post_write_settle_ms();
    let verify_delay_ms = if base_ro.is_wireless { 1000 } else { settle_ms.max(80) };

    let mut projected = base_ro.clone();
    project_edits_onto_readout(&mut projected, &edits);
    for (cid, val) in &edits {
        if cid == "polling_rate" {
            if let Some(hz) = json_to_u32(val) {
                let layers = engine.polling_layers.entry(key.clone()).or_default();
                layers.user_set(hz);
                layers.mark_applied(hz);
            }
        }
    }
    upsert_device_cache(device_cache, &projected);
    engine.tiles.insert(key.clone(), TileState::Connected(projected));
    publish_status(shared_status, compute_status(engine, None));
    send_snapshot(engine, ev_tx);

    let prev = pending_verifies.remove(&key);
    let (mut merged_edits, orig_base) = match prev {
        Some(p) => (p.edits, p.base_before),
        None => (Vec::new(), base_ro),
    };
    push_dedup_edits(&mut merged_edits, edits);
    pending_verifies.insert(
        key,
        PendingVerify {
            edits: merged_edits,
            base_before: orig_base,
            due_at: Instant::now() + Duration::from_millis(verify_delay_ms),
        },
    );
    WriteOutcome { ok: true, status: "written".into(), message: "written".into() }
}

fn run_deferred_verify(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    device_cache: &mut DeviceCache,
    ev_tx: &Sender<EngineEvent>,
    shared_status: &SharedStatus,
    key: &str,
    pv: PendingVerify,
) {
    let base_for_read = engine
        .tiles
        .get(key)
        .and_then(|t| t.readout())
        .cloned()
        .unwrap_or_else(|| pv.base_before.clone());
    let Some(session) = sessions.get_mut(key) else {
        return;
    };
    let Some(transport) = session.transport.as_mut() else {
        return;
    };
    let cids: Vec<String> = pv.edits.iter().map(|(c, _)| c.clone()).collect();
    match session.driver.read_controls_back(transport, &cids, &base_for_read) {
        Ok(readback) => {
            upsert_device_cache(device_cache, &readback);
            engine.tiles.insert(key.to_string(), TileState::Connected(readback.clone()));
            for (cid, expected) in &pv.edits {
                if is_mismatch(&readback, cid, expected) {
                    let _ = ev_tx.send(EngineEvent::WriteFinished {
                        key: key.to_string(),
                        control_id: cid.clone(),
                        ok: false,
                        message: crate::write_safety::problem("read-back mismatch"),
                    });
                } else {
                    let _ = ev_tx.send(EngineEvent::WriteFinished {
                        key: key.to_string(),
                        control_id: cid.clone(),
                        ok: true,
                        message: "written".into(),
                    });
                }
            }
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
        }
        Err(e) => {
            let msg = crate::write_safety::problem(&format!("UnverifiedReadback: {e}"));
            match e {
                ProtocolError::Disconnected(_) => {
                    sessions.remove(key);
                    openmouse_hid::hid_close(key);
                    engine.tiles.insert(key.to_string(), TileState::Disconnected);
                }
                ProtocolError::Asleep(m) => {
                    engine.tiles.insert(
                        key.to_string(),
                        TileState::Asleep { last: Some(Box::new(base_for_read)), message: m },
                    );
                }
                _ => {
                    engine.tiles.insert(key.to_string(), TileState::Connected(pv.base_before));
                }
            }
            for (cid, _) in &pv.edits {
                let _ = ev_tx.send(EngineEvent::WriteFinished {
                    key: key.to_string(),
                    control_id: cid.clone(),
                    ok: false,
                    message: msg.clone(),
                });
            }
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_sync_batch_cmd(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    device_cache: &mut DeviceCache,
    ev_tx: &Sender<EngineEvent>,
    shared_status: &SharedStatus,
    key: String,
    edits: Vec<(String, Value)>,
    confirmed: bool,
) -> WriteOutcome {
    if edits.is_empty() {
        return WriteOutcome { ok: true, status: "written".into(), message: "empty".into() };
    }
    if edits.len() == 1 {
        let (cid, val) = edits.into_iter().next().unwrap();
        let out = handle_write_cmd(engine, sessions, mock_readouts, ev_tx, shared_status, key.clone(), cid, val, confirmed);
        if let Some(TileState::Connected(ro)) = engine.tiles.get(&key) {
            upsert_device_cache(device_cache, ro);
        }
        return out;
    }
    if !confirmed {
        for (cid, val) in &edits {
            if let Some(w) = engine.pending_warning(&key, cid, val) {
                let msg = w.message.clone();
                let _ = ev_tx.send(EngineEvent::Warning(w));
                return WriteOutcome { ok: false, status: "warning_required".into(), message: msg };
            }
        }
    }
    let vals: BTreeMap<String, Value> = edits.iter().cloned().collect();
    let (ok, _) = apply_verified_batch(engine, sessions, mock_readouts, &key, &vals, None);
    if let Some(TileState::Connected(ro)) = engine.tiles.get(&key) {
        upsert_device_cache(device_cache, ro);
    }
    for (cid, val) in &edits {
        if ok && cid == "polling_rate" {
            if let Some(hz) = json_to_u32(val) {
                let layers = engine.polling_layers.entry(key.clone()).or_default();
                layers.user_set(hz);
                layers.mark_applied(hz);
            }
        }
        let _ = ev_tx.send(EngineEvent::WriteFinished {
            key: key.clone(),
            control_id: cid.clone(),
            ok,
            message: if ok { "written".into() } else { "batch write failed".into() },
        });
    }
    publish_status(shared_status, compute_status(engine, None));
    send_snapshot(engine, ev_tx);
    if ok {
        WriteOutcome { ok: true, status: "written".into(), message: "written".into() }
    } else {
        WriteOutcome { ok: false, status: "failed".into(), message: "batch write failed".into() }
    }
}

/// Execute a batch of verified control writes. Returns `(all_ok, rolled_back_cleanly)`.
/// Coalesces multi-control batches through `DeviceDriver::write_batch` + `read_controls_back`
/// so report-packed drivers (e.g. CompX 0x04/0x05) execute in one wire transfer.
fn apply_verified_batch(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    key: &str,
    values: &BTreeMap<String, Value>,
    rollback_baseline: Option<&BTreeMap<String, Value>>,
) -> (bool, bool) {
    if values.len() <= 1 {
        let mut applied: Vec<String> = Vec::new();
        for (cid, v) in values {
            match execute_single_verified_write(engine, sessions, mock_readouts, key, cid, v, true) {
                Ok(_) => applied.push(cid.clone()),
                Err(e) => {
                    crate::logging::log_line(&format!("batch write {key}/{cid} failed: {e}"));
                    let mut rolled_back = applied.is_empty();
                    if let Some(base) = rollback_baseline {
                        if !applied.is_empty() {
                            rolled_back = true;
                            for prev_cid in applied.iter().rev() {
                                if let Some(orig) = base.get(prev_cid) {
                                    if execute_single_verified_write(
                                        engine, sessions, mock_readouts, key, prev_cid, orig, false,
                                    ).is_err() {
                                        rolled_back = false;
                                    }
                                }
                            }
                        }
                    }
                    return (false, rolled_back);
                }
            }
        }
        return (true, true);
    }

    // Multi-control verified batch path.
    let base_ro = match engine.tiles.get(key) {
        Some(TileState::Connected(r)) => r.clone(),
        _ => match mock_readouts.iter().find(|r| r.key.as_str() == key) {
            Some(m) => m.clone(),
            None => return (false, true),
        },
    };
    let allow_unverified = std::env::var("OPENMOUSE_ALLOW_UNVERIFIED").as_deref() == Ok("1");
    if !base_ro.values_verified && !allow_unverified {
        return (false, true);
    }
    for (cid, v) in values {
        let current = current_control_value(&base_ro, cid).unwrap_or(Value::Null);
        if write_safety::warning(cid, v, &current, &base_ro.brand).is_some() {
            return (false, true);
        }
    }
    let edits: Vec<(String, Value)> = values.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    if mock_readouts.iter().any(|r| r.key.as_str() == key) {
        let mut updated = base_ro;
        project_edits_onto_readout(&mut updated, &edits);
        engine.tiles.insert(key.to_string(), TileState::Connected(updated));
        return (true, true);
    }
    let Some(session) = sessions.get_mut(key) else {
        return (false, true);
    };
    let Some(transport) = session.transport.as_mut() else {
        return (false, true);
    };
    if transport.is_invalidated() {
        sessions.remove(key);
        openmouse_hid::hid_close(key);
        engine.tiles.insert(key.to_string(), TileState::Disconnected);
        return (false, false);
    }

    let mut write_err = None;
    for _ in 0..=crate::write_queue::BUSY_RETRY_COUNT {
        match session.driver.write_batch(transport, &edits) {
            Ok(()) => { write_err = None; break; }
            Err(e) if is_busy_retryable(&e) => {
                write_err = Some(e);
                std::thread::sleep(Duration::from_millis(crate::write_queue::BUSY_RETRY_MS));
            }
            Err(e) => { write_err = Some(e); break; }
        }
    }
    let settle = session.driver.post_write_settle_ms();
    if write_err.is_none() && settle > 0 {
        std::thread::sleep(Duration::from_millis(settle));
    }
    let cids: Vec<String> = edits.iter().map(|(c, _)| c.clone()).collect();
    let verify_ok = if write_err.is_none() {
        match session.driver.read_controls_back(transport, &cids, &base_ro) {
            Ok(readback) => {
                engine.tiles.insert(key.to_string(), TileState::Connected(readback.clone()));
                edits.iter().all(|(c, v)| !is_mismatch(&readback, c, v))
            }
            Err(e) => {
                crate::logging::log_line(&format!("batch readback {key} failed: {e}"));
                false
            }
        }
    } else {
        false
    };
    if verify_ok {
        return (true, true);
    }
    // Attempt verified rollback to baseline on partial failure or mismatch.
    let mut rolled_back = false;
    if let Some(base) = rollback_baseline {
        let rb_edits: Vec<(String, Value)> = base.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let rb_cids: Vec<String> = rb_edits.iter().map(|(c, _)| c.clone()).collect();
        if let Some(sess) = sessions.get_mut(key) {
            if let Some(t) = sess.transport.as_mut() {
                if sess.driver.write_batch(t, &rb_edits).is_ok() {
                    let s_ms = sess.driver.post_write_settle_ms();
                    if s_ms > 0 { std::thread::sleep(Duration::from_millis(s_ms)); }
                    if let Ok(rb_ro) = sess.driver.read_controls_back(t, &rb_cids, &base_ro) {
                        engine.tiles.insert(key.to_string(), TileState::Connected(rb_ro.clone()));
                        rolled_back = rb_edits.iter().all(|(c, v)| !is_mismatch(&rb_ro, c, v));
                    }
                }
            }
        }
    }
    (false, rolled_back)
}

#[allow(clippy::too_many_arguments)]
fn handle_write_cmd(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
    shared_status: &SharedStatus,
    key: String,
    control_id: String,
    value: Value,
    confirmed: bool,
) -> WriteOutcome {
    match engine.plan_write(&key, &control_id, value, confirmed) {
        Err(w) => {
            let msg = w.message.clone();
            let _ = ev_tx.send(EngineEvent::Warning(w));
            WriteOutcome {
                ok: false,
                status: "warning_required".into(),
                message: msg,
            }
        }
        Ok(PlanOutcome::Rerouted) => {
            persist_profiles(&engine.profiles);
            let _ = ev_tx.send(EngineEvent::ProfilesChanged(engine.profiles.clone()));
            send_snapshot(engine, ev_tx);
            WriteOutcome {
                ok: true,
                status: "rerouted".into(),
                message: "saved to active profile".into(),
            }
        }
        Ok(PlanOutcome::Rejected(message)) => {
            let _ = ev_tx.send(EngineEvent::WriteFinished {
                key,
                control_id,
                ok: false,
                message: message.clone(),
            });
            WriteOutcome {
                ok: false,
                status: "rejected".into(),
                message,
            }
        }
        Ok(PlanOutcome::Queued) => {
            let outcome = drain_write_queue_for(
                engine,
                sessions,
                mock_readouts,
                ev_tx,
                Some((&key, &control_id)),
            );
            publish_status(shared_status, compute_status(engine, None));
            send_snapshot(engine, ev_tx);
            outcome
        }
    }
}

#[cfg(test)]
fn drain_write_queue(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
) {
    let _ = drain_write_queue_for(engine, sessions, mock_readouts, ev_tx, None);
}

fn drain_write_queue_for(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
    target: Option<(&str, &str)>,
) -> WriteOutcome {
    let mut result = WriteOutcome {
        ok: false,
        status: "failed".into(),
        message: "write not executed".into(),
    };
    while let Some(edit) = engine.queue.begin_next() {
        let is_target = target
            .map(|(tk, tc)| tk == edit.key && tc == edit.control_id)
            .unwrap_or(false);
        let res = execute_single_verified_write(
            engine,
            sessions,
            mock_readouts,
            &edit.key,
            &edit.control_id,
            &edit.value,
            false,
        );
        match res {
            Ok(_) => {
                if edit.control_id == "polling_rate" {
                    if let Some(hz) = json_to_u32(&edit.value) {
                        let layers = engine.polling_layers.entry(edit.key.clone()).or_default();
                        layers.user_set(hz);
                        layers.mark_applied(hz);
                    }
                }
                let _ = engine.queue.finish(true);
                if is_target {
                    result = WriteOutcome {
                        ok: true,
                        status: "written".into(),
                        message: "written".into(),
                    };
                }
                let _ = ev_tx.send(EngineEvent::WriteFinished {
                    key: edit.key,
                    control_id: edit.control_id,
                    ok: true,
                    message: "written".into(),
                });
            }
            Err(raw) => {
                let friendly = crate::write_safety::problem(&raw);
                let dropped = engine.queue.finish(false);
                if is_target {
                    result = WriteOutcome {
                        ok: false,
                        status: "failed".into(),
                        message: friendly.clone(),
                    };
                }
                let _ = ev_tx.send(EngineEvent::WriteFinished {
                    key: edit.key.clone(),
                    control_id: edit.control_id.clone(),
                    ok: false,
                    message: friendly,
                });
                for d in dropped {
                    if target.map(|(tk, tc)| tk == d.key && tc == d.control_id).unwrap_or(false) {
                        result = WriteOutcome {
                            ok: false,
                            status: "failed".into(),
                            message: "cancelled after prior write failure".into(),
                        };
                    }
                    let _ = ev_tx.send(EngineEvent::WriteFinished {
                        key: d.key,
                        control_id: d.control_id,
                        ok: false,
                        message: "cancelled after prior write failure".into(),
                    });
                }
                if edit.is_rescue() {
                    break;
                }
            }
        }
    }
    result
}

fn apply_rules(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
) -> Option<String> {
    let connected_keys: Vec<String> = engine
        .tiles
        .iter()
        .filter_map(|(k, t)| t.readout().map(|_| k.clone()))
        .collect();
    let mut event = None;
    for dk in connected_keys {
        let Some(ro) = engine.tiles.get(&dk).and_then(|t| t.readout()).cloned() else {
            continue;
        };
        let polling = ro
            .value("polling_rate")
            .and_then(json_to_u32)
            .unwrap_or(0);
        if polling == 0 {
            continue;
        }
        let layers = engine.polling_layers.entry(dk.clone()).or_default();
        layers.observe_baseline(polling);
        layers.focus_away_cap = if engine.active_game.is_some() && !engine.focus_active {
            Some(crate::rules::DESKTOP_POLLING as u32)
        } else {
            None
        };
        layers.battery_cap = if engine.battery_saver_polling
            && !ro.is_charging.unwrap_or(false)
            && ro
                .battery_pct
                .map(|b| b <= engine.battery_saver_threshold)
                .unwrap_or(false)
        {
            Some(crate::rules::DESKTOP_POLLING as u32)
        } else {
            None
        };
        let Some(target) = layers.next_write() else {
            continue;
        };
        let saver_active = layers.battery_cap.is_some();
        let vals = BTreeMap::from([("polling_rate".to_string(), json!(target))]);
        let (ok, _) = apply_verified_batch(engine, sessions, mock_readouts, &dk, &vals, None);
        if ok {
            if let Some(l) = engine.polling_layers.get_mut(&dk) {
                l.mark_applied(target);
            }
            if saver_active {
                event = Some("battery_saver".to_string());
            }
        }
    }
    event
}

fn restore_active_profile(
    engine: &mut Engine,
    sessions: &mut BTreeMap<String, DeviceSession>,
    mock_readouts: &[DeviceReadout],
    ev_tx: &Sender<EngineEvent>,
) -> bool {
    let Some(prev) = engine.active_game.clone() else {
        return false;
    };
    let entries = engine.restores.entries_for_game(&prev);
    if entries.is_empty() {
        return true;
    }
    let mut all_ok = true;
    for entry in entries {
        let to_restore = filter_restore_values(engine, &entry);
        let (ok, _) = if to_restore.is_empty() {
            (true, true)
        } else {
            apply_verified_batch(
                engine,
                sessions,
                mock_readouts,
                &entry.device_key,
                &to_restore,
                None,
            )
        };
        if ok {
            engine.clear_restore(&prev, &entry.device_key);
            persist_restores(&engine.restores);
            let layers = engine
                .polling_layers
                .entry(entry.device_key.clone())
                .or_default();
            if let Some(hz) = entry.baseline.values.get("polling_rate").and_then(json_to_u32) {
                layers.mark_applied(hz);
            }
            layers.clear_game();
            send_snapshot(engine, ev_tx);
        } else {
            all_ok = false;
        }
    }
    all_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_protocol::{ControlSpec, DeviceKey as DK, DpiStage};
    use serde_json::json;

    fn readout(key: &str, dpi: f64) -> DeviceReadout {
        let mut r = DeviceReadout::new(DK(key.into()), "Mouse", "Logitech", "logitech", false);
        r.values_verified = true;
        r.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", dpi, 50.0, 25600.0, 50.0),
            ControlSpec::choice(
                "polling_rate",
                "Polling rate",
                "Sensor",
                json!(1000),
                vec![(json!(500), "500 Hz".into()), (json!(1000), "1000 Hz".into()), (json!(4000), "4000 Hz".into())],
            ),
        ];
        r.finish()
    }

    fn staged_readout(key: &str, stages: &[u32], active: usize) -> DeviceReadout {
        let mut r = DeviceReadout::new(DK(key.into()), "Attack Shark R1", "Attack Shark", "compx", false);
        r.values_verified = true;
        r.controls = vec![
            ControlSpec::dpi_stages(
                stages.iter().map(|&d| DpiStage { dpi: d, x: None, y: None, lod: None }).collect(),
                active,
                50,
                22000,
                50,
            ),
            ControlSpec::choice(
                "polling_rate",
                "Polling rate",
                "Sensor",
                json!(1000),
                vec![(json!(500), "500 Hz".into()), (json!(1000), "1000 Hz".into())],
            ),
        ];
        r.finish()
    }

    #[test]
    fn orphaned_restore_applied_on_boot_connect() {
        let mut e = Engine::new();
        let ro = readout("046d:c547", 1600.0);
        e.refresh(vec![ro.clone()], false);
        e.restores
            .insert_if_absent(RestoreEntry {
                game: "VALORANT".into(),
                device_key: "046d:c547".into(),
                baseline: GameProfile::new(BTreeMap::from([("dpi".into(), json!(800.0))])),
                intended: BTreeMap::from([("dpi".into(), json!(1600.0))]),
            })
            .expect("insert restore");
        let orphans = e.take_orphaned_restores(&["046d:c547".into()]);
        assert_eq!(orphans.len(), 1);
        let entry = orphans.into_iter().next().expect("orphan");
        let mut sessions = BTreeMap::new();
        let to_restore = filter_restore_values(&e, &entry);
        let (ok, _) = apply_verified_batch(&mut e, &mut sessions, &[ro], &entry.device_key, &to_restore, None);
        assert!(ok);
        e.clear_restore(&entry.game, &entry.device_key);
        assert!(e.restores.is_empty(), "restore cleared on success");
        assert_eq!(
            e.tiles["046d:c547"].readout().expect("tile").value("dpi"),
            Some(&json!(800.0))
        );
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
        assert_eq!(
            e.plan_write("046d:c547", "dpi", json!(800), true),
            Ok(PlanOutcome::Queued)
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sessions = BTreeMap::new();
        drain_write_queue(&mut e, &mut sessions, &[ro], &tx);
        match rx.try_recv() {
            Ok(EngineEvent::WriteFinished { ok, message, .. }) => {
                assert!(!ok);
                assert!(message.contains("UnverifiedDevice"), "{message}");
            }
            other => panic!("expected WriteFinished failure, got {other:?}"),
        }
        assert_eq!(
            e.tiles["046d:c547"].readout().expect("tile").value("dpi"),
            Some(&json!(1600.0))
        );
    }

    #[test]
    fn readback_outcomes() {
        let err = check_readback(
            Err(ProtocolError::Transport("boom".into())),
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
        e.refresh(
            vec![readout("046d:c547", 1600.0), readout("1532:0091", 800.0)],
            false,
        );
        assert_eq!(e.selected_key.as_deref(), Some("1532:0091"), "last device preferred");
        e.refresh(vec![readout("046d:c547", 1600.0)], false);
        assert!(!e.tiles.contains_key("1532:0091"), "stale tile pruned");
        assert_eq!(e.selected_key.as_deref(), Some("046d:c547"), "selection falls back");
        e.refresh(
            vec![readout("046d:c547", 1600.0), readout("1532:0091", 800.0)],
            false,
        );
        e.refresh(vec![readout("046d:c547", 1600.0)], true);
        assert!(
            e.tiles.contains_key("1532:0091"),
            "quiet refresh preserves Connected tile"
        );
    }

    #[test]
    fn engine_profile_crud_and_override() {
        let mut e = Engine::new();
        e.set_profile(
            "game",
            "046d:c547",
            GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])),
        );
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
        r.controls.push(ControlSpec::choice(
            "button.0",
            "Left button",
            "Buttons",
            json!("Left click"),
            vec![(json!("Right click"), "Right click".into())],
        ));
        let r = r.finish();
        e.refresh(vec![r], false);
        let gated = e.plan_write("046d:c547", "button.0", json!("Right click"), false);
        assert!(gated.is_err());
        assert_eq!(
            e.plan_write("046d:c547", "button.0", json!("Right click"), true),
            Ok(PlanOutcome::Queued)
        );
        assert_eq!(e.queue.pending_len(), 1);
    }

    #[test]
    fn profile_apply_restore_lifecycle() {
        let mut e = Engine::new();
        e.refresh(vec![readout("046d:c547", 800.0)], false);
        e.set_profile(
            "game",
            "046d:c547",
            GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])),
        );
        let prof = e.begin_game("game", "046d:c547").expect("profile");
        assert_eq!(prof.values.get("dpi"), Some(&json!(1600)));
        let snap = e.end_game("game", "046d:c547").expect("restore snapshot");
        assert_eq!(
            snap.values.get("dpi"),
            Some(&json!(800.0)),
            "snapshot captured pre-apply value"
        );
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
        e.set_profile(
            "game",
            "046d:c547",
            GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])),
        );
        e.set_profile_override("game", "046d:c547", true);
        let outcome = e
            .plan_write("046d:c547", "dpi", json!(3200), true)
            .expect("rerouted");
        assert_eq!(outcome, PlanOutcome::Rerouted);
        assert_eq!(
            e.profiles
                .get("game", "046d:c547")
                .expect("profile")
                .values
                .get("dpi"),
            Some(&json!(3200))
        );
        assert_eq!(e.queue.pending_len(), 0, "hardware queue untouched");
    }

    #[test]
    fn worker_mock_roundtrip() {
        let worker = DeviceWorker::spawn_with_mocks(vec![readout("046d:c547", 800.0)]);
        worker
            .cmd_tx
            .send(EngineCmd::Refresh { quiet: false, force: true })
            .expect("send refresh");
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
    fn coalesce_does_not_reorder_refresh_past_write() {
        let (tx, rx) = mpsc::channel::<EngineCmd>();
        for _ in 0..5 {
            tx.send(EngineCmd::Refresh { quiet: true, force: false }).unwrap();
        }
        tx.send(EngineCmd::Write {
            key: "k".into(),
            control_id: "dpi".into(),
            value: json!(1600),
            confirmed: false,
        })
        .unwrap();
        tx.send(EngineCmd::Refresh { quiet: false, force: true }).unwrap();
        let mut cmd = EngineCmd::Refresh { quiet: true, force: false };
        let mut pending: VecDeque<EngineCmd> = VecDeque::new();
        coalesce_pending_refresh(&rx, &mut cmd, &mut pending);
        match cmd {
            EngineCmd::Refresh { quiet, force } => {
                assert!(quiet, "must NOT absorb post-Write non-quiet refresh");
                assert!(!force, "must NOT absorb post-Write forced refresh");
            }
            other => panic!("unexpected cmd {other:?}"),
        }
        assert_eq!(pending.len(), 1, "Write barrier queued first");
        assert!(matches!(pending.front(), Some(EngineCmd::Write { .. })));
        // Post-Write refresh remains in rx behind the Write!
        assert!(matches!(
            rx.try_recv(),
            Ok(EngineCmd::Refresh { quiet: false, force: true })
        ));
    }

    #[test]
    fn snapshot_and_restore_cover_dpi_active_and_dpi_stage() {
        let mut e = Engine::new();
        let ro = staged_readout("1d57:fa60", &[800, 1600, 2400], 1);
        e.refresh(vec![ro.clone()], false);
        let prof = GameProfile::new(BTreeMap::from([
            ("dpi_active".into(), json!(2)),
            ("dpi_stage.1".into(), json!(1200)),
        ]));
        e.set_profile("CS2", "1d57:fa60", prof);
        let applied = e.begin_game("CS2", "1d57:fa60").expect("begin game");
        let snap = e.end_game("CS2", "1d57:fa60").expect("snapshot");
        assert_eq!(snap.values.get("dpi_active"), Some(&json!(1)));
        assert_eq!(snap.values.get("dpi_stage.1"), Some(&json!(1600)));

        let mut sessions = BTreeMap::new();
        let (ok, _) = apply_verified_batch(&mut e, &mut sessions, std::slice::from_ref(&ro), "1d57:fa60", &applied.values, None);
        assert!(ok);
        assert_eq!(current_control_value(e.tiles["1d57:fa60"].readout().unwrap(), "dpi_active"), Some(json!(2)));
        assert_eq!(current_control_value(e.tiles["1d57:fa60"].readout().unwrap(), "dpi_stage.1"), Some(json!(1200)));

        e.active_game = Some("CS2".into());
        let (tx, _rx) = mpsc::channel();
        assert!(restore_active_profile(&mut e, &mut sessions, &[ro], &tx));
        assert!(e.restores.is_empty());
        assert_eq!(current_control_value(e.tiles["1d57:fa60"].readout().unwrap(), "dpi_active"), Some(json!(1)));
        assert_eq!(current_control_value(e.tiles["1d57:fa60"].readout().unwrap(), "dpi_stage.1"), Some(json!(1600)));
    }

    #[test]
    fn restore_across_device_selection_switch() {
        let mut e = Engine::new();
        let m1 = readout("1d57:fa60", 800.0);
        let m2 = readout("046d:c547", 1600.0);
        e.refresh(vec![m1.clone(), m2.clone()], false);
        e.select("1d57:fa60");
        e.set_profile("Game", "1d57:fa60", GameProfile::new(BTreeMap::from([("dpi".into(), json!(400.0))])));
        let prof = e.begin_game("Game", "1d57:fa60").expect("begin");
        let mut sessions = BTreeMap::new();
        let (ok, _) = apply_verified_batch(&mut e, &mut sessions, &[m1.clone(), m2.clone()], "1d57:fa60", &prof.values, None);
        assert!(ok);
        e.active_game = Some("Game".into());

        // User switches selected device to m2 while Game is running!
        e.select("046d:c547");

        // Restore must STILL restore m1 even though m2 is selected!
        let (tx, _rx) = mpsc::channel();
        assert!(restore_active_profile(&mut e, &mut sessions, &[m1, m2], &tx));
        assert_eq!(e.tiles["1d57:fa60"].readout().unwrap().value("dpi"), Some(&json!(800.0)));
        assert!(e.restores.is_empty());
    }

    #[test]
    fn failed_restore_preserves_journal_entry() {
        let mut e = Engine::new();
        let ro = readout("1d57:fa60", 800.0);
        e.refresh(vec![ro], false);
        e.restores
            .insert_if_absent(RestoreEntry {
                game: "Game".into(),
                device_key: "1d57:fa60".into(),
                baseline: GameProfile::new(BTreeMap::from([("dpi".into(), json!(800.0))])),
                intended: BTreeMap::from([("dpi".into(), json!(400.0))]),
            })
            .expect("insert");
        // Mark device disconnected so restore fails!
        e.tiles.insert("1d57:fa60".into(), TileState::Disconnected);
        e.active_game = Some("Game".into());
        let mut sessions = BTreeMap::new();
        let (tx, _rx) = mpsc::channel();
        assert!(!restore_active_profile(&mut e, &mut sessions, &[], &tx));
        assert!(
            e.restores.contains("Game", "1d57:fa60"),
            "journal entry must survive failed restore"
        );
    }

    #[test]
    fn unselected_write_returns_rejected_not_silent_drop() {
        let mut e = Engine::new();
        e.refresh(vec![readout("046d:c547", 800.0), readout("1d57:fa60", 1600.0)], false);
        e.select("046d:c547");
        let outcome = e.plan_write("1d57:fa60", "dpi", json!(400), true);
        assert!(matches!(outcome, Ok(PlanOutcome::Rejected(_))));
    }

    #[test]
    fn per_device_polling_layers_do_not_bleed() {
        let mut e = Engine::new();
        let mut m4k = readout("046d:c547", 800.0);
        m4k.values.insert("polling_rate".into(), json!(4000));
        let m1k = readout("1d57:fa60", 1600.0); // 1000 Hz
        e.refresh(vec![m4k.clone(), m1k.clone()], false);
        let mut sessions = BTreeMap::new();
        let _ = apply_rules(&mut e, &mut sessions, &[m4k, m1k]);
        assert_eq!(e.polling_layers.get("046d:c547").and_then(|l| l.user_baseline), Some(4000));
        assert_eq!(e.polling_layers.get("1d57:fa60").and_then(|l| l.user_baseline), Some(1000));
    }

    #[test]
    fn same_paths_is_order_insensitive() {
        assert!(same_paths(&["b".into(), "a".into()], &["a".into(), "b".into()]));
        assert!(!same_paths(&["a".into()], &["a".into(), "b".into()]));
        assert!(same_paths(&[], &[]));
    }

    #[test]
    fn ensure_selection_prefers_asleep_supported_over_generic() {
        let mut e = Engine::new();
        let mut generic = DeviceReadout::new(DK("3434:d030".into()), "Keychron Link", "Generic", "generic", false);
        generic = generic.finish();
        let r1 = staged_readout("1d57:fa60", &[800, 1600, 2400], 1);
        e.tiles.insert("3434:d030".into(), TileState::Connected(generic));
        e.tiles.insert(
            "1d57:fa60".into(),
            TileState::Asleep { last: Some(Box::new(r1)), message: "sleeping".into() },
        );
        e.selected_key = Some("3434:d030".into());
        e.ensure_selection();
        assert_eq!(
            e.selected_key.as_deref(),
            Some("1d57:fa60"),
            "sleeping supported mouse with cached readout must beat generic placeholder"
        );
    }

    #[test]
    fn asleep_interactive_write_queues_for_wake_and_updates_preview() {
        let mut e = Engine::new();
        let r1 = staged_readout("1d57:fa60", &[800, 1600, 2400], 0);
        e.tiles.insert(
            "1d57:fa60".into(),
            TileState::Asleep { last: Some(Box::new(r1)), message: "asleep".into() },
        );
        e.select("1d57:fa60");
        let mut sessions = BTreeMap::new();
        let mut cache = DeviceCache::default();
        let mut pending_verifies = BTreeMap::new();
        let mut pending_wake_writes = BTreeMap::new();
        let (ev_tx, ev_rx) = mpsc::channel();
        let shared = Arc::new((StdMutex::new(StatusSnapshot::default()), Condvar::new()));

        let out = handle_interactive_batch(
            &mut e,
            &mut sessions,
            &[],
            &mut cache,
            &mut pending_verifies,
            &mut pending_wake_writes,
            &ev_tx,
            &shared,
            "1d57:fa60".into(),
            vec![("dpi_active".into(), json!(2))],
            false,
        );
        assert!(out.ok);
        assert_eq!(out.status, "queued_for_wake");
        assert_eq!(pending_wake_writes["1d57:fa60"], vec![("dpi_active".into(), json!(2))]);
        let preview = e.tiles["1d57:fa60"].last_readout().expect("cached preview");
        assert_eq!(current_control_value(preview, "dpi_active"), Some(json!(2)));
        let mut saw_toast = false;
        while let Ok(ev) = ev_rx.try_recv() {
            if let EngineEvent::Toast(t) = ev {
                if t.contains("automatically on wake") {
                    saw_toast = true;
                }
            }
        }
        assert!(saw_toast, "must inform user that edit is queued for automatic wake apply");
    }

    #[test]
    fn coalesce_adjacent_writes_merges_and_keeps_newest() {
        let (tx, rx) = mpsc::channel();
        tx.send(EngineCmd::Write { key: "1d57:fa60".into(), control_id: "dpi_active".into(), value: json!(1), confirmed: false }).unwrap();
        tx.send(EngineCmd::Write { key: "1d57:fa60".into(), control_id: "dpi_stage.1".into(), value: json!(1200), confirmed: false }).unwrap();
        tx.send(EngineCmd::Write { key: "1d57:fa60".into(), control_id: "dpi_active".into(), value: json!(3), confirmed: true }).unwrap();
        tx.send(EngineCmd::Rescan).unwrap();

        let mut confirmed = false;
        let mut edits = vec![("dpi_active".into(), json!(0))];
        let mut pending = VecDeque::new();
        coalesce_adjacent_writes(&rx, "1d57:fa60", &mut confirmed, &mut edits, &mut pending);
        assert!(confirmed);
        assert_eq!(edits, vec![("dpi_stage.1".into(), json!(1200)), ("dpi_active".into(), json!(3))]);
        assert_eq!(pending.len(), 1);
        assert!(matches!(pending.front(), Some(EngineCmd::Rescan)));
    }
}
