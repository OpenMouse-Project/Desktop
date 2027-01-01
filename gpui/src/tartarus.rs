//! Native Razer Tartarus V2 (1532:022b) 20-key + thumb + 8-way D-pad + scroll
//! wheel profile manager, side Profile LED sync, and Linux evdev/uinput remapper.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const RAZER_VID: u16 = 0x1532;
pub const TARTARUS_V2_PID: u16 = 0x022b;
pub const GAME_PROFILE_CONTROL_ID: &str = "tartarus.profile";
pub const GAME_KEYMAP_CONTROL_ID: &str = "tartarus.game_keymap";

// Linux evdev keycodes sent by Razer Tartarus V2 in factory layout
pub const EV_KEY_1: u16 = 2;
pub const EV_KEY_2: u16 = 3;
pub const EV_KEY_3: u16 = 4;
pub const EV_KEY_4: u16 = 5;
pub const EV_KEY_5: u16 = 6;
pub const EV_KEY_TAB: u16 = 15;
pub const EV_KEY_Q: u16 = 16;
pub const EV_KEY_W: u16 = 17;
pub const EV_KEY_E: u16 = 18;
pub const EV_KEY_R: u16 = 19;
pub const EV_KEY_CAPSLOCK: u16 = 58;
pub const EV_KEY_A: u16 = 30;
pub const EV_KEY_S: u16 = 31;
pub const EV_KEY_D: u16 = 32;
pub const EV_KEY_F: u16 = 33;
pub const EV_KEY_LEFTSHIFT: u16 = 42;
pub const EV_KEY_Z: u16 = 44;
pub const EV_KEY_X: u16 = 45;
pub const EV_KEY_C: u16 = 46;
pub const EV_KEY_SPACE: u16 = 57;
pub const EV_KEY_LEFTALT: u16 = 56;
pub const EV_KEY_LEFTCTRL: u16 = 29;
pub const EV_KEY_LEFTMETA: u16 = 125;
pub const EV_KEY_UP: u16 = 103;
pub const EV_KEY_LEFT: u16 = 105;
pub const EV_KEY_RIGHT: u16 = 106;
pub const EV_KEY_DOWN: u16 = 108;

pub const EV_BTN_LEFT: u16 = 0x110;
pub const EV_BTN_RIGHT: u16 = 0x111;
pub const EV_BTN_MIDDLE: u16 = 0x112;
pub const EV_BTN_SIDE: u16 = 0x113;
pub const EV_BTN_EXTRA: u16 = 0x114;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TartarusKeySpec {
    pub id: &'static str,
    pub badge: &'static str,
    pub default_label: &'static str,
    pub default_code: Option<u16>,
    pub scroll_delta: Option<i32>,
}

/// All 28 physical inputs on the Razer Tartarus V2:
/// - Keys 01..19 in the 4x5 main grid (+ scroll wheel in bottom-right)
/// - Key 20 (thumb paddle below D-pad)
/// - Thumb key (Alt above D-pad)
/// - 8-way D-pad (Up / Down / Left / Right)
/// - Scroll wheel (Up / Click / Down)
pub const TARTARUS_KEYS: &[TartarusKeySpec] = &[
    // Row 1
    TartarusKeySpec { id: "k01", badge: "01", default_label: "1", default_code: Some(EV_KEY_1), scroll_delta: None },
    TartarusKeySpec { id: "k02", badge: "02", default_label: "2", default_code: Some(EV_KEY_2), scroll_delta: None },
    TartarusKeySpec { id: "k03", badge: "03", default_label: "3", default_code: Some(EV_KEY_3), scroll_delta: None },
    TartarusKeySpec { id: "k04", badge: "04", default_label: "4", default_code: Some(EV_KEY_4), scroll_delta: None },
    TartarusKeySpec { id: "k05", badge: "05", default_label: "5", default_code: Some(EV_KEY_5), scroll_delta: None },
    // Row 2
    TartarusKeySpec { id: "k06", badge: "06", default_label: "Tab", default_code: Some(EV_KEY_TAB), scroll_delta: None },
    TartarusKeySpec { id: "k07", badge: "07", default_label: "Q", default_code: Some(EV_KEY_Q), scroll_delta: None },
    TartarusKeySpec { id: "k08", badge: "08", default_label: "W", default_code: Some(EV_KEY_W), scroll_delta: None },
    TartarusKeySpec { id: "k09", badge: "09", default_label: "E", default_code: Some(EV_KEY_E), scroll_delta: None },
    TartarusKeySpec { id: "k10", badge: "10", default_label: "R", default_code: Some(EV_KEY_R), scroll_delta: None },
    // Row 3
    TartarusKeySpec { id: "k11", badge: "11", default_label: "Caps", default_code: Some(EV_KEY_CAPSLOCK), scroll_delta: None },
    TartarusKeySpec { id: "k12", badge: "12", default_label: "A", default_code: Some(EV_KEY_A), scroll_delta: None },
    TartarusKeySpec { id: "k13", badge: "13", default_label: "S", default_code: Some(EV_KEY_S), scroll_delta: None },
    TartarusKeySpec { id: "k14", badge: "14", default_label: "D", default_code: Some(EV_KEY_D), scroll_delta: None },
    TartarusKeySpec { id: "k15", badge: "15", default_label: "F", default_code: Some(EV_KEY_F), scroll_delta: None },
    // Row 4
    TartarusKeySpec { id: "k16", badge: "16", default_label: "LShift", default_code: Some(EV_KEY_LEFTSHIFT), scroll_delta: None },
    TartarusKeySpec { id: "k17", badge: "17", default_label: "Z", default_code: Some(EV_KEY_Z), scroll_delta: None },
    TartarusKeySpec { id: "k18", badge: "18", default_label: "X", default_code: Some(EV_KEY_X), scroll_delta: None },
    TartarusKeySpec { id: "k19", badge: "19", default_label: "C", default_code: Some(EV_KEY_C), scroll_delta: None },
    // Thumb paddle (20) & thumb button above D-pad
    TartarusKeySpec { id: "k20", badge: "20", default_label: "Space", default_code: Some(EV_KEY_SPACE), scroll_delta: None },
    TartarusKeySpec { id: "thumb", badge: "Thumb", default_label: "LAlt", default_code: Some(EV_KEY_LEFTALT), scroll_delta: None },
    // 8-way D-Pad
    TartarusKeySpec { id: "dpad_up", badge: "D-Up", default_label: "Up", default_code: Some(EV_KEY_UP), scroll_delta: None },
    TartarusKeySpec { id: "dpad_down", badge: "D-Dn", default_label: "Down", default_code: Some(EV_KEY_DOWN), scroll_delta: None },
    TartarusKeySpec { id: "dpad_left", badge: "D-Lt", default_label: "Left", default_code: Some(EV_KEY_LEFT), scroll_delta: None },
    TartarusKeySpec { id: "dpad_right", badge: "D-Rt", default_label: "Right", default_code: Some(EV_KEY_RIGHT), scroll_delta: None },
    // Scroll wheel
    TartarusKeySpec { id: "wheel_up", badge: "Whl ↑", default_label: "Scr ↑", default_code: None, scroll_delta: Some(1) },
    TartarusKeySpec { id: "wheel_click", badge: "Whl ●", default_label: "Mid", default_code: Some(EV_BTN_MIDDLE), scroll_delta: None },
    TartarusKeySpec { id: "wheel_down", badge: "Whl ↓", default_label: "Scr ↓", default_code: None, scroll_delta: Some(-1) },
];

pub fn key_spec(id: &str) -> Option<&'static TartarusKeySpec> {
    TARTARUS_KEYS.iter().find(|k| k.id == id)
}

