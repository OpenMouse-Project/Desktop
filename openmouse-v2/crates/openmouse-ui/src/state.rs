use openmouse_core::engine::{EngineCmd, EngineEvent, TileState};
use openmouse_core::{AppSettings, PendingWarning, Profiles};
use openmouse_protocol::DeviceReadout;
use rune_kit::PaneState;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Nav {
    #[default]
    Devices,
    Profiles,
    Settings,
    Lab,
}

pub struct WorkerParts {
    pub cmd_tx: std::sync::mpsc::Sender<EngineCmd>,
    pub event_rx: Arc<Mutex<Receiver<EngineEvent>>>,
}

static WORKER: OnceLock<WorkerParts> = OnceLock::new();

static MOCK_ACTIVE: OnceLock<bool> = OnceLock::new();

/// Lab data provenance: MOCK (env fixtures), EMBEDDED (in-process engine,
/// synthetic feed), or LIVE (daemon bridge, real HID).
pub fn lab_mode() -> &'static str {
    // Read the env fresh (not the cached mock_active) so the badge always
    // reflects the current process mode.
    if std::env::var("OPENMOUSE_MOCK").map(|v| !v.is_empty()).unwrap_or(false) {
        "MOCK"
    } else if WORKER.get().is_some() {
        "EMBEDDED"
    } else {
        "LIVE"
    }
}

pub fn mock_active() -> bool {
    *MOCK_ACTIVE.get_or_init(|| {
        std::env::var("OPENMOUSE_MOCK").map(|v| !v.is_empty()).unwrap_or(false)
    })
}
pub fn attach_worker(parts: WorkerParts) {
    let _ = WORKER.set(parts);
}

pub struct AppState {
    pub tiles: Vec<(String, TileState)>,
    pub selected_key: Option<String>,
    pub active_nav: Nav,
    pub active_tab: String,
    pub pending_warning: Option<PendingWarning>,
    pub toasts: Vec<String>,
    pub cmd_tx: Option<std::sync::mpsc::Sender<EngineCmd>>,
    pub event_rx: Option<Arc<Mutex<Receiver<EngineEvent>>>>,
    pub event_queue: Arc<Mutex<VecDeque<EngineEvent>>>,
    pub text_edits: std::collections::HashMap<String, rune::TextEdit>,
    pub omarchy_theme: Option<openmouse_core::engine::OmarchyThemeSeed>,
    pub palette_open: bool,
    pub palette_query: rune::TextEdit,
    pub theme_changed_pending: bool,
    pub active_game: Option<String>,
    pub staged_writes: Vec<(String, String, Value)>,
    pub staged_inflight: Vec<(String, String, Value)>,
    pub sniff_lines: Vec<String>,
    pub inspector_open: bool,
    pub lab_tab: usize,
    pub mouse_zone: Option<String>,
    pub dpi_xy_split: bool,
    /// Last laid-out width of the DPI plot (learned via `on_layout`; node handles are
    /// absolutely positioned, so they need the plot width the view function cannot measure).
    pub dpi_plot_w: f32,
    pub poll_samples: VecDeque<f64>,
    pub switch_samples: VecDeque<f64>,
    pub cal_running: bool,
    pub cal_counts: u32,
    pub usb_controllers: Vec<openmouse_platform::usb_topology::UsbController>,
    pub usb_scanned_at: f64,
    pub sample_tick: u64,
    pub waker: Option<rune::Waker>,
    pub settings: AppSettings,
    pub profiles: Profiles,
    pub sidebar_pane: PaneState,
    pub conflicting_apps: Vec<String>,
    pub conflict_dismissed: bool,
}

impl Default for AppState {
    fn default() -> Self { Self::new() }
}

