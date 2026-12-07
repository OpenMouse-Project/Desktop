//! Explicit state machines & sub-states for AppState.
//! Follows opencode-rune explicit state machine architecture.
//! #![forbid(unsafe_code)]

use rune::TextEdit;
use rune_kit::Hsv;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevicesViewMode {
    #[default]
    Workspace,
    HomeShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastSeverity {
    #[default]
    Info,
    Ok,
    Warn,
    Bad,
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub severity: ToastSeverity,
    pub title: String,
    pub detail: Option<String>,
    pub expires_at_tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FirmwareStage {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Flashing,
    Done,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    WhatsNew,
    HelpFaq {
        expanded: Option<usize>,
    },
    DaemonStatus,
    ShareProfile {
        device_key: String,
        device_name: String,
        code: String,
    },
    PageReset {
        device_key: String,
        scope: String,
    },
    DeviceRemoveConfirm {
        device_key: String,
        name: String,
    },
    AddLocalApp {
        kind: openmouse_core::LocalAppKind,
        activation: openmouse_core::ActivationMode,
        picker_open: bool,
        running: Vec<openmouse_platform::running_apps::RunningApp>,
        error: Option<String>,
    },
    GameRequest {
        submitted_tick: Option<u64>,
        os_tab: usize,
    },
    FirmwareUpdate {
        stage: FirmwareStage,
        progress: f32,
        target_version: String,
    },
    HitsTest {
        active: bool,
        actuation_mm: f32,
        rt_mm: f32,
        samples: Vec<f32>,
        bounce_ms: f32,
    },
    CaptureDiff {
        baseline_hex: String,
        current_hex: String,
        diff_count: usize,
    },
    CommandPicker {
        target_zone: String,
        category: usize,
    },
    DeviceMenu {
        device_key: String,
    },
}


// Macro Editor state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroStepKind {
    KeyDown,
    KeyUp,
    MouseClick,
    Delay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroStep {
    pub kind: MacroStepKind,
    pub label: String,
    pub delay_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MacroLoopMode {
    #[default]
    Once,
    Repeat(u8),
    WhileHeld,
    Toggle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroSlot {
    pub name: String,
    pub loop_mode: MacroLoopMode,
    pub steps: Vec<MacroStep>,
}

#[derive(Debug, Clone)]
pub struct MacroEditorState {
    pub selected_slot: usize,
    pub recording: bool,
    pub slots: Vec<MacroSlot>,
}

impl Default for MacroEditorState {
    fn default() -> Self {
        let slots = vec![
            MacroSlot {
                name: "Quick Reload".to_string(),
                loop_mode: MacroLoopMode::Once,
                steps: vec![
                    MacroStep {
                        kind: MacroStepKind::KeyDown,
                        label: "Key R".to_string(),
                        delay_ms: 0,
                    },
                    MacroStep {
                        kind: MacroStepKind::Delay,
                        label: "Wait 50ms".to_string(),
                        delay_ms: 50,
                    },
                    MacroStep {
                        kind: MacroStepKind::KeyUp,
                        label: "Key R".to_string(),
                        delay_ms: 0,
                    },
                ],
            },
            MacroSlot {
                name: "Burst Fire".to_string(),
                loop_mode: MacroLoopMode::Repeat(3),
                steps: vec![
                    MacroStep {
                        kind: MacroStepKind::MouseClick,
                        label: "Left Click".to_string(),
                        delay_ms: 0,
                    },
                    MacroStep {
                        kind: MacroStepKind::Delay,
                        label: "Wait 30ms".to_string(),
                        delay_ms: 30,
                    },
                ],
            },
            MacroSlot {
                name: "Copy / Paste".to_string(),
                loop_mode: MacroLoopMode::Once,
                steps: vec![
                    MacroStep {
                        kind: MacroStepKind::KeyDown,
                        label: "Ctrl+C".to_string(),
                        delay_ms: 0,
                    },
                    MacroStep {
                        kind: MacroStepKind::KeyUp,
                        label: "Ctrl+C".to_string(),
                        delay_ms: 0,
                    },
                ],
            },
            MacroSlot {
                name: "Slot 4".to_string(),
                loop_mode: MacroLoopMode::Once,
                steps: vec![],
            },
        ];
        Self {
            selected_slot: 0,
            recording: false,
            slots,
        }
    }
}

// Lighting Editor state
#[derive(Debug, Clone)]
pub struct LightingEditorState {
    pub zone: usize,
    pub effect: usize,
    pub brightness: u8,
    pub speed: u8,
    pub idle_dim_mins: u8,
    pub color: Hsv,
    pub color_hex: TextEdit,
}

impl Default for LightingEditorState {
    fn default() -> Self {
        let color = Hsv::from_hex("#f97316").unwrap_or_else(|| Hsv::new(24.0, 0.91, 0.98));
        Self {
            zone: 0,
            effect: 0,
            brightness: 80,
            speed: 50,
            idle_dim_mins: 5,
            color,
            color_hex: TextEdit::new("#f97316".to_string()),
        }
    }
}

// DPI Color Popover state
#[derive(Debug, Clone)]
pub struct DpiColorPopoverState {
    pub open_stage: Option<usize>,
    pub stage_colors: Vec<String>,
    pub hsv: Hsv,
    pub hex: TextEdit,
}

impl Default for DpiColorPopoverState {
    fn default() -> Self {
        let stage_colors = vec![
            "#38bdf8".to_string(),
            "#10b981".to_string(),
            "#f97316".to_string(),
            "#a855f7".to_string(),
            "#ef4444".to_string(),
        ];
        let hsv = Hsv::from_hex("#38bdf8").unwrap_or_else(|| Hsv::new(200.0, 0.8, 0.9));
        Self {
            open_stage: None,
            stage_colors,
            hsv,
            hex: TextEdit::new("#38bdf8".to_string()),
        }
    }
}

// Keyboard Workspace state
#[derive(Debug, Clone)]
pub struct KeyboardWorkspaceState {
    pub family: String,
    pub layer: usize,
    pub selected_keys: Vec<usize>,
    pub actuation_mm: f32,
    pub rt_enabled: bool,
    pub rt_press_mm: f32,
    pub rt_release_mm: f32,
    pub deadzone_top: f32,
    pub deadzone_bot: f32,
    pub adv_mode: usize,
    pub socd_pair: (String, String),
    pub rgb_color: Hsv,
    pub rgb_hex: TextEdit,
    pub key_colors: BTreeMap<usize, String>,
    pub custom_hex: TextEdit,
    pub key_tester_log: Vec<String>,
    pub travel_hovered: Option<usize>,
    pub subtab: usize,
}

impl Default for KeyboardWorkspaceState {
    fn default() -> Self {
        let rgb_color = Hsv::from_hex("#f97316").unwrap_or_else(|| Hsv::new(24.0, 0.91, 0.98));
        Self {
            family: "via".to_string(),
            layer: 0,
            selected_keys: vec![],
            actuation_mm: 1.8,
            rt_enabled: false,
            rt_press_mm: 0.3,
            rt_release_mm: 0.3,
            deadzone_top: 0.1,
            deadzone_bot: 0.1,
            adv_mode: 0,
            socd_pair: ("A".to_string(), "D".to_string()),
            rgb_color,
            rgb_hex: TextEdit::new("#f97316".to_string()),
            key_colors: BTreeMap::new(),
            custom_hex: TextEdit::new("".to_string()),
            key_tester_log: vec![],
            travel_hovered: None,
            subtab: 0,
        }
    }
}

// Advanced & Diagnostics UI state
#[derive(Debug, Clone)]
pub struct AdvancedUiState {
    pub angle_deg: i32,
    pub sleep_mins: u32,
    pub deep_sleep_mins: u32,
    pub debounce_ms: u8,
    pub multiclick_ms: u8,
    pub dongle_led: bool,
    pub ripple: bool,
    pub angle_snap: bool,
    pub motion_sync: bool,
    pub competitive: bool,
    pub long_range: bool,
    pub left_handed: bool,
    pub reverse_scroll: bool,
    pub spdt_mode: usize,
    pub tmr_actuation_mm: f32,
    pub egg_divider: u8,
    pub smartshift_enabled: bool,
    pub smartshift_threshold: u8,
    pub free_spin: bool,
    pub expanded_sections: BTreeSet<String>,
    pub surface_cal_step: usize,
    pub diag_reads_open: bool,
    pub diag_raw_open: bool,
}

impl Default for AdvancedUiState {
    fn default() -> Self {
        Self {
            angle_deg: 0,
            sleep_mins: 5,
            deep_sleep_mins: 15,
            debounce_ms: 2,
            multiclick_ms: 50,
            dongle_led: true,
            ripple: false,
            angle_snap: false,
            motion_sync: true,
            competitive: false,
            long_range: false,
            left_handed: false,
            reverse_scroll: false,
            spdt_mode: 0,
            tmr_actuation_mm: 0.15,
            egg_divider: 2,
            smartshift_enabled: true,
            smartshift_threshold: 40,
            free_spin: false,
            expanded_sections: BTreeSet::new(),
            surface_cal_step: 0,
            diag_reads_open: false,
            diag_raw_open: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_defaults() {
        assert_eq!(DevicesViewMode::default(), DevicesViewMode::Workspace);
        assert_eq!(ToastSeverity::default(), ToastSeverity::Info);
        assert_eq!(FirmwareStage::default(), FirmwareStage::Idle);
        assert_eq!(ActiveModal::default(), ActiveModal::None);
        assert_eq!(MacroLoopMode::default(), MacroLoopMode::Once);

        let macro_state = MacroEditorState::default();
        assert_eq!(macro_state.slots.len(), 4);
        assert_eq!(macro_state.slots[0].name, "Quick Reload");

        let lighting_state = LightingEditorState::default();
        assert_eq!(lighting_state.brightness, 80);

        let dpi_state = DpiColorPopoverState::default();
        assert_eq!(dpi_state.stage_colors.len(), 5);

        let kb_state = KeyboardWorkspaceState::default();
        assert_eq!(kb_state.family, "via");
        assert_eq!(kb_state.socd_pair, ("A".to_string(), "D".to_string()));

        let adv_state = AdvancedUiState::default();
        assert_eq!(adv_state.sleep_mins, 5);
        assert_eq!(adv_state.smartshift_threshold, 40);
    }
}

// App self-update state (Settings -> Updates & System Health).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum AppUpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate { version: String },
    Available { version: String, notes: String, url: String, sha256: String, size: Option<u64> },
    Downloading { version: String },
    Applying { version: String },
    RestartReady { version: String },
    Failed { message: String },
}

impl AppUpdateState {
    pub fn is_busy(&self) -> bool {
        matches!(self, AppUpdateState::Checking | AppUpdateState::Downloading { .. } | AppUpdateState::Applying { .. })
    }
    pub fn badge_label(&self, system_package: bool) -> String {
        match self {
            AppUpdateState::Idle => "Not checked".to_string(),
            AppUpdateState::Checking => "Checking\u{2026}".to_string(),
            AppUpdateState::UpToDate { version } => format!("Up to date \u{00B7} v{version}"),
            AppUpdateState::Available { version, .. } if system_package => format!("v{version} available (Arch package)"),
            AppUpdateState::Available { version, .. } => format!("v{version} available"),
            AppUpdateState::Downloading { .. } => "Downloading\u{2026}".to_string(),
            AppUpdateState::Applying { .. } => "Installing\u{2026}".to_string(),
            AppUpdateState::RestartReady { .. } => "Restart to finish".to_string(),
            AppUpdateState::Failed { .. } => "Update failed".to_string(),
        }
    }
}

#[cfg(test)]
mod app_update_state_tests {
    use super::*;

    #[test]
    fn app_update_badge_labels() {
        assert_eq!(AppUpdateState::default().badge_label(false), "Not checked");
        assert_eq!(AppUpdateState::UpToDate { version: "2.0.0".into() }.badge_label(false), "Up to date \u{00B7} v2.0.0");
        let avail = AppUpdateState::Available { version: "2.1.0".into(), notes: String::new(), url: String::new(), sha256: String::new(), size: None };
        assert_eq!(avail.badge_label(false), "v2.1.0 available");
        assert_eq!(avail.badge_label(true), "v2.1.0 available (Arch package)");
        assert!(!avail.is_busy());
        assert!(AppUpdateState::Checking.is_busy());
        assert!(AppUpdateState::Downloading { version: "2.1.0".into() }.is_busy());
        assert!(AppUpdateState::Applying { version: "2.1.0".into() }.is_busy());
        assert_eq!(AppUpdateState::RestartReady { version: "2.1.0".into() }.badge_label(false), "Restart to finish");
    }
}