pub fn key_spec_by_code(code: u16) -> Option<&'static TartarusKeySpec> {
    TARTARUS_KEYS.iter().find(|k| k.default_code == Some(code))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChoice {
    pub code: u16,
    pub label: &'static str,
    pub group: &'static str,
}

pub const KEY_CATALOG: &[KeyChoice] = &[
    // Letters
    KeyChoice { code: 30, label: "A", group: "Letters" },
    KeyChoice { code: 48, label: "B", group: "Letters" },
    KeyChoice { code: 46, label: "C", group: "Letters" },
    KeyChoice { code: 32, label: "D", group: "Letters" },
    KeyChoice { code: 18, label: "E", group: "Letters" },
    KeyChoice { code: 33, label: "F", group: "Letters" },
    KeyChoice { code: 34, label: "G", group: "Letters" },
    KeyChoice { code: 35, label: "H", group: "Letters" },
    KeyChoice { code: 23, label: "I", group: "Letters" },
    KeyChoice { code: 36, label: "J", group: "Letters" },
    KeyChoice { code: 37, label: "K", group: "Letters" },
    KeyChoice { code: 38, label: "L", group: "Letters" },
    KeyChoice { code: 50, label: "M", group: "Letters" },
    KeyChoice { code: 49, label: "N", group: "Letters" },
    KeyChoice { code: 24, label: "O", group: "Letters" },
    KeyChoice { code: 25, label: "P", group: "Letters" },
    KeyChoice { code: 16, label: "Q", group: "Letters" },
    KeyChoice { code: 19, label: "R", group: "Letters" },
    KeyChoice { code: 31, label: "S", group: "Letters" },
    KeyChoice { code: 20, label: "T", group: "Letters" },
    KeyChoice { code: 22, label: "U", group: "Letters" },
    KeyChoice { code: 47, label: "V", group: "Letters" },
    KeyChoice { code: 17, label: "W", group: "Letters" },
    KeyChoice { code: 45, label: "X", group: "Letters" },
    KeyChoice { code: 21, label: "Y", group: "Letters" },
    KeyChoice { code: 44, label: "Z", group: "Letters" },
    // Numbers
    KeyChoice { code: 2, label: "1", group: "Numbers" },
    KeyChoice { code: 3, label: "2", group: "Numbers" },
    KeyChoice { code: 4, label: "3", group: "Numbers" },
    KeyChoice { code: 5, label: "4", group: "Numbers" },
    KeyChoice { code: 6, label: "5", group: "Numbers" },
    KeyChoice { code: 7, label: "6", group: "Numbers" },
    KeyChoice { code: 8, label: "7", group: "Numbers" },
    KeyChoice { code: 9, label: "8", group: "Numbers" },
    KeyChoice { code: 10, label: "9", group: "Numbers" },
    KeyChoice { code: 11, label: "0", group: "Numbers" },
    KeyChoice { code: 12, label: "-", group: "Numbers" },
    KeyChoice { code: 13, label: "=", group: "Numbers" },
    // Function
    KeyChoice { code: 59, label: "F1", group: "Function" },
    KeyChoice { code: 60, label: "F2", group: "Function" },
    KeyChoice { code: 61, label: "F3", group: "Function" },
    KeyChoice { code: 62, label: "F4", group: "Function" },
    KeyChoice { code: 63, label: "F5", group: "Function" },
    KeyChoice { code: 64, label: "F6", group: "Function" },
    KeyChoice { code: 65, label: "F7", group: "Function" },
    KeyChoice { code: 66, label: "F8", group: "Function" },
    KeyChoice { code: 67, label: "F9", group: "Function" },
    KeyChoice { code: 68, label: "F10", group: "Function" },
    KeyChoice { code: 87, label: "F11", group: "Function" },
    KeyChoice { code: 88, label: "F12", group: "Function" },
    // Special & Modifiers
    KeyChoice { code: 1, label: "Esc", group: "Special" },
    KeyChoice { code: 15, label: "Tab", group: "Special" },
    KeyChoice { code: 58, label: "Caps", group: "Special" },
    KeyChoice { code: 42, label: "LShift", group: "Special" },
    KeyChoice { code: 54, label: "RShift", group: "Special" },
    KeyChoice { code: 29, label: "LCtrl", group: "Special" },
    KeyChoice { code: 97, label: "RCtrl", group: "Special" },
    KeyChoice { code: 56, label: "LAlt", group: "Special" },
    KeyChoice { code: 100, label: "RAlt", group: "Special" },
    KeyChoice { code: 125, label: "Super", group: "Special" },
    KeyChoice { code: 57, label: "Space", group: "Special" },
    KeyChoice { code: 28, label: "Enter", group: "Special" },
    KeyChoice { code: 14, label: "Bksp", group: "Special" },
    KeyChoice { code: 41, label: "`", group: "Special" },
    // Navigation
    KeyChoice { code: 103, label: "Up", group: "Navigation" },
    KeyChoice { code: 108, label: "Down", group: "Navigation" },
    KeyChoice { code: 105, label: "Left", group: "Navigation" },
    KeyChoice { code: 106, label: "Right", group: "Navigation" },
    KeyChoice { code: 110, label: "Ins", group: "Navigation" },
    KeyChoice { code: 111, label: "Del", group: "Navigation" },
    KeyChoice { code: 102, label: "Home", group: "Navigation" },
    KeyChoice { code: 107, label: "End", group: "Navigation" },
    KeyChoice { code: 104, label: "PgUp", group: "Navigation" },
    KeyChoice { code: 109, label: "PgDn", group: "Navigation" },
    // Numpad
    KeyChoice { code: 79, label: "Num1", group: "Numpad" },
    KeyChoice { code: 80, label: "Num2", group: "Numpad" },
    KeyChoice { code: 81, label: "Num3", group: "Numpad" },
    KeyChoice { code: 75, label: "Num4", group: "Numpad" },
    KeyChoice { code: 76, label: "Num5", group: "Numpad" },
    KeyChoice { code: 77, label: "Num6", group: "Numpad" },
    KeyChoice { code: 71, label: "Num7", group: "Numpad" },
    KeyChoice { code: 72, label: "Num8", group: "Numpad" },
    KeyChoice { code: 73, label: "Num9", group: "Numpad" },
    KeyChoice { code: 82, label: "Num0", group: "Numpad" },
    // Media
    KeyChoice { code: 113, label: "Mute", group: "Media" },
    KeyChoice { code: 114, label: "Vol-", group: "Media" },
    KeyChoice { code: 115, label: "Vol+", group: "Media" },
    KeyChoice { code: 164, label: "Play", group: "Media" },
    KeyChoice { code: 163, label: "Next", group: "Media" },
    KeyChoice { code: 165, label: "Prev", group: "Media" },
];

pub fn evdev_key_label(code: u16) -> String {
    if let Some(k) = KEY_CATALOG.iter().find(|k| k.code == code) {
        return k.label.to_string();
    }
    format!("Key#{code}")
}