impl AppState {
    pub fn new() -> Self {
        let queue = ensure_event_queue();
        let mut s = Self {
            tiles: Vec::new(),
            selected_key: None,
            active_nav: Nav::Devices,
            active_tab: String::new(),
            pending_warning: None,
            toasts: Vec::new(),
            cmd_tx: None,
            event_rx: None,
            event_queue: queue,
            text_edits: std::collections::HashMap::new(),
            omarchy_theme: openmouse_platform::omarchy::load_omarchy_theme().map(|s| openmouse_core::engine::OmarchyThemeSeed {
                theme_name: s.theme_name, bg: s.bg, fg: s.fg, accent: s.accent, is_light: s.is_light,
            }),
            palette_open: false,
            palette_query: rune::TextEdit::new(""),
            theme_changed_pending: false,
            active_game: None,
            staged_writes: Vec::new(),
            staged_inflight: Vec::new(),
            sniff_lines: Vec::new(),
            inspector_open: false,
            lab_tab: 0,
            mouse_zone: None,
            dpi_xy_split: false,
            dpi_plot_w: 540.0,
            poll_samples: VecDeque::new(),
            switch_samples: VecDeque::new(),
            cal_running: false,
            cal_counts: 0,
            usb_controllers: Vec::new(),
            usb_scanned_at: 0.0,
            sample_tick: 0,
            waker: None,
            settings: openmouse_core::settings::load_settings(),
            profiles: Profiles::default(),
            sidebar_pane: PaneState::new(220.0),
            conflicting_apps: Vec::new(),
            conflict_dismissed: false,
        };
        if mock_active() {
            for i in 0..256u32 {
                let v = 1.0 + ((i as f64) * 0.37).sin().abs() * 0.08 + ((i as f64) * 1.7).sin().abs() * 0.03;
                s.poll_samples.push_back(v);
            }
            for i in 0..48u64 {
                let v = if i % 37 < 3 { 8.0 + (i % 5) as f64 } else { 90.0 + (i % 50) as f64 };
                s.switch_samples.push_back(v);
            }
        }
        let (mocks, _) = openmouse_protocol::mock_devices_from_env();
        for r in mocks {
            let k = r.key.as_str().to_string();
            if s.selected_key.is_none() {
                s.selected_key = Some(k.clone());
                s.active_tab = r.tabs.first().cloned().unwrap_or_default();
            }
            s.tiles.push((k, TileState::Connected(r)));
        }
        s
    }

    pub fn with_readouts(readouts: Vec<DeviceReadout>) -> Self {
        let mut s = Self::new();
        for r in readouts {
            let key = r.key.as_str().to_string();
            if s.selected_key.is_none() {
                s.selected_key = Some(key.clone());
                s.active_tab = r.tabs.first().cloned().unwrap_or_default();
            }
            s.tiles.push((key, TileState::Connected(r)));
        }
        s
    }

    pub fn selected_readout(&self) -> Option<&DeviceReadout> {
        let key = self.selected_key.as_ref()?;
        self.tiles.iter().find(|(k, _)| k == key).and_then(|(_, t)| t.readout())
    }

    pub fn readouts(&self) -> Vec<DeviceReadout> {
        self.tiles.iter().filter_map(|(_, t)| t.readout().cloned()).collect()
    }

    pub fn send(&self, cmd: EngineCmd) -> bool {
        match &self.cmd_tx {
            Some(tx) => tx.send(cmd).is_ok(),
            None => false,
        }
    }

    pub fn cycle_device(&mut self, dir: i32) {
        if self.tiles.is_empty() { return; }
        let cur = self.selected_key.as_ref().and_then(|k| self.tiles.iter().position(|(t, _)| t == k)).unwrap_or(0);
        let n = self.tiles.len() as i32;
        let next = ((cur as i32 + dir).rem_euclid(n)) as usize;
        let key = self.tiles[next].0.clone();
        self.selected_key = Some(key.clone());
        if let Some(ro) = self.selected_readout() {
            self.active_tab = ro.tabs.first().cloned().unwrap_or_default();
        }
        self.send(EngineCmd::Select { key });
    }

    pub fn cycle_tab(&mut self, dir: i32) {
        let Some(ro) = self.selected_readout().cloned() else { return };
        if ro.tabs.is_empty() { return; }
        let cur = ro.tabs.iter().position(|t| t == &self.active_tab).unwrap_or(0);
        let n = ro.tabs.len() as i32;
        self.active_tab = ro.tabs[((cur as i32 + dir).rem_euclid(n)) as usize].clone();
    }
    pub fn send_write(&mut self, key: &str, control_id: &str, value: Value, confirmed: bool) {
        if !confirmed && !self.settings.apply_instantly {
            self.staged_writes.retain(|(k, c, _)| !(k == key && c == control_id));
            self.staged_writes.push((key.to_string(), control_id.to_string(), value));
            return;
        }
        self.send(EngineCmd::Write { key: key.into(), control_id: control_id.into(), value, confirmed });
    }

    pub fn warning_for(&self, key: &str, control_id: &str, value: &Value) -> Option<PendingWarning> {
        let readout = self.tiles.iter().find(|(k, _)| k == key).and_then(|(_, t)| t.readout())?;
        let current = readout.value(control_id).cloned().unwrap_or(Value::Null);
        openmouse_core::write_safety::warning(control_id, value, &current, &readout.brand)
            .map(|message| PendingWarning { key: key.into(), control_id: control_id.into(), value: value.clone(), message })
    }

    pub fn apply_staged(&mut self) {
        // Pre-flight: any warning blocks the whole batch; nothing is sent.
        let staged_snapshot: Vec<(String, String, Value)> = self.staged_writes.clone();
        for (k, c, v) in &staged_snapshot {
            if let Some(w) = self.warning_for(k, c, v) {
                self.pending_warning = Some(w);
                return;
            }
        }
        let staged = std::mem::take(&mut self.staged_writes);
        self.staged_inflight = staged.clone();
        for (k, c, v) in staged {
            self.send(EngineCmd::Write { key: k, control_id: c, value: v, confirmed: false });
        }
    }

