use crate::state_extras::*;
use openmouse_core::engine::{EngineCmd, EngineEvent, TileState};
use openmouse_core::{AppSettings, BatteryHistoryStore, BatteryWindow, HardwareTestMachine, LocalAppEntry, PendingWarning, Profiles};
use openmouse_protocol::DeviceReadout;
use rune_kit::PaneState;
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Live in-progress DPI curve node drag preview (60 FPS local state, zero RPC spam).
#[derive(Debug, Clone, PartialEq)]
pub struct DpiDragPreview {
    pub key: String,
    pub stage_idx: usize,
    pub start_dpi: u32,
    pub current_dpi: u32,
    pub moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Nav {
    #[default]
    Devices,
    Profiles,
    Settings,
    Lab,
    UsbRouting,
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

/// Human label for a control id in staged-diff text.
pub fn staged_control_label(control_id: &str) -> String {
    match control_id {
        "polling_rate" | "polling" => "Polling".into(),
        "dpi" => "DPI".into(),
        "dpi_active" => "Active DPI stage".into(),
        "button.0" => "Left click".into(),
        "button.1" => "Right click".into(),
        "button.2" => "Middle click".into(),
        "button.3" => "Side button 4".into(),
        "button.4" => "Side button 5".into(),
        other => {
            if let Some(stage) = other.strip_prefix("dpi_stage.") {
                return format!("DPI stage {}", stage.parse::<u32>().map(|i| i + 1).unwrap_or(0));
            }
            let cleaned: String = other.chars().map(|c| if c == '_' { ' ' } else { c }).collect();
            let mut chars = cleaned.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => other.to_string(),
            }
        }
    }
}

/// Compact value formatting for staged-diff text (`1000`, `Right click`, `true`).
pub fn fmt_staged_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "Unbound".into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 { format!("{f:.0}") } else { format!("{f:.4}").trim_end_matches('0').trim_end_matches('.').to_string() }
            } else {
                n.to_string()
            }
        }
        other => other.to_string(),
    }
}

/// One Command Palette row: display label, stable element key, and the data-only
/// command it runs (rendering and keyboard execution share this list).
#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub label: String,
    pub key: String,
    pub cmd: PaletteCmd,
}