/// Maps a Linux evdev keycode to the key name expected by OpenMouse's shared
/// macro library (`crate::macro_runner::keymap::usage_of`).
pub fn evdev_code_to_macro_key(code: u16) -> Option<&'static str> {
    match code {
        1 => Some("Escape"),
        2 => Some("1"),
        3 => Some("2"),
        4 => Some("3"),
        5 => Some("4"),
        6 => Some("5"),
        7 => Some("6"),
        8 => Some("7"),
        9 => Some("8"),
        10 => Some("9"),
        11 => Some("0"),
        12 => Some("Minus"),
        13 => Some("Equal"),
        14 => Some("Backspace"),
        15 => Some("Tab"),
        16 => Some("Q"),
        17 => Some("W"),
        18 => Some("E"),
        19 => Some("R"),
        20 => Some("T"),
        21 => Some("Y"),
        22 => Some("U"),
        23 => Some("I"),
        24 => Some("O"),
        25 => Some("P"),
        28 => Some("Enter"),
        29 | 97 => Some("Ctrl"),
        30 => Some("A"),
        31 => Some("S"),
        32 => Some("D"),
        33 => Some("F"),
        34 => Some("G"),
        35 => Some("H"),
        36 => Some("J"),
        37 => Some("K"),
        38 => Some("L"),
        41 => Some("Backquote"),
        42 | 54 => Some("Shift"),
        44 => Some("Z"),
        45 => Some("X"),
        46 => Some("C"),
        47 => Some("V"),
        48 => Some("B"),
        49 => Some("N"),
        50 => Some("M"),
        56 | 100 => Some("Alt"),
        57 => Some("Space"),
        58 => Some("CapsLock"),
        59 => Some("F1"),
        60 => Some("F2"),
        61 => Some("F3"),
        62 => Some("F4"),
        63 => Some("F5"),
        64 => Some("F6"),
        65 => Some("F7"),
        66 => Some("F8"),
        67 => Some("F9"),
        68 => Some("F10"),
        87 => Some("F11"),
        88 => Some("F12"),
        102 => Some("Home"),
        103 => Some("ArrowUp"),
        104 => Some("PageUp"),
        105 => Some("ArrowLeft"),
        106 => Some("ArrowRight"),
        107 => Some("End"),
        108 => Some("ArrowDown"),
        109 => Some("PageDown"),
        110 => Some("Insert"),
        111 => Some("Delete"),
        125 => Some("Win"),
        _ => None,
    }
}

pub fn list_library_macros() -> Vec<crate::macro_runner::library::SavedMacro> {
    crate::macro_runner::library::Library::load().macros().to_vec()
}