    pub fn discard_staged(&mut self) {
        self.staged_writes.clear();
        self.staged_inflight.clear();
    }

    pub fn confirm_pending(&mut self) {
        let Some(w) = self.pending_warning.take() else { return };
        let _ = w;
        let staged = std::mem::take(&mut self.staged_writes);
        self.staged_inflight = staged.clone();
        for (k, c, v) in staged {
            self.send(EngineCmd::Write { key: k, control_id: c, value: v, confirmed: true });
        }
    }
    pub fn mutate_settings(&mut self, f: impl FnOnce(&mut AppSettings)) {
        let autostart_before = self.settings.autostart;
        f(&mut self.settings);
        self.settings.clamp_on_load();
        if self.settings.autostart != autostart_before {
            let result = if self.settings.autostart {
                openmouse_platform::autostart::enable(&openmouse_platform::autostart::current_exe())
            } else {
                openmouse_platform::autostart::disable()
            };
            if let Err(e) = result {
                self.settings.autostart = autostart_before;
                self.toasts.push(format!("Launch at login failed: {e}"));
            }
        }
        self.send(EngineCmd::SaveSettings(self.settings.clone()));
    }

    pub fn ensure_text_edits(&mut self) {
        self.text_edits.entry("profiles/new_game".to_string()).or_insert_with(|| rune::TextEdit::new(""));
        let texts: Vec<(String, String)> = match self.selected_readout() {
            Some(ro) => ro.controls.iter()
                .filter(|c| c.kind == openmouse_protocol::ControlKind::Text)
                .map(|c| (c.id.clone(), c.current.as_str().unwrap_or("").to_string()))
                .collect(),
            None => Vec::new(),
        };
        for (id, init) in texts {
            let init2 = init.clone();
            self.text_edits.entry(id).or_insert_with(|| rune::TextEdit::new(init2));
        }
    }

    pub fn fill_lab_samples(&mut self, t: f64) {
        self.sample_tick += 1;
        let tick = self.sample_tick as f64;
        let (hz, dpi) = match self.selected_readout() {
            Some(ro) => (
                ro.value("polling_rate").and_then(|v| v.as_f64()).unwrap_or(1000.0),
                ro.value("dpi").and_then(|v| v.as_f64()).unwrap_or(1600.0),
            ),
            None => (1000.0, 1600.0),
        };
        if !mock_active() {
            if t - self.usb_scanned_at > 2.0 || self.usb_controllers.is_empty() {
                self.usb_controllers = openmouse_platform::usb_topology::scan();
                self.usb_scanned_at = t;
            }
            return;
        }
        let base_ms = 1000.0 / hz.max(1.0);
        let jitter = ((tick * 0.37).sin() * 0.08 + (tick * 1.7).sin() * 0.03).abs();
        self.poll_samples.push_back(base_ms + jitter);
        while self.poll_samples.len() > 256 { self.poll_samples.pop_front(); }
        if self.sample_tick.is_multiple_of(45) {
            let interval = if self.sample_tick % 211 < 7 { 6.0 + (self.sample_tick % 5) as f64 } else { 90.0 + (self.sample_tick % 50) as f64 };
            self.switch_samples.push_back(interval);
            while self.switch_samples.len() > 256 { self.switch_samples.pop_front(); }
        }
        if self.cal_running {
            self.cal_counts += (dpi / 60.0) as u32;
        }
        if t - self.usb_scanned_at > 2.0 || self.usb_controllers.is_empty() {
            self.usb_controllers = openmouse_platform::usb_topology::scan();
            self.usb_scanned_at = t;
        }
    }
    pub fn wake(&self) {
        if let Some(w) = &self.waker { w(); }
    }