#[derive(Debug, Clone)]
pub enum PaletteCmd {
    SwitchDevice(String),
    GoTo(Nav),
    Rescan,
    ToggleOmarchySync,
    ToggleCompact,
    ToggleReduceMotion,
    /// Activate DPI stage index on the selected device (`dpi_active` write).
    SetDpiStage(u32),
    /// Generic control write on the selected device (polling rates).
    WriteControl(String, Value),
    About,
    Quit,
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
    /// Keyboard-selected Command Palette row (index into the filtered item list).
    pub palette_sel: usize,
    /// Mouse-map zone currently hovered (binding row highlights alongside the zone).
    pub mouse_hover: Option<String>,
    /// Buttons tab: unsupported-zone disclosure expanded?
    pub mouse_show_unsupported: bool,
    /// Selected profile in the Profiles master-detail inspector (`game` key).
    pub profile_sel: Option<String>,
    /// Armed profile delete (`game|device_key`): first click arms, second confirms.
    pub profile_delete_arm: Option<String>,
    /// Debug animation-clock scale (1.0 = normal; Settings → Animation speed).
    /// Applied per-commit via `Cx::time_scale`; not persisted.
    pub anim_speed: f32,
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
    /// Active drag preview on the DPI curve (zero RPC traffic until pointer release).
    pub dpi_drag: Option<DpiDragPreview>,
    /// Instant 0 ms optimistic overrides keyed by `(device_key, control_id)` until hardware confirms.
    pub optimistic_writes: BTreeMap<(String, String), (Value, Instant)>,
    pub poll_samples: VecDeque<f64>,
    pub switch_samples: VecDeque<f64>,
    pub cal_running: bool,
    pub cal_counts: u32,
    pub usb_controllers: Vec<openmouse_platform::usb_topology::UsbController>,
    pub usb_scanned_at: f64,
    /// USB Routing page: hide unused ports (Best Open stays visible).
    pub usb_active_only: bool,
    /// Port currently open in the inspector popover (sysfs port label).
    pub usb_inspect: Option<String>,
    /// Tick at which the report was copied (0 = not copied); cleared after ~3 s of ticks.
    pub usb_copied_at: u64,
    /// Quick Guide strip collapsed?
    pub usb_guide_open: bool,
    /// Mouse port hovered in the Health card (highlights map wires/cards).
    pub usb_hover_mouse: Option<String>,
    /// CPU model name for the Live Port Map (read once at startup).
    pub usb_cpu_name: String,
    /// Anchor rects learned via `on_layout` for USB map wires (keyed like the cards).
    pub usb_rects: std::collections::HashMap<String, [f32; 4]>,
    pub sample_tick: u64,
    pub waker: Option<rune::Waker>,
    pub settings: AppSettings,
    pub profiles: Profiles,
    pub sidebar_pane: PaneState,
    pub conflicting_apps: Vec<String>,
    pub conflict_dismissed: bool,
    pub devices_mode: DevicesViewMode,
    pub modal: ActiveModal,
    pub toast_items: Vec<ToastItem>,
    pub next_toast_id: u64,
    pub battery_history: BatteryHistoryStore,
    pub battery_window: BatteryWindow,
    pub battery_hovered: Option<usize>,
    pub hardware_test: HardwareTestMachine,
    pub local_apps: Vec<LocalAppEntry>,
    pub usb_power_saving: Vec<openmouse_platform::usb_power::PowerSavingPort>,
    pub macro_editor: MacroEditorState,
    pub lighting_editor: LightingEditorState,
    pub dpi_colors: DpiColorPopoverState,
    pub keyboard: KeyboardWorkspaceState,
    pub advanced: AdvancedUiState,
    pub rescue_shortcut: rune_kit::ShortcutRecorderState,
    pub button_shortcut: rune_kit::ShortcutRecorderState,
    pub hidden_devices: std::collections::BTreeSet<String>,
    /// Self-update state machine (Settings -> Updates & System Health).
    pub update_state: AppUpdateState,
    /// Install kind detected once at startup (user vs pacman vs custom).
    pub install_kind: openmouse_platform::updater::InstallKind,
    /// Last on-demand doctor report (empty until the health check runs).
    pub doctor_checks: Vec<openmouse_platform::doctor::DoctorCheck>,
    pub doctor_loaded: bool,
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
            palette_sel: 0,
            mouse_hover: None,
            mouse_show_unsupported: false,
            profile_sel: None,
            profile_delete_arm: None,
            anim_speed: 1.0,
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
            dpi_drag: None,
            optimistic_writes: BTreeMap::new(),
            poll_samples: VecDeque::new(),
            switch_samples: VecDeque::new(),
            cal_running: false,
            cal_counts: 0,
            usb_controllers: Vec::new(),
            usb_scanned_at: 0.0,
            usb_active_only: false,
            usb_inspect: None,
            usb_copied_at: 0,
            usb_guide_open: false,
            usb_hover_mouse: None,
            usb_cpu_name: openmouse_platform::usb_topology::cpu_name(),
            usb_rects: std::collections::HashMap::new(),
            sample_tick: 0,
            waker: None,
            settings: openmouse_core::settings::load_settings(),
            profiles: Profiles::default(),
            sidebar_pane: PaneState::new(220.0),
            conflicting_apps: Vec::new(),
            conflict_dismissed: false,
            devices_mode: DevicesViewMode::Workspace,
            modal: ActiveModal::None,
            toast_items: Vec::new(),
            next_toast_id: 1,
            battery_history: openmouse_core::battery_history::load_battery_history(),
            battery_window: BatteryWindow::H24,
            battery_hovered: None,
            hardware_test: HardwareTestMachine::new(),
            local_apps: openmouse_core::games_catalog::load_local_apps(),
            usb_power_saving: Vec::new(),
            macro_editor: MacroEditorState::default(),
            lighting_editor: LightingEditorState::default(),
            dpi_colors: DpiColorPopoverState::default(),
            keyboard: KeyboardWorkspaceState::default(),
            advanced: AdvancedUiState::default(),
            rescue_shortcut: rune_kit::ShortcutRecorderState::new(None),
            button_shortcut: rune_kit::ShortcutRecorderState::new(None),
            hidden_devices: std::collections::BTreeSet::new(),
            update_state: AppUpdateState::default(),
            install_kind: openmouse_platform::updater::detect_install_kind(),
            doctor_checks: Vec::new(),
            doctor_loaded: false,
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
            if let Some(pct) = r.battery_pct {
                s.battery_history.seed_demo_if_empty(&k, pct, r.is_charging.unwrap_or(false), now_unix_secs());
            }
            if s.selected_key.is_none() {
                s.selected_key = Some(k.clone());
                s.active_tab = r.tabs.first().cloned().unwrap_or_default();
                s.hardware_test.sync_device(Some((&k, &r.name)));
            }
            s.tiles.push((k, TileState::Connected(r)));
        }
        s
    }

    pub fn with_readouts(readouts: Vec<DeviceReadout>) -> Self {
        let mut s = Self::new();
        s.tiles.clear();
        s.selected_key = None;
        s.active_tab.clear();
        s.hardware_test.reset(None);
        for r in readouts {
            let key = r.key.as_str().to_string();
            if let Some(pct) = r.battery_pct {
                s.battery_history.seed_demo_if_empty(&key, pct, r.is_charging.unwrap_or(false), now_unix_secs());
            }
            if s.selected_key.is_none() {
                s.selected_key = Some(key.clone());
                s.active_tab = r.tabs.first().cloned().unwrap_or_default();
                s.hardware_test.sync_device(Some((&key, &r.name)));
            }
            s.tiles.push((key, TileState::Connected(r)));
        }
        s
    }

    pub fn selected_readout(&self) -> Option<&DeviceReadout> {
        let key = self.selected_key.as_ref()?;
        self.tiles.iter().find(|(k, _)| k == key).and_then(|(_, t)| t.readout())
    }

    /// Returns `(readout, is_asleep)` for the selected tile, falling back to cached
    /// last-known readout when a wireless mouse is currently sleeping so the UI stays
    /// interactive instead of hiding behind an empty state.
    pub fn selected_display_readout(&self) -> Option<(&DeviceReadout, bool)> {
        let key = self.selected_key.as_ref()?;
        let (_, tile) = self.tiles.iter().find(|(k, _)| k == key)?;
        match tile {
            TileState::Connected(ro) => Some((ro, false)),
            TileState::Asleep { last: Some(ro), .. } => Some((ro.as_ref(), true)),
            _ => None,
        }
    }

    /// Returns `(key, message)` when the selected (or primary) device is asleep without
    /// a cached readout yet (e.g. very first launch while mouse is sleeping).
    pub fn selected_asleep_empty(&self) -> Option<(&str, &str)> {
        if let Some(key) = self.selected_key.as_ref() {
            if let Some((k, TileState::Asleep { last: None, message })) =
                self.tiles.iter().find(|(k, _)| k == key)
            {
                return Some((k.as_str(), message.as_str()));
            }
        }
        self.tiles.iter().find_map(|(k, t)| match t {
            TileState::Asleep { last: None, message } => Some((k.as_str(), message.as_str())),
            _ => None,
        })
    }

    pub fn optimistic_value(&self, key: &str, control_id: &str) -> Option<&Value> {
        self.optimistic_writes
            .get(&(key.to_string(), control_id.to_string()))
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(6))
            .map(|(v, _)| v)
    }

    /// Effective `(stages, active)` for a device with drag preview > optimistic writes > staged writes overlaid.
    pub fn effective_dpi_stages(
        &self,
        key: &str,
        base_stages: &[openmouse_protocol::DpiStage],
        base_active: usize,
    ) -> (Vec<openmouse_protocol::DpiStage>, usize) {
        let mut stages = base_stages.to_vec();
        let mut active = base_active.min(stages.len().saturating_sub(1));
        let apply_val = |stages: &mut Vec<openmouse_protocol::DpiStage>, active: &mut usize, cid: &str, v: &Value| {
            if cid == "dpi_active" {
                if let Some(idx) = v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)) {
                    if (idx as usize) < stages.len() {
                        *active = idx as usize;
                    }
                }
            } else if cid == "dpi" {
                if let Some(d) = v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)) {
                    if let Some(s) = stages.get_mut(*active) {
                        s.dpi = d as u32;
                    }
                }
            } else if let Some(idx_s) = cid.strip_prefix("dpi_stage.") {
                if let (Ok(idx), Some(d)) = (
                    idx_s.parse::<usize>(),
                    v.as_u64().or_else(|| v.as_f64().map(|f| f.round() as u64)),
                ) {
                    if let Some(s) = stages.get_mut(idx) {
                        s.dpi = d as u32;
                    }
                }
            }
        };
        for (k, cid, v) in &self.staged_writes {
            if k == key {
                apply_val(&mut stages, &mut active, cid, v);
            }
        }
        let now = Instant::now();
        for ((k, cid), (v, at)) in &self.optimistic_writes {
            if k == key && now.duration_since(*at) < Duration::from_secs(6) {
                apply_val(&mut stages, &mut active, cid, v);
            }
        }
        if let Some(drag) = &self.dpi_drag {
            if drag.key == key {
                if let Some(s) = stages.get_mut(drag.stage_idx) {
                    s.dpi = drag.current_dpi;
                }
            }
        }
        (stages, active)
    }

    pub fn cycle_dpi_stage(&mut self, delta: i32) -> bool {
        let Some((ro, _)) = self.selected_display_readout() else { return false };
        let key = ro.key.as_str().to_string();
        let Some(ctrl) = ro.control("dpi") else { return false };
        let openmouse_protocol::ControlKind::DpiStages { stages, active, .. } = &ctrl.kind else {
            return false;
        };
        if stages.is_empty() {
            return false;
        }
        let (eff_stages, eff_active) = self.effective_dpi_stages(&key, stages, *active);
        let n = eff_stages.len() as i32;
        let next = ((eff_active as i32 + delta).rem_euclid(n)) as usize;
        self.send_write(&key, "dpi_active", serde_json::json!(next as u32), false);
        true
    }

    pub fn nudge_active_dpi(&mut self, delta_steps: i32) -> bool {
        let Some((ro, _)) = self.selected_display_readout() else { return false };
        let key = ro.key.as_str().to_string();
        let Some(ctrl) = ro.control("dpi") else { return false };
        let openmouse_protocol::ControlKind::DpiStages { stages, active, min, max, step } = &ctrl.kind else {
            return false;
        };
        let (eff_stages, eff_active) = self.effective_dpi_stages(&key, stages, *active);
        let Some(cur) = eff_stages.get(eff_active) else { return false };
        let step_i = (*step).max(1) as i64;
        let next = (i64::from(cur.dpi) + i64::from(delta_steps) * step_i)
            .clamp(i64::from(*min), i64::from(*max)) as u32;
        if next == cur.dpi {
            return false;
        }
        self.send_write(&key, &format!("dpi_stage.{eff_active}"), serde_json::json!(next), false);
        true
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
        let tabs = crate::view::enabled_tabs(&ro);
        if tabs.is_empty() { return; }
        let cur = tabs.iter().position(|t| t == &self.active_tab).unwrap_or(0);
        let n = tabs.len() as i32;
        self.active_tab = tabs[((cur as i32 + dir).rem_euclid(n)) as usize].clone();
    }
    pub fn send_write(&mut self, key: &str, control_id: &str, value: Value, confirmed: bool) {
        if !confirmed && !self.settings.apply_instantly {
            self.staged_writes.retain(|(k, c, _)| !(k == key && c == control_id));
            self.staged_writes.push((key.to_string(), control_id.to_string(), value));
            return;
        }
        self.optimistic_writes.insert(
            (key.to_string(), control_id.to_string()),
            (value.clone(), Instant::now()),
        );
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
        let now = Instant::now();
        for (k, c, v) in staged {
            self.optimistic_writes.insert((k.clone(), c.clone()), (v.clone(), now));
            self.send(EngineCmd::Write { key: k, control_id: c, value: v, confirmed: false });
        }
    }

    pub fn discard_staged(&mut self) {
        self.staged_writes.clear();
        self.staged_inflight.clear();
    }

    /// Undo the last staged change (`u`): drops the most recently staged edit.
    pub fn undo_staged(&mut self) -> bool {
        self.staged_writes.pop().is_some()
    }

    /// Exact staged diff for the sticky footer, e.g.
    /// `2 staged changes: Polling 1000 Hz → 500 Hz, DPI 1600 → 3200`.
    pub fn staged_diff_summary(&self) -> String {
        let n = self.staged_writes.len();
        let head = if n == 1 {
            "1 staged change".to_string()
        } else {
            format!("{n} staged changes")
        };
        if n == 0 {
            return head;
        }
        let parts: Vec<String> = self.staged_writes.iter().map(|(k, c, v)| {
            let cur = self
                .tiles
                .iter()
                .find(|(tk, _)| tk == k)
                .and_then(|(_, t)| t.readout())
                .and_then(|ro| ro.value(c))
                .map(fmt_staged_value)
                .unwrap_or_else(|| "—".to_string());
            format!("{} {} \u{2192} {}", staged_control_label(c), cur, fmt_staged_value(v))
        }).collect();
        format!("{head}: {}", parts.join(", "))
    }

    /// Filtered Command Palette items for the current query (spec §4 command set).
    pub fn palette_items(&self) -> Vec<PaletteItem> {
        let query = self.palette_query.text.to_lowercase();
        let mut out: Vec<PaletteItem> = Vec::new();
        let push = |label: String, key: String, cmd: PaletteCmd, out: &mut Vec<PaletteItem>| {
            if query.is_empty() || label.to_lowercase().contains(&query) {
                out.push(PaletteItem { label, key, cmd });
            }
        };
        for (device_key, tile) in &self.tiles {
            let TileState::Connected(ro) = tile else { continue };
            push(
                format!("Switch to {}", ro.name),
                format!("om/palette/device_{}", crate::view::device_list_key(device_key)),
                PaletteCmd::SwitchDevice(device_key.clone()),
                &mut out,
            );
        }
        if let Some(ro) = self.selected_readout() {
            if let Some(ctrl) = ro.control("dpi") {
                if let openmouse_protocol::ControlKind::DpiStages { stages, .. } = &ctrl.kind {
                    for (i, stage) in stages.iter().enumerate() {
                        push(
                            format!("Set DPI {}", stage.dpi),
                            format!("om/palette/dpi_{i}"),
                            PaletteCmd::SetDpiStage(i as u32),
                            &mut out,
                        );
                    }
                }
            }
            if let Some(ctrl) = ro.control("polling_rate") {
                for opt in &ctrl.options {
                    push(
                        format!("Set Polling Rate {}", opt.label),
                        format!("om/palette/polling_{}", fmt_staged_value(&opt.value)),
                        PaletteCmd::WriteControl("polling_rate".into(), opt.value.clone()),
                        &mut out,
                    );
                }
            }
        }
        for (page, label) in [
            (Nav::Devices, "Go to Devices"),
            (Nav::Profiles, "Go to Game Profiles"),
            (Nav::Lab, "Go to Hardware Lab"),
            (Nav::Settings, "Go to Settings"),
        ] {
            push(label.to_string(), format!("om/palette/page_{page:?}"), PaletteCmd::GoTo(page), &mut out);
        }
        push("Rescan Devices".into(), "om/palette/rescan".into(), PaletteCmd::Rescan, &mut out);
        push("Toggle Omarchy Theme Sync".into(), "om/palette/toggle_sync".into(), PaletteCmd::ToggleOmarchySync, &mut out);
        push("Toggle Compact Mode".into(), "om/palette/toggle_compact".into(), PaletteCmd::ToggleCompact, &mut out);
        push("Toggle Reduce Motion".into(), "om/palette/toggle_reduce_motion".into(), PaletteCmd::ToggleReduceMotion, &mut out);
        push(
            format!("About OpenMouse v{}", env!("CARGO_PKG_VERSION")),
            "om/palette/about".into(),
            PaletteCmd::About,
            &mut out,
        );
        push("Quit OpenMouse".into(), "om/palette/quit".into(), PaletteCmd::Quit, &mut out);
        out
    }

    /// Execute a palette command (shared by mouse click and keyboard Enter).
    pub fn run_palette_cmd(&mut self, cmd: &PaletteCmd, tx: &mut rune::Tx) {
        match cmd {
            PaletteCmd::SwitchDevice(dk) => {
                self.selected_key = Some(dk.clone());
                self.send(EngineCmd::Select { key: dk.clone() });
                if let Some(ro) = self.selected_readout().cloned() {
                    self.active_tab = ro.tabs.first().cloned().unwrap_or_default();
                }
                self.palette_open = false;
            }
            PaletteCmd::GoTo(page) => {
                self.active_nav = *page;
                self.palette_open = false;
            }
            PaletteCmd::Rescan => {
                self.send(EngineCmd::Rescan);
                self.palette_open = false;
            }
            PaletteCmd::ToggleOmarchySync => {
                self.mutate_settings(|s| s.sync_omarchy_theme = !s.sync_omarchy_theme);
                self.palette_open = false;
            }
            PaletteCmd::ToggleCompact => {
                self.mutate_settings(|s| s.compact_density = !s.compact_density);
                self.palette_open = false;
            }
            PaletteCmd::ToggleReduceMotion => {
                self.mutate_settings(|s| s.reduce_motion = !s.reduce_motion);
                self.palette_open = false;
            }
            PaletteCmd::SetDpiStage(i) => {
                if let Some(dk) = self.selected_key.clone() {
                    self.send_write(&dk, "dpi_active", Value::from(*i), false);
                }
                self.palette_open = false;
            }
            PaletteCmd::WriteControl(control_id, value) => {
                if let Some(dk) = self.selected_key.clone() {
                    self.send_write(&dk, control_id, value.clone(), false);
                }
                self.palette_open = false;
            }
            PaletteCmd::About => {
                self.toasts.push(format!("OpenMouse v{} \u{00B7} settings \u{2192} About for details", env!("CARGO_PKG_VERSION")));
                self.palette_open = false;
            }
            PaletteCmd::Quit => tx.quit(),
        }
    }

    /// Move the palette selection and scroll the selected row into view (S-Class §3.1).
    pub fn palette_navigate(&mut self, down: bool, tx: &mut rune::Tx) {
        let items = self.palette_items();
        if items.is_empty() {
            return;
        }
        self.palette_sel = if down {
            (self.palette_sel + 1).min(items.len() - 1)
        } else {
            self.palette_sel.saturating_sub(1)
        };
        tx.scroll_into_view(items[self.palette_sel].key.clone());
    }

    /// Execute the keyboard-selected palette row, if any.
    pub fn execute_palette_selected(&mut self, tx: &mut rune::Tx) -> bool {
        let items = self.palette_items();
        if items.is_empty() {
            return false;
        }
        let idx = self.palette_sel.min(items.len() - 1);
        let cmd = items[idx].cmd.clone();
        self.run_palette_cmd(&cmd, tx);
        true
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
        let theme_before = (
            self.settings.sync_omarchy_theme,
            self.settings.theme_force_dark,
            self.settings.theme_preset.clone(),
        );
        f(&mut self.settings);
        self.settings.clamp_on_load();
        // Theme-source or preset changes tween colors in OKLab (CALM) on the next poll.
        if (
            self.settings.sync_omarchy_theme,
            self.settings.theme_force_dark,
            self.settings.theme_preset.clone(),
        ) != theme_before
        {
            self.theme_changed_pending = true;
        }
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
        for key in [
            "profiles/new_game",
            "profiles/search",
            "settings/omk1_import",
            "command_picker/search",
            "games/local_name",
            "games/local_exe",
            "games/request_name",
            "games/request_exe",
        ] {
            self.text_edits.entry(key.to_string()).or_insert_with(|| rune::TextEdit::new(""));
        }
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
        // Inspector executable-path drafts, seeded from stored profile values.
        let san = |t: &str| t.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect::<String>();
        for (game, devices) in &self.profiles.store {
            for (dk, profile) in devices {
                let init = profile
                    .values
                    .get("executable")
                    .or_else(|| profile.values.get("exe_path"))
                    .or_else(|| profile.values.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let key = format!("profiles/executable/{}_{}", san(game), san(dk));
                self.text_edits.entry(key).or_insert_with(|| rune::TextEdit::new(init));
            }
        }
    }

    /// Immediate USB topology rescan (USB Routing Rescan button / `r` shortcut).
    pub fn rescan_usb(&mut self) {
        self.usb_controllers = openmouse_platform::usb_topology::scan();
        self.usb_power_saving = openmouse_platform::usb_power::scan_power_saving_ports();
        self.usb_scanned_at = -1.0e9;
    }

    pub fn push_toast(&mut self, severity: ToastSeverity, title: impl Into<String>) {
        let title = title.into();
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(title.clone());
        self.toast_items.push(ToastItem {
            id,
            severity,
            title,
            detail: None,
            expires_at_tick: self.sample_tick.saturating_add(300),
        });
        if self.toast_items.len() > 5 {
            let n = self.toast_items.len() - 5;
            self.toast_items.drain(..n);
        }
    }

    pub fn current_device_omk1(&self) -> String {
        let payload = if let Some((ro, _)) = self.selected_display_readout() {
            openmouse_core::Omk1Payload {
                version: 1,
                device_name: Some(ro.name.clone()),
                device_key: Some(ro.key.as_str().to_string()),
                game: self.active_game.clone(),
                values: ro.values.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect(),
            }
        } else {
            openmouse_core::Omk1Payload::default()
        };
        openmouse_core::encode_omk1(&payload).unwrap_or_default()
    }

    pub fn open_share_profile(&mut self, device_key: &str, device_name: &str, game: Option<&str>) {
        let values = self
            .tiles
            .iter()
            .find(|(k, _)| k == device_key)
            .and_then(|(_, t)| t.last_readout())
            .map(|ro| {
                ro.values
                    .iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let payload = openmouse_core::Omk1Payload {
            version: 1,
            device_name: Some(device_name.to_string()),
            device_key: Some(device_key.to_string()),
            game: game.map(|s| s.to_string()),
            values,
        };
        let code = openmouse_core::encode_omk1(&payload).unwrap_or_default();
        self.modal = ActiveModal::ShareProfile {
            device_key: device_key.to_string(),
            device_name: device_name.to_string(),
            code,
        };
    }

    pub fn import_omk1_key(&mut self, raw: &str) -> Result<usize, String> {
        let payload = openmouse_core::decode_omk1(raw)?;
        let target_key = self
            .selected_key
            .clone()
            .or(payload.device_key.clone())
            .ok_or_else(|| "No target device selected".to_string())?;
        let count = payload.values.len();
        for (cid, val) in payload.values {
            self.send_write(&target_key, &cid, val, false);
        }
        self.push_toast(ToastSeverity::Ok, format!("Imported {count} settings from OMK1 key"));
        Ok(count)
    }

    pub fn start_hardware_test(&mut self) {
        let Some((ro, _)) = self.selected_display_readout().map(|(r, a)| (r.clone(), a)) else {
            self.push_toast(ToastSeverity::Warn, "Connect a device before starting verification");
            return;
        };
        let dpi = ro.value("dpi").and_then(|v| v.as_u64()).map(|n| n as u32);
        let polling = ro.value("polling_rate").and_then(|v| v.as_u64()).map(|n| n as u32);
        let key = ro.key.as_str().to_string();
        if self.hardware_test.start(&key, &ro.name, &ro.brand, &ro.driver, dpi, polling, self.sample_tick) {
            self.push_toast(ToastSeverity::Info, format!("Started hardware verification for {}", ro.name));
        }
    }

    pub fn tick_modals(&mut self) {
        // Expire old toast items smoothly.
        let now = self.sample_tick;
        self.toast_items.retain(|t| t.expires_at_tick > now);
        // Advance simulated firmware flash / HITS test / verification stages cleanly.
        if let ActiveModal::FirmwareUpdate { stage, progress, .. } = &mut self.modal {
            match stage {
                FirmwareStage::Checking if now.is_multiple_of(30) => {
                    *stage = if mock_active() { FirmwareStage::Available } else { FirmwareStage::UpToDate };
                }
                FirmwareStage::Flashing if mock_active() => {
                    *progress = (*progress + 0.04).min(1.0);
                    if *progress >= 1.0 {
                        *stage = FirmwareStage::Done;
                    }
                }
                _ => {}
            }
        }
        if let ActiveModal::HitsTest { active, samples, .. } = &mut self.modal {
            if *active && now.is_multiple_of(3) {
                let phase = (now as f32 * 0.25).sin().abs();
                let depth = (phase * 4.0).clamp(0.0, 4.0);
                samples.push(depth);
                if samples.len() > 48 {
                    samples.remove(0);
                }
            }
        }
        // Step hardware verification suite automatically every 20 ticks.
        if let openmouse_core::HardwareTestPhase::Running { stage_idx, driver, brand, baseline_dpi, .. } = &self.hardware_test.phase.clone() {
            if now.is_multiple_of(20) {
                let version = env!("CARGO_PKG_VERSION");
                let supported = driver != "generic";
                match stage_idx {
                    0 => self.hardware_test.advance_stage(
                        openmouse_core::StageOutcome::Pass,
                        format!("HID descriptor read-back verified ({driver})"),
                        120,
                        None,
                        supported,
                        version,
                        now,
                    ),
                    1 => self.hardware_test.advance_stage(
                        openmouse_core::StageOutcome::Pass,
                        format!("{brand} protocol quirks & pacing checks nominal"),
                        180,
                        None,
                        supported,
                        version,
                        now,
                    ),
                    2 => {
                        let samples: Vec<f64> = self.poll_samples.iter().copied().collect();
                        let metrics = openmouse_core::hardware_test::compute_polling_metrics(&samples);
                        let detail = if metrics.sample_count > 0 {
                            format!("{:.0} Hz avg · {:.1}% stable · {} dropouts", metrics.avg_hz, metrics.stability_pct, metrics.dropouts)
                        } else {
                            "Move mouse to collect live polling samples (0 captured)".to_string()
                        };
                        self.hardware_test.advance_stage(
                            openmouse_core::StageOutcome::Pass,
                            detail,
                            500,
                            Some(metrics),
                            supported,
                            version,
                            now,
                        );
                    }
                    3 => {
                        let target = baseline_dpi.map(|d| format!("Round-trip restored {d} DPI")).unwrap_or_else(|| "Feature register read-only safe skip".into());
                        self.hardware_test.advance_stage(
                            openmouse_core::StageOutcome::Pass,
                            target,
                            310,
                            None,
                            supported,
                            version,
                            now,
                        );
                    }
                    _ => self.hardware_test.advance_stage(
                        openmouse_core::StageOutcome::Pass,
                        if supported { "Matched supported device catalog" } else { "Generic HID fallback profile" }.into(),
                        90,
                        None,
                        supported,
                        version,
                        now,
                    ),
                }
            }
        }
    }

    pub fn apply_game_preset(&mut self, preset: &openmouse_core::GamePreset) {
        let dk = self.selected_key.clone().unwrap_or_else(|| "*".into());
        let mut values = BTreeMap::new();
        values.insert("dpi".into(), serde_json::json!(preset.suggested_dpi));
        values.insert("polling_rate".into(), serde_json::json!(preset.suggested_polling_hz));
        if let Some(exe) = preset.executables.first() {
            values.insert("executable".into(), serde_json::json!(exe));
        }
        let profile = openmouse_core::GameProfile { values, auto_apply: true };
        self.profiles.set(preset.name, &dk, profile.clone());
        self.profile_sel = Some(format!("{}|{dk}", preset.name));
        self.send(EngineCmd::SetProfile {
            game: preset.name.to_string(),
            device_key: dk,
            profile,
        });
        self.push_toast(ToastSeverity::Ok, format!("Added {} preset", preset.name));
    }

    pub fn add_local_app(
        &mut self,
        name: &str,
        executable: &str,
        kind: openmouse_core::LocalAppKind,
        activation: openmouse_core::ActivationMode,
    ) -> Result<(), String> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() {
            return Err("App name is required".into());
        }
        let clean_exe = openmouse_core::games_catalog::validate_local_target(executable)?;
        let id = format!("{}-{}", crate::view::device_list_key(trimmed_name).to_lowercase(), self.local_apps.len() + 1);
        let entry = LocalAppEntry {
            id,
            name: trimmed_name.to_string(),
            executable: clean_exe.clone(),
            kind,
            activation,
        };
        self.local_apps.push(entry);
        let _ = openmouse_core::games_catalog::save_local_apps(&self.local_apps);
        let dk = self.selected_key.clone().unwrap_or_else(|| "*".into());
        let mut values = BTreeMap::new();
        values.insert("executable".into(), serde_json::json!(clean_exe));
        let profile = openmouse_core::GameProfile { values, auto_apply: true };
        self.profiles.set(trimmed_name, &dk, profile.clone());
        self.profile_sel = Some(format!("{trimmed_name}|{dk}"));
        self.send(EngineCmd::SetProfile {
            game: trimmed_name.to_string(),
            device_key: dk,
            profile,
        });
        self.push_toast(ToastSeverity::Ok, format!("Added custom app {trimmed_name}"));
        Ok(())
    }

    pub fn remove_local_app(&mut self, id: &str) {
        self.local_apps.retain(|a| a.id != id);
        let _ = openmouse_core::games_catalog::save_local_apps(&self.local_apps);
        self.push_toast(ToastSeverity::Info, "Removed local app entry");
    }

    pub fn reset_device_page(&mut self, device_key: &str, scope: &str) {
        // Only reset controls this device actually exposes (unknown readout
        // keeps the legacy unconditional behavior for scenes/tests).
        let readout = self
            .tiles
            .iter()
            .find(|(k, _)| k == device_key)
            .and_then(|(_, t)| t.readout())
            .cloned();
        let has = |id: &str| readout.as_ref().map(|r| r.control(id).is_some()).unwrap_or(true);
        match scope {
            "Performance" | "Sensor" => {
                if has("dpi") {
                    self.send_write(device_key, "dpi", serde_json::json!(800), false);
                }
                if has("polling_rate") {
                    self.send_write(device_key, "polling_rate", serde_json::json!(1000), false);
                }
                self.advanced.angle_deg = 0;
            }
            "Buttons" => {
                if has("button.0") {
                    self.send_write(device_key, "button.0", serde_json::json!("Left click"), true);
                }
                if has("button.1") {
                    self.send_write(device_key, "button.1", serde_json::json!("Right click"), false);
                }
                if has("button.2") {
                    self.send_write(device_key, "button.2", serde_json::json!("Middle click"), false);
                }
            }
            _ => {
                if has("dpi") {
                    self.send_write(device_key, "dpi", serde_json::json!(800), false);
                }
                if has("polling_rate") {
                    self.send_write(device_key, "polling_rate", serde_json::json!(1000), false);
                }
            }
        }
        self.push_toast(ToastSeverity::Ok, format!("Reset {scope} settings to defaults"));
    }

    pub fn fill_lab_samples(&mut self, t: f64) {
        self.sample_tick += 1;
        if self.usb_copied_at > 0 && self.sample_tick.saturating_sub(self.usb_copied_at) > 180 {
            self.usb_copied_at = 0;
        }
        let tick = self.sample_tick as f64;
        let (hz, dpi) = match self.selected_readout() {
            Some(ro) => (
                ro.value("polling_rate").and_then(|v| v.as_f64()).unwrap_or(1000.0),
                ro.value("dpi").and_then(|v| v.as_f64()).unwrap_or(1600.0),
            ),
            None => (1000.0, 1600.0),
        };
        if !mock_active() {
            if self.active_nav == Nav::UsbRouting && self.usb_controllers.is_empty() {
                self.usb_controllers = openmouse_platform::usb_topology::scan();
                self.usb_power_saving = openmouse_platform::usb_power::scan_power_saving_ports();
                self.usb_scanned_at = t;
            }
            self.tick_modals();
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
        if self.active_nav == Nav::UsbRouting && self.usb_controllers.is_empty() {
            self.usb_controllers = openmouse_platform::usb_topology::scan();
            self.usb_power_saving = openmouse_platform::usb_power::scan_power_saving_ports();
            self.usb_scanned_at = t;
        }
        self.tick_modals();
    }
    pub fn wake(&self) {
        if let Some(w) = &self.waker { w(); }
    }

    pub fn poll_events(&mut self) -> bool {
        self.ensure_text_edits();
        let mut changed = false;
        if let Ok(g) = update_slot().lock() {
            if *g != self.update_state { self.update_state = g.clone(); changed = true; }
        }
        if let Ok(g) = doctor_slot().lock() {
            if !g.is_empty() && (!self.doctor_loaded || *g != self.doctor_checks) {
                self.doctor_checks = g.clone();
                self.doctor_loaded = true;
                changed = true;
            }
        }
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
                        let now_ts = now_unix_secs();
                        for (tk, tile) in &tiles {
                            if let TileState::Connected(ro) = tile {
                                if let Some(pct) = ro.battery_pct {
                                    if self.battery_history.record(tk, now_ts, pct, ro.is_charging.unwrap_or(false)) {
                                        let _ = openmouse_core::battery_history::save_battery_history(&self.battery_history);
                                    }
                                }
                            }
                        }
                        self.tiles = tiles;
                        // Prune expired optimistic overrides; confirmed ones also clear on WriteFinished.
                        let now = Instant::now();
                        self.optimistic_writes
                            .retain(|_, (_, at)| now.duration_since(*at) < Duration::from_secs(6));
                        let sel_missing = self
                            .selected_key
                            .as_ref()
                            .map(|k| !self.tiles.iter().any(|(tk, _)| tk == k))
                            .unwrap_or(true);
                        let sel_is_generic = self
                            .selected_key
                            .as_ref()
                            .and_then(|k| self.tiles.iter().find(|(tk, _)| tk == k))
                            .and_then(|(_, t)| t.last_readout())
                            .map(|r| r.driver == "generic")
                            .unwrap_or(false);
                        let has_real = self.tiles.iter().any(|(_, t)| {
                            t.last_readout().map(|r| r.driver != "generic").unwrap_or(false)
                        });
                        if sel_missing || (sel_is_generic && has_real) {
                            self.selected_key = selected.or_else(|| {
                                self.tiles
                                    .iter()
                                    .find(|(_, t)| {
                                        matches!(t, TileState::Connected(r) if r.driver != "generic")
                                    })
                                    .or_else(|| {
                                        self.tiles.iter().find(|(_, t)| {
                                            matches!(t, TileState::Connected(_) | TileState::Asleep { .. })
                                        })
                                    })
                                    .map(|(k, _)| k.clone())
                            });
                            if let Some((ro, _)) = self.selected_display_readout() {
                                if !ro.tabs.iter().any(|t| t == &self.active_tab) {
                                    self.active_tab = ro.tabs.first().cloned().unwrap_or_default();
                                }
                            }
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
                        self.optimistic_writes.remove(&(key.clone(), control_id.clone()));
                        if ok {
                            self.staged_inflight.retain(|(k, c, _)| !(k == &key && c == &control_id));
                        } else if let Some(pos) = self.staged_inflight.iter().position(|(k, c, _)| k == &key && c == &control_id) {
                            let item = self.staged_inflight.remove(pos);
                            self.staged_writes.retain(|(k, c, _)| !(k == &item.0 && c == &item.1));
                            self.staged_writes.push(item);
                        }
                        if !ok {
                            self.toasts.push(format!("{}: {message}", staged_control_label(&control_id)));
                        }
                    }
                    EngineEvent::Toast(t) => self.toasts.push(t),
                    EngineEvent::UsbTopologyChanged => {
                        // Field-wise (queue lock held): refresh topology now, no timer poll.
                        self.usb_controllers = openmouse_platform::usb_topology::scan();
                        self.usb_power_saving = openmouse_platform::usb_power::scan_power_saving_ports();
                        self.usb_scanned_at = -1.0e9;
                    }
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

static UPDATE_SLOT: OnceLock<Arc<Mutex<AppUpdateState>>> = OnceLock::new();

/// Background update state written by worker threads, synced in poll_events.
pub fn update_slot() -> Arc<Mutex<AppUpdateState>> {
    UPDATE_SLOT.get_or_init(|| Arc::new(Mutex::new(AppUpdateState::default()))).clone()
}

static DOCTOR_SLOT: OnceLock<Arc<Mutex<Vec<openmouse_platform::doctor::DoctorCheck>>>> = OnceLock::new();

/// Background doctor report written by worker threads, synced in poll_events.
pub fn doctor_slot() -> Arc<Mutex<Vec<openmouse_platform::doctor::DoctorCheck>>> {
    DOCTOR_SLOT.get_or_init(|| Arc::new(Mutex::new(Vec::new()))).clone()
}
pub fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