pub fn delete_library_macro(id: u64) {
    let mut lib = crate::macro_runner::library::Library::load();
    lib.remove(id);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacroDraftStep {
    Combo {
        modifiers: Vec<String>,
        key: String,
        delay_ms: u32,
    },
    Pause {
        delay_ms: u32,
    },
}

impl MacroDraftStep {
    pub fn display_label(&self) -> String {
        match self {
            Self::Combo { modifiers, key, delay_ms } => {
                let combo = if modifiers.is_empty() {
                    key.clone()
                } else {
                    format!("{}+{key}", modifiers.join("+"))
                };
                format!("{combo} · {delay_ms}ms")
            }
            Self::Pause { delay_ms } => format!("Wait {delay_ms}ms"),
        }
    }

    pub fn short_key(&self) -> String {
        match self {
            Self::Combo { modifiers, key, .. } => {
                if modifiers.is_empty() {
                    key.clone()
                } else {
                    format!("{}+{key}", modifiers.join("+"))
                }
            }
            Self::Pause { delay_ms } => format!("{delay_ms}ms"),
        }
    }
}

pub fn save_recorded_macro(
    name: &str,
    mode: crate::macro_runner::player::Mode,
    draft: &[MacroDraftStep],
) -> Result<(u64, String), String> {
    if draft.is_empty() {
        return Err("Press at least one key in the recorder box first.".into());
    }
    let mut steps = Vec::with_capacity(draft.len() * 3);
    for (i, item) in draft.iter().enumerate() {
        let is_last = i + 1 == draft.len();
        match item {
            MacroDraftStep::Pause { delay_ms } => {
                steps.push(crate::macro_runner::player::Step {
                    key: crate::macro_runner::player::PAUSE.to_string(),
                    down: false,
                    delay: (*delay_ms).max(10),
                });
            }
            MacroDraftStep::Combo { modifiers, key, delay_ms } => {
                if crate::macro_runner::keymap::usage_of(key).is_none() {
                    return Err(format!("Key '{key}' cannot be played in a macro."));
                }
                for m in modifiers {
                    if crate::macro_runner::keymap::usage_of(m).is_none() {
                        return Err(format!("Modifier '{m}' cannot be played in a macro."));
                    }
                    steps.push(crate::macro_runner::player::Step { key: m.clone(), down: true, delay: 0 });
                }
                let gap = if !is_last || !matches!(mode, crate::macro_runner::player::Mode::Once) {
                    (*delay_ms).max(10)
                } else {
                    0
                };
                steps.push(crate::macro_runner::player::Step { key: key.clone(), down: true, delay: 20 });
                if modifiers.is_empty() {
                    steps.push(crate::macro_runner::player::Step { key: key.clone(), down: false, delay: gap });
                } else {
                    steps.push(crate::macro_runner::player::Step { key: key.clone(), down: false, delay: 0 });
                    for (mi, m) in modifiers.iter().rev().enumerate() {
                        let d = if mi + 1 == modifiers.len() { gap } else { 0 };
                        steps.push(crate::macro_runner::player::Step { key: m.clone(), down: false, delay: d });
                    }
                }
            }
        }
    }
    let clean_name = name.trim();
    let final_name = if clean_name.is_empty() {
        let seq: Vec<String> = draft
            .iter()
            .filter(|s| matches!(s, MacroDraftStep::Combo { .. }))
            .take(4)
            .map(MacroDraftStep::short_key)
            .collect();
        let suffix = if draft.len() > 4 { "…" } else { "" };
        if seq.is_empty() {
            "Tartarus Macro".to_string()
        } else {
            format!("Tartarus: {}{suffix}", seq.join("→"))
        }
    } else {
        clean_name.to_string()
    };
    let body = crate::macro_runner::TakeoverMacro {
        steps,
        mode,
        hold: Vec::new(),
        release: Vec::new(),
    };
    let mut lib = crate::macro_runner::library::Library::load();
    let id = lib.put(None, &final_name, body);
    Ok((id, final_name))
}

pub fn mouse_button_label(code: u16) -> &'static str {
    match code {
        EV_BTN_LEFT => "LMB",
        EV_BTN_RIGHT => "RMB",
        EV_BTN_MIDDLE => "MMB",
        EV_BTN_SIDE => "Mouse Back",
        EV_BTN_EXTRA => "Mouse Fwd",
        _ => "Mouse",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileLedColor {
    Red,
    Green,
    Blue,
    #[serde(other)]
    Off,
}

impl ProfileLedColor {
    pub const ALL: [Self; 4] = [
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Off => "Off",
        }
    }

    pub fn rgb_bits(self) -> (bool, bool, bool) {
        match self {
            Self::Red => (true, false, false),
            Self::Green => (false, true, false),
            Self::Blue => (false, false, true),
            Self::Off => (false, false, false),
        }
    }

    pub fn hex_u32(self) -> u32 {
        match self {
            Self::Red => 0xef4444,
            Self::Green => 0x22c55e,
            Self::Blue => 0x3b82f6,
            Self::Off => 0x52525b,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TartarusAction {
    #[default]
    Default,
    Key {
        code: u16,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    MouseButton {
        code: u16,
    },
    MouseWheel {
        delta: i32,
    },
    Repeat {
        code: u16,
        interval_ms: u32,
    },
    Macro {
        macro_id: u64,
        name: String,
    },
    SwitchProfile {
        index: usize,
    },
    CycleProfile,
    Disabled,
}

impl TartarusAction {
    pub fn short_label(&self, default_label: &str) -> String {
        match self {
            Self::Default => default_label.to_string(),
            Self::Key { code, ctrl, shift, alt, meta } => {
                let mut parts: Vec<String> = Vec::new();
                if *ctrl { parts.push("C".into()); }
                if *shift { parts.push("S".into()); }
                if *alt { parts.push("A".into()); }
                if *meta { parts.push("M".into()); }
                let k = evdev_key_label(*code);
                if parts.is_empty() {
                    k
                } else {
                    format!("{}+{k}", parts.join("+"))
                }
            }
            Self::MouseButton { code } => match *code {
                EV_BTN_LEFT => "LMB".into(),
                EV_BTN_RIGHT => "RMB".into(),
                EV_BTN_MIDDLE => "MMB".into(),
                EV_BTN_SIDE => "Back".into(),
                EV_BTN_EXTRA => "Fwd".into(),
                _ => "Mouse".into(),
            },
            Self::MouseWheel { delta } => if *delta > 0 { "Scr ↑".into() } else { "Scr ↓".into() },
            Self::Repeat { code, .. } => format!("↻{}", evdev_key_label(*code)),
            Self::Macro { name, .. } => {
                let short: String = name.chars().take(7).collect();
                format!("M:{short}")
            }
            Self::SwitchProfile { index } => format!("P{}", index + 1),
            Self::CycleProfile => "Next P".into(),
            Self::Disabled => "Off".into(),
        }
    }

    pub fn is_custom(&self) -> bool {
        !matches!(self, Self::Default)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TartarusProfile {
    pub name: String,
    pub led_color: ProfileLedColor,
    #[serde(default)]
    pub bindings: BTreeMap<String, TartarusAction>,
}

impl TartarusProfile {
    pub fn action_for(&self, key_id: &str) -> TartarusAction {
        self.bindings.get(key_id).cloned().unwrap_or(TartarusAction::Default)
    }

    pub fn custom_count(&self) -> usize {
        self.bindings.values().filter(|a| a.is_custom()).count()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TartarusConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub active_profile: usize,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<TartarusProfile>,
    #[serde(default)]
    pub sync_side_led: bool,
    /// Saved Overview / Desktop Chroma lighting (`{ mode, color, color2, speed, brightness }`).
    /// Kept strictly separate from per-game profiles in `game-profiles.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_lighting: Option<serde_json::Value>,
    /// In-memory active game keymap override (never persisted to `tartarus.json`).
    #[serde(skip)]
    pub runtime_game_override: Option<TartarusProfile>,
}

fn default_profiles() -> Vec<TartarusProfile> {
    vec![
        TartarusProfile { name: "Profile 1".into(), led_color: ProfileLedColor::Red, bindings: BTreeMap::new() },
        TartarusProfile { name: "Profile 2".into(), led_color: ProfileLedColor::Green, bindings: BTreeMap::new() },
        TartarusProfile { name: "Profile 3".into(), led_color: ProfileLedColor::Blue, bindings: BTreeMap::new() },
        TartarusProfile { name: "Profile 4".into(), led_color: ProfileLedColor::Off, bindings: BTreeMap::new() },
    ]
}

impl Default for TartarusConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            active_profile: 0,
            profiles: default_profiles(),
            sync_side_led: true,
            desktop_lighting: None,
            runtime_game_override: None,
        }
    }
}

impl TartarusConfig {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("openmouse").join("tartarus.json"))
    }

    pub fn load() -> Self {
        let mut cfg = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        if cfg.profiles.is_empty() {
            cfg.profiles = default_profiles();
        }
        if cfg.active_profile >= cfg.profiles.len() {
            cfg.active_profile = 0;
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn current_profile(&self) -> &TartarusProfile {
        &self.profiles[self.active_profile.min(self.profiles.len().saturating_sub(1))]
    }

    pub fn effective_profile(&self) -> &TartarusProfile {
        self.runtime_game_override.as_ref().unwrap_or_else(|| self.current_profile())
    }

    pub fn current_profile_mut(&mut self) -> &mut TartarusProfile {
        let idx = self.active_profile.min(self.profiles.len().saturating_sub(1));
        &mut self.profiles[idx]
    }
}

#[derive(Clone, Debug, Default)]
pub struct TartarusStatus {
    pub running: bool,
    pub needs_input_permission: bool,
    pub grabbed_nodes: usize,
    pub error: Option<String>,
}

/// Writes the physical side profile LEDs (Red 0x0C, Green 0x0D, Blue 0x0E) on the
/// Razer Tartarus V2 over Linux hidraw (`HIDIOCSFEATURE` 91 bytes, tx=0x1F).
fn spawn_side_led_sync(color: ProfileLedColor) {
    std::thread::spawn(move || {
        let _ = sync_side_led_hardware(color);
    });
}

#[cfg(target_os = "linux")]
pub fn sync_side_led_hardware(color: ProfileLedColor) -> bool {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    const fn hidiocsfeature(len: usize) -> libc::c_ulong {
        ((3u64 << 30) | ((len as u64) << 16) | ((b'H' as u64) << 8) | 0x06) as libc::c_ulong
    }

    let Some(path) = find_tartarus_hidraw() else { return false };
    let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else { return false };
    let fd = file.as_raw_fd();
    let (r, g, b) = color.rgb_bits();
    let req = hidiocsfeature(91);
    for (led_id, on) in [(0x0cu8, r), (0x0du8, g), (0x0eu8, b)] {
        let mut buf = [0u8; 91];
        buf[0] = 0x00; // report id 0
        buf[2] = 0x1f; // tx id
        buf[6] = 0x03; // data size
        buf[7] = 0x03; // class LED
        buf[8] = 0x00; // set LED state
        buf[9] = 0x01; // VARSTORE
        buf[10] = led_id;
        buf[11] = u8::from(on);
        let mut crc = 0u8;
        for byte in &buf[3..89] {
            crc ^= *byte;
        }
        buf[89] = crc;
        let _ = unsafe { libc::ioctl(fd, req as _, buf.as_mut_ptr()) };
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    true
}

#[cfg(not(target_os = "linux"))]
pub fn sync_side_led_hardware(_color: ProfileLedColor) -> bool {
    false
}

#[cfg(target_os = "linux")]
fn find_tartarus_hidraw() -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/hidraw").ok()?;
    let mut best: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let uev = std::fs::read_to_string(entry.path().join("device/uevent")).ok()?;
        let upper = uev.to_ascii_uppercase();
        if upper.contains("1532") && upper.contains("022B") {
            let dev = PathBuf::from("/dev").join(entry.file_name());
            let iface = std::fs::read_to_string(entry.path().join("device/../bInterfaceNumber"))
                .unwrap_or_default();
            if iface.trim() == "02" {
                return Some(dev);
            }
            best = Some(dev);
        }
    }
    best
}

pub const UDEV_RULE_COMMAND: &str = r#"sudo rm -f /etc/udev/rules.d/99-razer-tartarus-v2.rules
sudo tee /etc/udev/rules.d/70-razer-tartarus-v2.rules > /dev/null <<'EOF'
SUBSYSTEM=="input", KERNEL=="event*", ATTRS{idVendor}=="1532", ATTRS{idProduct}=="022b", TAG+="uaccess"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", ATTRS{idProduct}=="022b", TAG+="uaccess"
EOF
sudo udevadm control --reload-rules && sudo udevadm trigger && sudo udevadm settle"#;

#[cfg(target_os = "linux")]
pub fn install_input_udev_rule() -> Result<(), String> {
    // Install with `70-` priority (before systemd's `73-seat-late.rules`) so `TAG+="uaccess"`
    // grants immediate seat ACL access without requiring a reboot or re-login.
    let script = concat!(
        "rm -f /etc/udev/rules.d/99-razer-tartarus-v2.rules && ",
        "printf 'SUBSYSTEM==\"input\", KERNEL==\"event*\", ATTRS{idVendor}==\"1532\", ATTRS{idProduct}==\"022b\", TAG+=\"uaccess\"\\n",
        "SUBSYSTEM==\"hidraw\", ATTRS{idVendor}==\"1532\", ATTRS{idProduct}==\"022b\", TAG+=\"uaccess\"\\n' ",
        "> /etc/udev/rules.d/70-razer-tartarus-v2.rules && udevadm control --reload-rules && udevadm trigger && udevadm settle"
    );
    let status = std::process::Command::new("pkexec")
        .args(["sh", "-c", script])
        .status()
        .map_err(|e| format!("Could not launch pkexec: {e}"))?;
    if !status.success() {
        return Err("Permission prompt cancelled or failed.".into());
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    let nodes = linux_worker::find_tartarus_event_nodes();
    if !nodes.is_empty() && !nodes.iter().any(|p| std::fs::File::open(p).is_ok()) {
        return Err("Rule installed, but input nodes are still inaccessible. Try unplugging and re-plugging the Tartarus V2.".into());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn install_input_udev_rule() -> Result<(), String> {
    Err("Linux evdev remapping is only supported on Linux.".into())
}

#[cfg(target_os = "linux")]
mod linux_worker {
    use super::*;
    use std::collections::HashMap;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    use std::time::{Duration, Instant};
    use crate::macro_runner::inject::KeyEvent;
    use crate::macro_runner::player::{Mode, Player, Step};

    fn macro_steps_to_events(steps: &[Step]) -> Vec<(KeyEvent, u32)> {
        steps
            .iter()
            .filter_map(|step| {
                let usage = if step.key == crate::macro_runner::player::PAUSE {
                    Some(0)
                } else {
                    crate::macro_runner::keymap::usage_of(&step.key).map(u16::from)
                };
                Some((KeyEvent { usage: usage?, down: step.down }, step.delay))
            })
            .collect()
    }

    fn build_macro_player(macro_id: u64) -> Option<(Player, Mode)> {
        let lib = crate::macro_runner::library::Library::load();
        let saved = lib.get(macro_id)?;
        let m = &saved.body;
        let player = match m.mode {
            Mode::Sequence => Player::sequence(
                macro_steps_to_events(&m.steps),
                macro_steps_to_events(&m.hold),
                macro_steps_to_events(&m.release),
            ),
            mode => Player::new(macro_steps_to_events(&m.steps), mode),
        };
        Some((player, m.mode))
    }

    const EV_SYN: u16 = 0;
    const EV_KEY: u16 = 1;
    const EV_REL: u16 = 2;
    const REL_WHEEL: u16 = 8;

    const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
    const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
    const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
    const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
    const UI_DEV_CREATE: libc::c_ulong = 0x5501;
    const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
    const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

    #[repr(C)]
    #[derive(Default)]
    struct InputId {
        bustype: u16,
        vendor: u16,
        product: u16,
        version: u16,
    }

    #[repr(C)]
    struct UinputSetup {
        id: InputId,
        name: [u8; 80],
        ff_effects_max: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct InputEvent {
        time: libc::timeval,
        kind: u16,
        code: u16,
        value: i32,
    }

    fn ioctl(file: &File, req: libc::c_ulong, arg: libc::c_ulong) -> std::io::Result<()> {
        if unsafe { libc::ioctl(file.as_raw_fd(), req as _, arg) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn create_virtual_tartarus() -> std::io::Result<File> {
        let file = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open("/dev/uinput")?;
        ioctl(&file, UI_SET_EVBIT, libc::c_ulong::from(EV_KEY))?;
        for code in 1..0x100u64 {
            ioctl(&file, UI_SET_KEYBIT, code as libc::c_ulong)?;
        }
        for btn in [EV_BTN_LEFT, EV_BTN_RIGHT, EV_BTN_MIDDLE, EV_BTN_SIDE, EV_BTN_EXTRA] {
            ioctl(&file, UI_SET_KEYBIT, libc::c_ulong::from(btn))?;
        }
        ioctl(&file, UI_SET_EVBIT, libc::c_ulong::from(EV_REL))?;
        ioctl(&file, UI_SET_RELBIT, libc::c_ulong::from(REL_WHEEL))?;
        let mut name = [0u8; 80];
        let text = b"OpenMouse Razer Tartarus V2 Virtual";
        name[..text.len()].copy_from_slice(text);
        let setup = UinputSetup {
            id: InputId { bustype: 0x03, vendor: RAZER_VID, product: 0x02ff, version: 1 },
            name,
            ff_effects_max: 0,
        };
        ioctl(&file, UI_DEV_SETUP, &setup as *const UinputSetup as libc::c_ulong)?;
        ioctl(&file, UI_DEV_CREATE, 0)?;
        std::thread::sleep(Duration::from_millis(120));
        Ok(file)
    }

    fn emit(vdev: &mut File, events: &[(u16, u16, i32)]) {
        let mut bytes = Vec::with_capacity((events.len() + 1) * std::mem::size_of::<InputEvent>());
        let push = |out: &mut Vec<u8>, kind: u16, code: u16, value: i32| {
            let ev = InputEvent { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, kind, code, value };
            let raw = unsafe {
                std::slice::from_raw_parts(&ev as *const InputEvent as *const u8, std::mem::size_of::<InputEvent>())
            };
            out.extend_from_slice(raw);
        };
        for &(kind, code, value) in events {
            push(&mut bytes, kind, code, value);
        }
        push(&mut bytes, EV_SYN, 0, 0);
        let _ = vdev.write_all(&bytes);
    }

    pub fn find_tartarus_event_nodes() -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir("/sys/class/input") else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if !s.starts_with("event") {
                continue;
            }
            let id_dir = entry.path().join("device/id");
            let vid = std::fs::read_to_string(id_dir.join("vendor")).unwrap_or_default();
            let pid = std::fs::read_to_string(id_dir.join("product")).unwrap_or_default();
            if vid.trim().eq_ignore_ascii_case("1532") && pid.trim().eq_ignore_ascii_case("022b") {
                out.push(PathBuf::from("/dev/input").join(name));
            }
        }
        out.sort();
        out
    }

    /// Tracks per-output keycode reference counts across all physical inputs so
    /// releasing one combo (e.g. `Ctrl+A`) never releases a shared modifier (`Ctrl`)
    /// while another input (`Ctrl+B`) still holds it, and transient wheel/turbo taps
    /// cannot release an output key held by another input.
    #[derive(Default)]
    struct OutputTracker {
        phys_held: HashMap<u16, Vec<u16>>,
        code_refs: HashMap<u16, usize>,
    }

    impl OutputTracker {
        fn press_codes(&mut self, vdev: &mut File, phys: u16, codes: Vec<u16>) {
            self.release_phys(vdev, phys);
            let mut to_emit = Vec::new();
            for &c in &codes {
                let entry = self.code_refs.entry(c).or_insert(0);
                if *entry == 0 {
                    to_emit.push((EV_KEY, c, 1));
                }
                *entry += 1;
            }
            if !to_emit.is_empty() {
                emit(vdev, &to_emit);
            }
            if !codes.is_empty() {
                self.phys_held.insert(phys, codes);
            }
        }

        fn release_phys(&mut self, vdev: &mut File, phys: u16) {
            let Some(codes) = self.phys_held.remove(&phys) else { return };
            let mut to_emit = Vec::new();
            for c in codes.into_iter().rev() {
                if let Some(count) = self.code_refs.get_mut(&c) {
                    if *count <= 1 {
                        self.code_refs.remove(&c);
                        to_emit.push((EV_KEY, c, 0));
                    } else {
                        *count -= 1;
                    }
                }
            }
            if !to_emit.is_empty() {
                emit(vdev, &to_emit);
            }
        }

        fn tap_codes(&self, vdev: &mut File, codes: &[u16]) {
            let mut down = Vec::new();
            let mut up = Vec::new();
            for &c in codes {
                if self.code_refs.get(&c).copied().unwrap_or(0) == 0 {
                    down.push((EV_KEY, c, 1));
                    up.push((EV_KEY, c, 0));
                }
            }
            if !down.is_empty() {
                emit(vdev, &down);
                up.reverse();
                emit(vdev, &up);
            }
        }

        fn last_held_for(&self, phys: u16) -> Option<u16> {
            self.phys_held.get(&phys).and_then(|v| v.last().copied())
        }

        fn release_all(&mut self, vdev: &mut File) {
            let mut to_emit = Vec::new();
            for (c, _) in self.code_refs.drain() {
                to_emit.push((EV_KEY, c, 0));
            }
            self.phys_held.clear();
            if !to_emit.is_empty() {
                emit(vdev, &to_emit);
            }
        }
    }

    struct ActiveMacro {
        macro_id: u64,
        mode: Mode,
        phys_held: bool,
        player: Player,
    }

    fn apply_action_press(
        vdev: &mut File,
        phys_code: u16,
        action: &TartarusAction,
        cfg_arc: &Arc<Mutex<TartarusConfig>>,
        profile_gen: &Arc<AtomicU64>,
        outputs: &mut OutputTracker,
        repeaters: &mut HashMap<u16, (u16, Duration, Instant)>,
        macro_players: &mut HashMap<u16, ActiveMacro>,
    ) {
        match action {
            TartarusAction::Default => {
                outputs.press_codes(vdev, phys_code, vec![phys_code]);
            }
            TartarusAction::Disabled => {}
            TartarusAction::Key { code, ctrl, shift, alt, meta } => {
                let mut down_codes = Vec::new();
                if *ctrl { down_codes.push(EV_KEY_LEFTCTRL); }
                if *shift { down_codes.push(EV_KEY_LEFTSHIFT); }
                if *alt { down_codes.push(EV_KEY_LEFTALT); }
                if *meta { down_codes.push(EV_KEY_LEFTMETA); }
                down_codes.push(*code);
                outputs.press_codes(vdev, phys_code, down_codes);
            }
            TartarusAction::MouseButton { code } => {
                outputs.press_codes(vdev, phys_code, vec![*code]);
            }
            TartarusAction::MouseWheel { delta } => {
                emit(vdev, &[(EV_REL, REL_WHEEL, *delta)]);
            }
            TartarusAction::Repeat { code, interval_ms } => {
                outputs.tap_codes(vdev, &[*code]);
                let iv = Duration::from_millis(u64::from((*interval_ms).max(15)));
                repeaters.insert(phys_code, (*code, iv, Instant::now() + iv));
            }
            TartarusAction::Macro { macro_id, .. } => {
                let now = Instant::now();
                let existing_same = macro_players.get(&phys_code).is_some_and(|m| m.macro_id == *macro_id);
                if !existing_same {
                    if let Some(mut old) = macro_players.remove(&phys_code) {
                        for ev in old.player.stop() {
                            crate::macro_runner::inject::send(ev);
                        }
                    }
                    if let Some((player, mode)) = build_macro_player(*macro_id) {
                        macro_players.insert(
                            phys_code,
                            ActiveMacro { macro_id: *macro_id, mode, phys_held: true, player },
                        );
                    }
                }
                if let Some(entry) = macro_players.get_mut(&phys_code) {
                    entry.phys_held = true;
                    entry.player.press(now);
                    for ev in entry.player.due(now) {
                        crate::macro_runner::inject::send(ev);
                    }
                }
            }
            TartarusAction::SwitchProfile { index } => {
                let mut led_to_sync = None;
                let mut changed = false;
                if let Ok(mut cfg) = cfg_arc.lock() {
                    if *index < cfg.profiles.len() {
                        cfg.active_profile = *index;
                        cfg.runtime_game_override = None;
                        cfg.save();
                        changed = true;
                        if cfg.sync_side_led {
                            led_to_sync = Some(cfg.current_profile().led_color);
                        }
                    }
                }
                if changed {
                    profile_gen.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(col) = led_to_sync {
                    spawn_side_led_sync(col);
                }
            }
            TartarusAction::CycleProfile => {
                let mut led_to_sync = None;
                let mut changed = false;
                if let Ok(mut cfg) = cfg_arc.lock() {
                    if !cfg.profiles.is_empty() {
                        cfg.active_profile = (cfg.active_profile + 1) % cfg.profiles.len();
                        cfg.runtime_game_override = None;
                        cfg.save();
                        changed = true;
                        if cfg.sync_side_led {
                            led_to_sync = Some(cfg.current_profile().led_color);
                        }
                    }
                }
                if changed {
                    profile_gen.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(col) = led_to_sync {
                    spawn_side_led_sync(col);
                }
            }
        }
    }

    fn apply_action_release(
        vdev: &mut File,
        phys_code: u16,
        outputs: &mut OutputTracker,
        repeaters: &mut HashMap<u16, (u16, Duration, Instant)>,
        macro_players: &mut HashMap<u16, ActiveMacro>,
    ) {
        repeaters.remove(&phys_code);
        if let Some(entry) = macro_players.get_mut(&phys_code) {
            entry.phys_held = false;
            let now = Instant::now();
            entry.player.release(now);
            for ev in entry.player.due(now) {
                crate::macro_runner::inject::send(ev);
            }
        }
        outputs.release_phys(vdev, phys_code);
    }

    pub fn spawn(
        stop: Arc<AtomicBool>,
        cfg_arc: Arc<Mutex<TartarusConfig>>,
        status_arc: Arc<Mutex<TartarusStatus>>,
        profile_gen: Arc<AtomicU64>,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let nodes = find_tartarus_event_nodes();
            if nodes.is_empty() {
                if let Ok(mut st) = status_arc.lock() {
                    st.running = false;
                    st.error = Some("No Razer Tartarus V2 input nodes found.".into());
                }
                return;
            }

            let mut files: Vec<File> = Vec::new();
            let mut perm_denied = false;
            for path in &nodes {
                match OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path) {
                    Ok(f) => files.push(f),
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        perm_denied = true;
                    }
                    Err(_) => {}
                }
            }

            if files.is_empty() {
                if let Ok(mut st) = status_arc.lock() {
                    st.running = false;
                    st.needs_input_permission = perm_denied;
                    st.error = Some(if perm_denied {
                        "Input permission required for Razer Tartarus V2 (/dev/input/event*).".into()
                    } else {
                        "Could not open Razer Tartarus V2 input devices.".into()
                    });
                }
                return;
            }

            let mut vdev = match create_virtual_tartarus() {
                Ok(f) => f,
                Err(e) => {
                    if let Ok(mut st) = status_arc.lock() {
                        st.running = false;
                        st.error = Some(format!("Could not open /dev/uinput: {e}"));
                    }
                    return;
                }
            };

            let mut grabbed = Vec::new();
            for f in files {
                if ioctl(&f, EVIOCGRAB, 1).is_ok() {
                    grabbed.push(f);
                }
            }

            if grabbed.is_empty() {
                let _ = ioctl(&vdev, UI_DEV_DESTROY, 0);
                if let Ok(mut st) = status_arc.lock() {
                    st.running = false;
                    st.error = Some("Could not grab Razer Tartarus V2 input devices.".into());
                }
                return;
            }

            if let Ok(mut st) = status_arc.lock() {
                st.running = true;
                st.needs_input_permission = false;
                st.grabbed_nodes = grabbed.len();
                st.error = None;
            }
            crate::logging::log(&format!("[tartarus] key remapper active ({} input nodes grabbed)", grabbed.len()));

            let mut outputs = OutputTracker::default();
            let mut repeaters: HashMap<u16, (u16, Duration, Instant)> = HashMap::new();
            let mut macro_players: HashMap<u16, ActiveMacro> = HashMap::new();
            let mut seen_profile_gen = profile_gen.load(Ordering::Relaxed);
            let ev_size = std::mem::size_of::<InputEvent>();
            let mut raw_buf = vec![0u8; ev_size * 16];

            while !stop.load(Ordering::Relaxed) {
                // Cancel obsolete macro players & repeaters whenever the active profile or
                // game keymap override changes so Toggle/Hold macros from a closed game never stick.
                let cur_gen = profile_gen.load(Ordering::Relaxed);
                if cur_gen != seen_profile_gen {
                    seen_profile_gen = cur_gen;
                    for (_, mut entry) in macro_players.drain() {
                        for ev in entry.player.stop() {
                            crate::macro_runner::inject::send(ev);
                        }
                    }
                    repeaters.clear();
                }

                let now = Instant::now();
                // Tick active Turbo repeaters
                for (code, iv, next_at) in repeaters.values_mut() {
                    if now >= *next_at {
                        outputs.tap_codes(&mut vdev, &[*code]);
                        *next_at = now + *iv;
                    }
                }
                // Tick active Macro players (preserve Sequence players still waiting for physical release)
                let mut finished_macros = Vec::new();
                for (&phys, entry) in macro_players.iter_mut() {
                    for ev in entry.player.due(now) {
                        crate::macro_runner::inject::send(ev);
                    }
                    let waiting_for_seq_release = entry.mode == Mode::Sequence && entry.phys_held;
                    if entry.player.next_deadline().is_none()
                        && entry.mode != Mode::Toggle
                        && !waiting_for_seq_release
                    {
                        finished_macros.push(phys);
                    }
                }
                for phys in finished_macros {
                    macro_players.remove(&phys);
                }

                let has_active_timers = !repeaters.is_empty()
                    || macro_players.values().any(|e| e.player.next_deadline().is_some());
                let poll_ms = if has_active_timers { 5 } else { 50 };

                let mut pfds: Vec<libc::pollfd> = grabbed
                    .iter()
                    .map(|f| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 })
                    .collect();
                let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, poll_ms) };
                if rc <= 0 {
                    continue;
                }

                let mut dead_nodes = Vec::new();
                for (i, pfd) in pfds.iter().enumerate() {
                    if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                        dead_nodes.push(i);
                        continue;
                    }
                    if (pfd.revents & libc::POLLIN) == 0 {
                        continue;
                    }
                    loop {
                        match grabbed[i].read(&mut raw_buf) {
                            Ok(n) if n >= ev_size => {
                                for chunk in raw_buf[..n].chunks_exact(ev_size) {
                                    let ev: InputEvent = unsafe { std::ptr::read_unaligned(chunk.as_ptr() as *const InputEvent) };
                                    if ev.kind == EV_KEY {
                                        if ev.value == 1 {
                                            let action = key_spec_by_code(ev.code)
                                                .and_then(|spec| cfg_arc.lock().ok().map(|c| c.effective_profile().action_for(spec.id)))
                                                .unwrap_or(TartarusAction::Default);
                                            apply_action_press(&mut vdev, ev.code, &action, &cfg_arc, &profile_gen, &mut outputs, &mut repeaters, &mut macro_players);
                                        } else if ev.value == 0 {
                                            apply_action_release(&mut vdev, ev.code, &mut outputs, &mut repeaters, &mut macro_players);
                                        } else if ev.value == 2 {
                                            // Key repeat: repeat the last pressed key in the mapped combo if any.
                                            if let Some(last) = outputs.last_held_for(ev.code) {
                                                emit(&mut vdev, &[(EV_KEY, last, 2)]);
                                            }
                                        }
                                    } else if ev.kind == EV_REL && ev.code == REL_WHEEL && ev.value != 0 {
                                        let key_id = if ev.value > 0 { "wheel_up" } else { "wheel_down" };
                                        let action = cfg_arc
                                            .lock()
                                            .ok()
                                            .map(|c| c.effective_profile().action_for(key_id))
                                            .unwrap_or(TartarusAction::Default);
                                        match action {
                                            TartarusAction::Default => emit(&mut vdev, &[(EV_REL, REL_WHEEL, ev.value)]),
                                            TartarusAction::Disabled => {}
                                            TartarusAction::MouseWheel { delta } => emit(&mut vdev, &[(EV_REL, REL_WHEEL, delta)]),
                                            TartarusAction::Repeat { code, .. } => {
                                                outputs.tap_codes(&mut vdev, &[code]);
                                            }
                                            TartarusAction::Key { code, ctrl, shift, alt, meta } => {
                                                let mut seq = Vec::new();
                                                if ctrl { seq.push(EV_KEY_LEFTCTRL); }
                                                if shift { seq.push(EV_KEY_LEFTSHIFT); }
                                                if alt { seq.push(EV_KEY_LEFTALT); }
                                                if meta { seq.push(EV_KEY_LEFTMETA); }
                                                seq.push(code);
                                                outputs.tap_codes(&mut vdev, &seq);
                                            }
                                            TartarusAction::MouseButton { code } => {
                                                outputs.tap_codes(&mut vdev, &[code]);
                                            }
                                            TartarusAction::Macro { .. } => {
                                                let wheel_key = if ev.value > 0 { 0xF001 } else { 0xF002 };
                                                apply_action_press(&mut vdev, wheel_key, &action, &cfg_arc, &profile_gen, &mut outputs, &mut repeaters, &mut macro_players);
                                                // Scroll wheel ticks have no physical release event: complete
                                                // the pulse immediately for non-Toggle macros so Hold/Sequence
                                                // macros never stay stuck running.
                                                let is_toggle = macro_players
                                                    .get(&wheel_key)
                                                    .is_some_and(|e| e.mode == Mode::Toggle);
                                                if !is_toggle {
                                                    apply_action_release(&mut vdev, wheel_key, &mut outputs, &mut repeaters, &mut macro_players);
                                                }
                                            }
                                            TartarusAction::SwitchProfile { .. } | TartarusAction::CycleProfile => {
                                                let wheel_key = if ev.value > 0 { 0xF001 } else { 0xF002 };
                                                apply_action_press(&mut vdev, wheel_key, &action, &cfg_arc, &profile_gen, &mut outputs, &mut repeaters, &mut macro_players);
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(_) => break,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(_) => {
                                dead_nodes.push(i);
                                break;
                            }
                        }
                    }
                }

                if !dead_nodes.is_empty() {
                    dead_nodes.sort_unstable();
                    dead_nodes.dedup();
                    for idx in dead_nodes.into_iter().rev() {
                        if idx < grabbed.len() {
                            let f = grabbed.remove(idx);
                            let _ = ioctl(&f, EVIOCGRAB, 0);
                        }
                    }
                    if let Ok(mut st) = status_arc.lock() {
                        st.grabbed_nodes = grabbed.len();
                    }
                    if grabbed.is_empty() {
                        crate::logging::log("[tartarus] keypad input nodes disconnected — stopping remapper");
                        break;
                    }
                }
            }

            // Stop active macro players & release any held keys cleanly on shutdown
            for (_, mut entry) in macro_players.drain() {
                for ev in entry.player.stop() {
                    crate::macro_runner::inject::send(ev);
                }
            }
            repeaters.clear();
            outputs.release_all(&mut vdev);
            for f in &grabbed {
                let _ = ioctl(f, EVIOCGRAB, 0);
            }
            let _ = ioctl(&vdev, UI_DEV_DESTROY, 0);
            if let Ok(mut st) = status_arc.lock() {
                st.running = false;
                st.grabbed_nodes = 0;
            }
            crate::logging::log("[tartarus] key remapper stopped");
        })
    }
}

pub struct TartarusEngine {
    config: Arc<Mutex<TartarusConfig>>,
    status: Arc<Mutex<TartarusStatus>>,
    profile_gen: Arc<AtomicU64>,
    lifecycle_lock: Mutex<()>,
    worker: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
}

impl TartarusEngine {
    fn new() -> Self {
        let cfg = TartarusConfig::load();
        let engine = Self {
            config: Arc::new(Mutex::new(cfg.clone())),
            status: Arc::new(Mutex::new(TartarusStatus::default())),
            profile_gen: Arc::new(AtomicU64::new(0)),
            lifecycle_lock: Mutex::new(()),
            worker: Mutex::new(None),
        };
        if cfg.enabled {
            engine.start();
        }
        engine
    }

    pub fn config(&self) -> TartarusConfig {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(&self) -> TartarusStatus {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn stop_locked(&self) {
        if let Some((stop, handle)) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
    }

    fn start_locked(&self) {
        self.stop_locked();
        #[cfg(target_os = "linux")]
        {
            let stop = Arc::new(AtomicBool::new(false));
            let handle = linux_worker::spawn(
                stop.clone(),
                self.config.clone(),
                self.status.clone(),
                self.profile_gen.clone(),
            );
            *self.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some((stop, handle));
        }
        #[cfg(not(target_os = "linux"))]
        {
            if let Ok(mut st) = self.status.lock() {
                st.running = false;
                st.error = Some("Live key remapping is currently Linux-only.".into());
            }
        }
    }

    pub fn start(&self) {
        let _guard = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.start_locked();
    }

    /// Starts the remapper only if `config.enabled` is currently true and no live
    /// worker is running — serialized under `lifecycle_lock` so permission installers
    /// or reconnect hooks can never race with Disable.
    pub fn start_if_enabled(&self) {
        let _guard = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.config().enabled {
            return;
        }
        let already_running = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(_, h)| !h.is_finished())
            && self.status().running;
        if !already_running {
            self.start_locked();
        }
    }

    pub fn stop(&self) {
        let _guard = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.stop_locked();
    }

    pub fn set_enabled(&self, enabled: bool) {
        let _guard = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        let led_to_sync = {
            let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
            guard.enabled = enabled;
            guard.save();
            (enabled && guard.sync_side_led).then(|| guard.effective_profile().led_color)
        };
        if enabled {
            self.start_locked();
            if let Some(col) = led_to_sync {
                spawn_side_led_sync(col);
            }
        } else {
            self.stop_locked();
        }
    }

    pub fn select_profile(&self, index: usize) {
        let led_to_sync = {
            let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
            if index >= guard.profiles.len() {
                return;
            }
            guard.active_profile = index;
            // Explicitly clear any manually applied runtime game keymap override so
            // selecting an Overview profile always takes immediate effect.
            guard.runtime_game_override = None;
            guard.save();
            guard.sync_side_led.then(|| guard.current_profile().led_color)
        };
        self.profile_gen.fetch_add(1, Ordering::Relaxed);
        if let Some(col) = led_to_sync {
            spawn_side_led_sync(col);
        }
    }

    pub fn set_profile_led(&self, color: ProfileLedColor) {
        let sync = {
            let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
            guard.current_profile_mut().led_color = color;
            guard.save();
            guard.sync_side_led
        };
        if sync {
            spawn_side_led_sync(color);
        }
    }

    pub fn set_binding(&self, key_id: &str, action: TartarusAction) {
        let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
        let prof = guard.current_profile_mut();
        if matches!(action, TartarusAction::Default) {
            prof.bindings.remove(key_id);
        } else {
            prof.bindings.insert(key_id.to_string(), action);
        }
        guard.save();
    }

    pub fn reset_current_profile(&self) {
        let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
        guard.current_profile_mut().bindings.clear();
        guard.save();
    }

    pub fn desktop_lighting(&self) -> Option<serde_json::Value> {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .desktop_lighting
            .clone()
    }

    pub fn set_desktop_lighting(&self, value: &serde_json::Value) {
        let compact = compact_lighting_value(value);
        if compact.get("mode").and_then(|v| v.as_str()).is_none() {
            return;
        }
        let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
        if guard.desktop_lighting.as_ref() != Some(&compact) {
            guard.desktop_lighting = Some(compact);
            guard.save();
        }
    }

    /// Activates (or clears) a per-game Tartarus V2 keymap override in memory
    /// without mutating Overview's saved profiles in `tartarus.json`.
    pub fn set_game_override(&self, profile: Option<TartarusProfile>) {
        let led_to_sync = {
            let mut guard = self.config.lock().unwrap_or_else(|e| e.into_inner());
            guard.runtime_game_override = profile;
            guard.sync_side_led.then(|| guard.effective_profile().led_color)
        };
        self.profile_gen.fetch_add(1, Ordering::Relaxed);
        if let Some(col) = led_to_sync {
            spawn_side_led_sync(col);
        }
    }
}

pub fn compact_lighting_value(value: &serde_json::Value) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    for field in ["mode", "color", "color2", "speed", "brightness"] {
        if let Some(v) = value.get(field).filter(|v| !v.is_null()) {
            obj.insert(field.into(), v.clone());
        }
    }
    serde_json::Value::Object(obj)
}

pub fn format_lighting_summary(value: &serde_json::Value) -> String {
    let mode = value.get("mode").and_then(|v| v.as_str()).unwrap_or("?");
    let color = value.get("color").and_then(|v| v.as_str());
    let brightness = value.get("brightness").and_then(|v| v.as_f64());
    match (color, brightness) {
        (Some(c), Some(b)) => format!("{mode} {c} ({b:.0}%)"),
        (Some(c), None) => format!("{mode} {c}"),
        (None, Some(b)) => format!("{mode} ({b:.0}%)"),
        (None, None) => mode.to_string(),
    }
}

static ENGINE: OnceLock<TartarusEngine> = OnceLock::new();

pub fn global() -> &'static TartarusEngine {
    ENGINE.get_or_init(TartarusEngine::new)
}

pub fn shutdown() {
    if let Some(engine) = ENGINE.get() {
        engine.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defines_all_20_keys_plus_thumb_dpad_and_scroll() {
        assert_eq!(TARTARUS_KEYS.len(), 28);
        for i in 1..=20 {
            let id = format!("k{i:02}");
            assert!(key_spec(&id).is_some(), "missing Tartarus key {id}");
        }
        assert_eq!(key_spec("k20").unwrap().default_code, Some(EV_KEY_SPACE));
        assert_eq!(key_spec("thumb").unwrap().default_code, Some(EV_KEY_LEFTALT));
        assert!(key_spec("dpad_up").is_some());
        assert!(key_spec("wheel_up").is_some());
        assert!(key_spec("wheel_click").is_some());
        assert!(key_spec("wheel_down").is_some());
    }

    #[test]
    fn formats_key_combos_and_led_bits() {
        let combo = TartarusAction::Key { code: 46, ctrl: true, shift: false, alt: false, meta: false };
        assert_eq!(combo.short_label("C"), "C+C");
        assert_eq!(ProfileLedColor::Red.rgb_bits(), (true, false, false));
        assert_eq!(ProfileLedColor::Green.rgb_bits(), (false, true, false));
        assert_eq!(ProfileLedColor::Blue.rgb_bits(), (false, false, true));
        assert_eq!(ProfileLedColor::Off.rgb_bits(), (false, false, false));
        let legacy: ProfileLedColor = serde_json::from_str("\"purple\"").unwrap();
        assert_eq!(legacy, ProfileLedColor::Off);

        let rep = TartarusAction::Repeat { code: EV_KEY_E, interval_ms: 50 };
        assert_eq!(rep.short_label("E"), "↻E");
        let mac = TartarusAction::Macro { macro_id: 7, name: "Combo123".into() };
        assert_eq!(mac.short_label("1"), "M:Combo12");

        // Every mapped macro key resolves cleanly in OpenMouse's keymap
        for code in [EV_KEY_Q, EV_KEY_W, EV_KEY_E, EV_KEY_R, EV_KEY_SPACE, EV_KEY_TAB, EV_KEY_UP, 59, 68] {
            let name = evdev_code_to_macro_key(code).expect("macro key name");
            assert!(crate::macro_runner::keymap::usage_of(name).is_some(), "usage missing for {name}");
        }
    }
}