    pub fn poll_events(&mut self) -> bool {
        self.ensure_text_edits();
        let mut changed = false;
        if let Some(rx) = &self.event_rx {
            if let Ok(rx) = rx.lock() {
                while let Ok(ev) = rx.try_recv() {
                    if let Ok(mut q) = self.event_queue.lock() { q.push_back(ev); }
                }
            }
        }
        if let Ok(mut q) = self.event_queue.lock() {
            while let Some(ev) = q.pop_front() {
                changed = true;
                match ev {
                    EngineEvent::Snapshot { tiles, selected } => {
                        self.tiles = tiles;
                        if self.selected_key.is_none() {
                            // Fall back to the first connected tile so a fresh
                            // launch never shows the empty state beside a list.
                            self.selected_key = selected.or_else(|| {
                                self.tiles.iter()
                                    .find(|(_, t)| t.readout().is_some())
                                    .map(|(k, _)| k.clone())
                            });
                        }
                    }
                    EngineEvent::Warning(w) => { self.pending_warning = Some(w); }
                    EngineEvent::OmarchyThemeChanged(seed) => { self.omarchy_theme = seed; self.theme_changed_pending = true; }
                    EngineEvent::ActiveGameChanged(g) => { self.active_game = g; }
                    EngineEvent::PacketDiff { device_key, lines } => {
                        for line in lines {
                            self.sniff_lines.push(format!("{} {}", device_key, line));
                        }
                        if self.sniff_lines.len() > 100 {
                            let excess = self.sniff_lines.len() - 100;
                            self.sniff_lines.drain(..excess);
                        }
                    }
                    EngineEvent::DaemonDisconnected => {
                        self.toasts.push("Daemon disconnected \u{2014} reconnecting\u{2026}".into());
                    }
                    EngineEvent::LabSample { interval_ms, switch_intervals, motion_counts } => {
                        self.poll_samples.push_back(interval_ms);
                        while self.poll_samples.len() > 256 { self.poll_samples.pop_front(); }
                        for iv in switch_intervals {
                            self.switch_samples.push_back(iv);
                        }
                        while self.switch_samples.len() > 256 { self.switch_samples.pop_front(); }
                        if self.cal_running {
                            self.cal_counts += motion_counts;
                        }
                    }
                    EngineEvent::ProfilesChanged(p) => { self.profiles = p; }
                    EngineEvent::WriteFinished { key, control_id, ok, message } => {
                        if ok {
                            self.staged_inflight.retain(|(k, c, _)| !(k == &key && c == &control_id));
                        } else if let Some(pos) = self.staged_inflight.iter().position(|(k, c, _)| k == &key && c == &control_id) {
                            let item = self.staged_inflight.remove(pos);
                            self.staged_writes.retain(|(k, c, _)| !(k == &item.0 && c == &item.1));
                            self.staged_writes.push(item);
                        }
                        self.toasts.push(format!("{control_id}: {message}"));
                    }
                    EngineEvent::Toast(t) => self.toasts.push(t),
                    EngineEvent::ConflictsChanged(list) => {
                        if list != self.conflicting_apps {
                            self.conflicting_apps = list;
                            self.conflict_dismissed = false;
                        }
                    }
                }
            }
        }
        if self.toasts.len() > 5 { let n = self.toasts.len() - 5; self.toasts.drain(..n); }
        changed
    }
}

pub fn setup(s: &mut AppState, waker: rune::Waker) {
    let _ = WAKER.set(Mutex::new(Some(waker.clone())));
    s.waker = Some(waker);
    if let Some(tx) = CMD_TX.get() { s.cmd_tx = Some(tx.clone()); }
    if let Some(parts) = WORKER.get() {
        s.cmd_tx = Some(parts.cmd_tx.clone());
        s.event_rx = Some(parts.event_rx.clone());
    }
}

pub fn poll(s: &mut AppState, t: f64, tx: &mut rune::Tx) -> bool {
    s.fill_lab_samples(t);
    let changed = s.poll_events();
    if s.theme_changed_pending {
        s.theme_changed_pending = false;
        if !s.settings.reduce_motion {
            tx.color_motion(rune::tok::motion::CALM);
        } else {
            tx.instant();
        }
        return true;
    }
    changed
}

pub fn pump_events<F: Fn()>(rx: &Receiver<EngineEvent>, queue: &Arc<Mutex<VecDeque<EngineEvent>>>, wake: F) {
    while let Ok(ev) = rx.try_recv() {
        if let Ok(mut q) = queue.lock() { q.push_back(ev); }
        wake();
    }
}

static CMD_TX: OnceLock<std::sync::mpsc::Sender<EngineCmd>> = OnceLock::new();

pub fn attach_cmd_tx(tx: std::sync::mpsc::Sender<EngineCmd>) {
    let _ = CMD_TX.set(tx);
}

static WAKER: OnceLock<Mutex<Option<rune::Waker>>> = OnceLock::new();

pub fn wake_from_anywhere() {
    if let Some(m) = WAKER.get() {
        if let Ok(g) = m.lock() {
            if let Some(w) = &*g { w(); }
        }
    }
}

static QUEUE: OnceLock<Arc<Mutex<VecDeque<EngineEvent>>>> = OnceLock::new();

pub fn shared_event_queue() -> Option<Arc<Mutex<VecDeque<EngineEvent>>>> {
    QUEUE.get().cloned()
}

pub fn ensure_event_queue() -> Arc<Mutex<VecDeque<EngineEvent>>> {
    QUEUE.get_or_init(|| Arc::new(Mutex::new(VecDeque::new()))).clone()
}

pub fn register_event_queue(q: Arc<Mutex<VecDeque<EngineEvent>>>) {
    let _ = QUEUE.set(q);
}
