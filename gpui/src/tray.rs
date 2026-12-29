//! System tray: closing the main window hides it to a tray icon instead of
//! quitting, and the icon brings it back. Quitting is the tray menu's job.
//! When an active wireless mouse reports a battery level, the tray icon,
//! tooltip and menu show it.
//!
//! Windows and macOS use native tray support; Linux uses StatusNotifierItem over
//! D-Bus. On other platforms [`install`] does nothing.

/// Visual style for the system tray battery icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayBatteryTheme {
    /// Horizontal battery outline with level-colored fill.
    #[default]
    Classic,
    /// Subtle monochrome white battery (only turns red at critical low).
    Minimal,
    /// Solid rounded pill fill colored by battery level.
    Pill,
    /// Plain percentage digits with no background or bar.
    Percent,
    Badge,
}

impl TrayBatteryTheme {
    pub const ALL: [Self; 5] = [Self::Classic, Self::Minimal, Self::Pill, Self::Percent, Self::Badge];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Minimal => "minimal",
            Self::Pill => "pill",
            Self::Percent => "percent",
            Self::Badge => "badge",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "minimal" => Self::Minimal,
            "pill" => Self::Pill,
            "percent" => Self::Percent,
            "badge" => Self::Badge,
            _ => Self::Classic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Minimal => "Minimal",
            Self::Pill => "Pill",
            Self::Percent => "Percent",
            Self::Badge => "Badge",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Classic => "Colored fill",
            Self::Minimal => "Monochrome",
            Self::Pill => "Solid battery",
            Self::Percent => "Plain percentage",
            Self::Badge => "Number in a pill",
        }
    }
}

/// Battery readout for the currently active mouse, shown in the system tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryStatus {
    pub name: String,
    pub percent: u8,
    pub charging: bool,
    pub theme: TrayBatteryTheme,
    pub alert_threshold: u8,
    pub estimate: Option<String>,
    pub light_taskbar: bool,
    pub ink: Option<[u8; 4]>,
}

pub(crate) fn format_tooltip(status: Option<&BatteryStatus>) -> String {
    let Some(b) = status else { return "OpenMouse Desktop".to_string() };
    let base = if b.charging {
        crate::i18n::tf(
            "{name} - {percent}% (Charging)",
            &[("name", &b.name), ("percent", &b.percent.to_string())],
        )
    } else {
        format!("{} - {}%", b.name, b.percent)
    };
    match &b.estimate {
        Some(estimate) => format!("{base} - {estimate}"),
        None => base,
    }
}

pub(crate) fn format_menu_status(status: Option<&BatteryStatus>) -> String {
    match status {
        Some(b) if b.charging => crate::i18n::tf(
            "{name} · {percent}% (Charging)",
            &[("name", &b.name), ("percent", &b.percent.to_string())],
        ),
        Some(b) => format!("{} · {}%", b.name, b.percent),
        None => "OpenMouse Desktop".to_string(),
    }
}

/// Renders a crisp 32x32 RGBA tray battery icon in the chosen [`TrayBatteryTheme`].
pub(crate) fn render_battery_rgba(
    percent: u8,
    charging: bool,
    theme: TrayBatteryTheme,
    alert_threshold: u8,
    light: bool,
    custom: Option<[u8; 4]>,
) -> Vec<u8> {
    match theme {
        TrayBatteryTheme::Percent => render_percent_rgba(percent, charging, alert_threshold, light, custom),
        TrayBatteryTheme::Badge => render_badge_rgba(percent, charging, alert_threshold, light, custom, 2),
        TrayBatteryTheme::Pill => render_pill_battery_rgba(percent, charging, light, custom),
        TrayBatteryTheme::Minimal => render_outline_battery_rgba(percent, charging, true, light, custom),
        TrayBatteryTheme::Classic => render_outline_battery_rgba(percent, charging, false, light, custom),
    }
}

/// Optional tray ink color from the active theme (`--tray-fg`), packed
/// RGBA; 0 = unset (mode/OS behavior).
static TRAY_INK_COLOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_tray_ink_color(color: Option<gpui_kit::Hsla>) {
    let packed = color.map_or(0, |c| {
        let rgba = gpui_kit::Rgba::from(c);
        ((rgba.r.clamp(0.0, 1.0) * 255.0).round() as u32) << 24
            | ((rgba.g.clamp(0.0, 1.0) * 255.0).round() as u32) << 16
            | ((rgba.b.clamp(0.0, 1.0) * 255.0).round() as u32) << 8
            | (rgba.a.clamp(0.0, 1.0) * 255.0).round() as u32
    });
    TRAY_INK_COLOR.store(packed, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn tray_ink_color() -> Option<[u8; 4]> {
    let packed = TRAY_INK_COLOR.load(std::sync::atomic::Ordering::Relaxed);
    if packed == 0 {
        None
    } else {
        Some([
            (packed >> 24) as u8,
            (packed >> 16) as u8,
            (packed >> 8) as u8,
            packed as u8,
        ])
    }
}

#[cfg(windows)]
pub fn light_taskbar() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
        .is_ok_and(|value| value == 1)
}

#[cfg(not(windows))]
pub fn light_taskbar() -> bool {
    false
}

#[cfg(windows)]
static PIN_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(windows)]
static PIN_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
pub fn pin(on: bool) {
    use std::sync::atomic::Ordering;
    let request = PIN_REQUEST.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        for _ in 0..15 {
            let write = PIN_WRITE.lock().unwrap_or_else(|e| e.into_inner());
            if PIN_REQUEST.load(Ordering::SeqCst) != request || set_promoted(on) {
                return;
            }
            drop(write);
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
}

#[cfg(not(windows))]
pub fn pin(_: bool) {}

#[cfg(windows)]
fn set_promoted(on: bool) -> bool {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.to_string_lossy().into_owned();
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Control Panel\NotifyIconSettings") else {
        return false;
    };
    let mut found = false;
    for name in root.enum_keys().flatten() {
        let Ok(key) = root.open_subkey_with_flags(&name, KEY_READ | KEY_WRITE) else { continue };
        let path: String = key.get_value("ExecutablePath").unwrap_or_default();
        if same_exe(&path, &exe) && key.set_value("IsPromoted", &u32::from(on)).is_ok() {
            found = true;
        }
    }
    found
}

fn same_exe(entry: &str, exe: &str) -> bool {
    let (entry, exe) = (entry.to_lowercase(), exe.to_lowercase());
    let resolved = entry.strip_prefix('{').and_then(|rest| rest.split_once('}')).and_then(|(guid, tail)| {
        let var = match guid {
            "6d809377-6af0-444b-8957-a3773f02200e" => "ProgramW6432",
            "7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e" => "ProgramFiles(x86)",
            "905e63b6-c1bf-494e-b29c-65b732d3d21a" => "ProgramFiles",
            "f1b32785-6fba-4fcf-9d55-7b8e7f157091" => "LOCALAPPDATA",
            _ => return None,
        };
        std::env::var(var).ok().map(|root| format!("{}{tail}", root.to_lowercase()))
    });
    entry == exe || resolved.is_some_and(|path| path == exe)
}

fn luminance(color: [u8; 4]) -> f32 {
    let linear = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

fn level_color(percent: u8, charging: bool) -> [u8; 4] {
    if charging {
        [52, 211, 153, 255] // emerald
    } else if percent <= 20 {
        [239, 68, 68, 255] // red
    } else if percent <= 50 {
        [245, 158, 11, 255] // amber
    } else {
        [34, 197, 94, 255] // green
    }
}

fn draw_bolt(mut plot: impl FnMut(usize, usize)) {
    const BOLT: [(usize, usize); 14] = [
        (15, 11), (14, 12), (13, 13), (12, 14),
        (11, 15), (12, 15), (13, 15), (14, 15), (15, 15), (16, 15),
        (15, 16), (14, 17), (13, 18), (12, 19),
    ];
    for (x, y) in BOLT {
        plot(x, y);
        plot(x + 1, y);
    }
}

fn render_outline_battery_rgba(percent: u8, charging: bool, monochrome: bool, light: bool, custom: Option<[u8; 4]>) -> Vec<u8> {
    const SIZE: usize = 32;
    let percent = percent.min(100);
    let mut buf = vec![0u8; SIZE * SIZE * 4];

    let mut set_px = |x: usize, y: usize, color: [u8; 4]| {
        if x < SIZE && y < SIZE {
            let i = (y * SIZE + x) * 4;
            buf[i..i + 4].copy_from_slice(&color);
        }
    };

    let fill_color = if monochrome {
        if !charging && percent <= 15 {
            [239, 68, 68, 255]
        } else if let Some(custom) = custom {
            custom
        } else if light {
            [40, 42, 50, 255]
        } else {
            [244, 244, 248, 255]
        }
    } else {
        level_color(percent, charging)
    };

    let outline = if !charging && percent <= 15 {
        [239, 68, 68, 255]
    } else if let Some(custom) = custom {
        custom
    } else if light {
        [64, 68, 78, 255]
    } else {
        [218, 222, 230, 255]
    };

    // Battery body: x in [2..26], y in [8..24] (24x16), 2px rounded outline.
    for y in 8..24 {
        for x in 2..26 {
            let corner = (x == 2 || x == 25) && (y == 8 || y == 23);
            if corner {
                continue;
            }
            let outer_edge = x <= 3 || x >= 24 || y <= 9 || y >= 22;
            let inner_corner = (x == 4 || x == 23) && (y == 10 || y == 21);
            if outer_edge || inner_corner {
                set_px(x, y, outline);
            }
        }
    }

    // Right-side battery terminal nub: x in [27..30], y in [12..20].
    for y in 12..20 {
        for x in 27..30 {
            if x == 29 && (y == 12 || y == 19) {
                continue;
            }
            set_px(x, y, outline);
        }
    }

    // Inner charge fill: x in [5..23] (18px wide), y in [11..21] (10px tall).
    let inner_w = 18usize;
    let fill_w = if percent == 0 { 0 } else { ((percent as usize * inner_w + 50) / 100).max(1) };
    for y in 11..21 {
        for dx in 0..fill_w {
            set_px(5 + dx, y, fill_color);
        }
    }

    if charging {
        let fill_end = 5 + fill_w;
        let on_fill = if monochrome && custom.is_some() {
            if luminance(fill_color) > 0.179 { [24, 24, 28, 255] } else { [255, 255, 255, 255] }
        } else if monochrome && !light {
            [24, 24, 28, 255]
        } else {
            [255, 255, 255, 255]
        };
        let on_empty = custom.unwrap_or(if light { [24, 24, 28, 255] } else { [255, 255, 255, 255] });
        draw_bolt(|x, y| set_px(x, y, if x < fill_end { on_fill } else { on_empty }));
    }

    buf
}

fn render_pill_battery_rgba(percent: u8, charging: bool, light: bool, custom: Option<[u8; 4]>) -> Vec<u8> {
    const SIZE: usize = 32;
    let percent = percent.min(100);
    let mut buf = vec![0u8; SIZE * SIZE * 4];

    let mut set_px = |x: usize, y: usize, color: [u8; 4]| {
        if x < SIZE && y < SIZE {
            let i = (y * SIZE + x) * 4;
            buf[i..i + 4].copy_from_slice(&color);
        }
    };

    let fill_color = level_color(percent, charging);
    let empty_bg = [72, 76, 86, 220];
    let nub_color = if percent >= 95 {
        fill_color
    } else if let Some(custom) = custom {
        custom
    } else if light {
        [110, 116, 128, 235]
    } else {
        [180, 186, 196, 235]
    };

    // Solid rounded pill body: x in [2..26] (24px wide), y in [8..24] (16px tall).
    let fill_x = if percent == 0 { 2 } else { 2 + ((percent as usize * 24 + 50) / 100).max(2) };
    for y in 8..24 {
        for x in 2..26 {
            let dx = if x < 6 { 6 - x } else if x > 21 { x - 21 } else { 0 };
            let dy = if y < 12 { 12 - y } else if y > 19 { y - 19 } else { 0 };
            if dx * dx + dy * dy <= 16 {
                set_px(x, y, if x < fill_x { fill_color } else { empty_bg });
            }
        }
    }

    // Terminal nub: x in [27..30], y in [12..20].
    for y in 12..20 {
        for x in 27..30 {
            if x == 29 && (y == 12 || y == 19) {
                continue;
            }
            set_px(x, y, nub_color);
        }
    }

    if charging {
        draw_bolt(|x, y| set_px(x, y, [255, 255, 255, 255]));
    }

    buf
}

fn percent_text_color(percent: u8, charging: bool, alert_threshold: u8, light: bool, custom: Option<[u8; 4]>) -> [u8; 4] {
    let plain = custom.unwrap_or(if light { [32, 34, 42, 255] } else { [255, 255, 255, 255] });
    if charging {
        return plain;
    }
    let warning_threshold = alert_threshold.saturating_add(20).max(50);
    if percent <= alert_threshold {
        [239, 68, 68, 255] // red at or below alert threshold
    } else if percent <= warning_threshold {
        if light { [180, 120, 0, 255] } else { [250, 204, 21, 255] }
    } else {
        plain
    }
}

fn render_percent_rgba(percent: u8, charging: bool, alert_threshold: u8, light: bool, custom: Option<[u8; 4]>) -> Vec<u8> {
    const SIZE: usize = 32;
    let percent = percent.min(100);
    let mut buf = vec![0u8; SIZE * SIZE * 4];

    let mut set_px = |x: usize, y: usize, color: [u8; 4]| {
        if x < SIZE && y < SIZE {
            let i = (y * SIZE + x) * 4;
            buf[i..i + 4].copy_from_slice(&color);
        }
    };

    let text_color = percent_text_color(percent, charging, alert_threshold, light, custom);
    let mut plot = |x: usize, y: usize| set_px(x, y, text_color);

    if percent == 100 {
        draw_glyph(&mut plot, 3, 5, 3, 2, 3, &NARROW_ONE);
        draw_glyph(&mut plot, 11, 5, 4, 2, 3, &NARROW_ZERO);
        draw_glyph(&mut plot, 21, 5, 4, 2, 3, &NARROW_ZERO);
    } else if percent >= 10 {
        draw_glyph(&mut plot, 0, 5, 5, 3, 3, &DIGITS_5X7[(percent / 10) as usize]);
        draw_glyph(&mut plot, 17, 5, 5, 3, 3, &DIGITS_5X7[(percent % 10) as usize]);
    } else {
        draw_glyph(&mut plot, 8, 5, 5, 3, 3, &DIGITS_5X7[percent as usize]);
    }

    buf
}

const DIGITS_5X7: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];
const NARROW_ONE: [u8; 7] = [0b010, 0b110, 0b010, 0b010, 0b010, 0b010, 0b111];
const NARROW_ZERO: [u8; 7] = [0b0110, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b0110];

fn draw_glyph(
    plot: &mut impl FnMut(usize, usize),
    ox: usize,
    oy: usize,
    width: usize,
    scale_x: usize,
    scale_y: usize,
    rows: &[u8],
) {
    for (ry, &bits) in rows.iter().enumerate() {
        for rx in 0..width {
            if (bits >> (width - 1 - rx)) & 1 != 0 {
                for sy in 0..scale_y {
                    for sx in 0..scale_x {
                        plot(ox + rx * scale_x + sx, oy + ry * scale_y + sy);
                    }
                }
            }
        }
    }
}

const BADGE_DIGITS: [[u8; 8]; 10] = [
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00010, 0b00100, 0b00100, 0b00100, 0b00100],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];
const BADGE_ONE: [u8; 8] = [0b01, 0b11, 0b01, 0b01, 0b01, 0b01, 0b01, 0b01];
const BADGE_ZERO: [u8; 8] = [0b0110, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b0110];

pub(crate) fn render_badge_rgba(percent: u8, charging: bool, alert_threshold: u8, light: bool, custom: Option<[u8; 4]>, scale: usize) -> Vec<u8> {
    let size = 16 * scale;
    let percent = percent.min(100);
    let mut buf = vec![0u8; size * size * 4];

    let mut set_px = |x: usize, y: usize, color: [u8; 4]| {
        if x < size && y < size {
            let i = (y * size + x) * 4;
            buf[i..i + 4].copy_from_slice(&color);
        }
    };

    let white = [255, 255, 255, 255];
    let ink = [24, 24, 28, 255];
    let gray = if light { [176, 180, 190, 255] } else { [128, 132, 142, 255] };
    let (fill, empty, on_fill, on_empty) = if !charging && percent <= alert_threshold {
        ([239, 68, 68, 255], [153, 27, 27, 255], white, white)
    } else if charging {
        ([52, 211, 153, 255], gray, ink, ink)
    } else if let Some(custom) = custom {
        (custom, gray, if luminance(custom) > 0.179 { ink } else { white }, ink)
    } else if light {
        ([40, 42, 50, 255], gray, white, ink)
    } else {
        ([244, 244, 248, 255], gray, ink, ink)
    };
    let fill_x = (percent as usize * size + 50) / 100;
    let unit = scale as f32;

    for y in 2 * scale..14 * scale {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let dx = px - px.clamp(6.0 * unit, 10.0 * unit);
            let dy = y as f32 + 0.5 - 8.0 * unit;
            let coverage = (6.0 * unit + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let mut color = if x < fill_x { fill } else { empty };
                color[3] = (color[3] as f32 * coverage).round() as u8;
                set_px(x, y, color);
            }
        }
    }

    let mut plot = |x: usize, y: usize| set_px(x, y, if x < fill_x { on_fill } else { on_empty });
    let mut glyph = |ox: usize, width: usize, rows: &[u8]| draw_glyph(&mut plot, ox * scale, 4 * scale, width, scale, scale, rows);
    if percent == 100 {
        glyph(2, 2, &BADGE_ONE);
        glyph(5, 4, &BADGE_ZERO);
        glyph(10, 4, &BADGE_ZERO);
    } else if percent >= 10 {
        glyph(2, 5, &BADGE_DIGITS[(percent / 10) as usize]);
        glyph(8, 5, &BADGE_DIGITS[(percent % 10) as usize]);
    } else {
        glyph(5, 5, &BADGE_DIGITS[percent as usize]);
    }

    buf
}

#[cfg(target_os = "linux")]
mod linux_imp {
    use std::sync::OnceLock;

    use futures::channel::mpsc;
    use futures::StreamExt as _;
    use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, QuitMode, Window};
    use ksni::TrayMethods as _;

    use super::{format_menu_status, format_tooltip, render_battery_rgba, BatteryStatus};
    use crate::app::AppView;
    use crate::activity::ACTIVITY;

    static COMMANDS: OnceLock<mpsc::UnboundedSender<Command>> = OnceLock::new();

    enum Command {
        Show(Option<String>),
        Quit,
        Battery(Option<BatteryStatus>),
        /// Rebuild the menu/tooltip after a language switch.
        RefreshLabels,
        /// The StatusNotifierWatcher (the panel's tray host) went away or came back.
        TrayHost(bool),
    }

    struct LinuxTray {
        status: Option<BatteryStatus>,
        commands: mpsc::UnboundedSender<Command>,
    }

    impl LinuxTray {
        fn icon(&self) -> Vec<ksni::Icon> {
            let icon = if let Some(status) = &self.status {
                Some(icon_from_rgba(
                    render_battery_rgba(
                        status.percent,
                        status.charging,
                        status.theme,
                        status.alert_threshold,
                        // Dark ink implies a light panel (WCAG luminance crossover).
                        status.ink.is_some_and(|ink| super::luminance(ink) < 0.179),
                        status.ink,
                    ),
                    32,
                    32,
                ))
            } else {
                app_icon()
            };
            icon.into_iter().collect()
        }
    }

    impl ksni::Tray for LinuxTray {
        fn id(&self) -> String {
            "openmouse-desktop".into()
        }

        fn title(&self) -> String {
            "OpenMouse Desktop".into()
        }

        // No icon_name: hosts prefer a theme icon over the pixmap, which would
        // hide the logo and the battery level.
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icon()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                icon_name: String::new(),
                icon_pixmap: self.icon(),
                title: "OpenMouse Desktop".into(),
                description: format_tooltip(self.status.as_ref()),
            }
        }

        fn activate(&mut self, _: i32, _: i32) {
            let token = ksni::current_xdg_activation_token();
            let _ = self.commands.unbounded_send(Command::Show(token));
        }

        // ksni keeps the item and re-registers it when the watcher returns; until
        // then the app needs a reachable window and the normal quit-on-close.
        fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
            let _ = self.commands.unbounded_send(Command::TrayHost(false));
            true
        }

        fn watcher_online(&self) {
            let _ = self.commands.unbounded_send(Command::TrayHost(true));
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::{MenuItem, StandardItem};

            vec![
                StandardItem {
                    label: format_menu_status(self.status.as_ref()),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: crate::i18n::t("Open OpenMouse").into(),
                    activate: Box::new(|tray: &mut Self| {
                        let token = ksni::current_xdg_activation_token();
                        let _ = tray.commands.unbounded_send(Command::Show(token));
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: crate::i18n::t("Quit").into(),
                    activate: Box::new(|tray: &mut Self| {
                        let _ = tray.commands.unbounded_send(Command::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    fn icon_from_rgba(mut data: Vec<u8>, width: u32, height: u32) -> ksni::Icon {
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1); // ksni expects ARGB32.
        }
        ksni::Icon {
            width: width as i32,
            height: height as i32,
            data,
        }
    }

    fn app_icon() -> Option<ksni::Icon> {
        let image = image::load_from_memory(include_bytes!("../assets/logo.png")).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        Some(icon_from_rgba(image.into_vec(), width, height))
    }

    pub fn hide(window: &Window) {
        window.minimize_window();
        ACTIVITY.set_active(false);
    }

    fn set_close_handler(cx: &mut App, window: AnyWindowHandle) {
        let _ = cx.update_window(window, |_, window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                ACTIVITY.set_active(false);
                true
            });
        });
    }

    pub fn set_battery(status: Option<BatteryStatus>) {
        if let Some(commands) = COMMANDS.get() {
            let _ = commands.unbounded_send(Command::Battery(status));
        }
    }

    /// Menu labels are computed in `menu()`/`tool_tip()`; nudge the host to
    /// re-read them after a language switch.
    pub fn refresh_labels() {
        if let Some(commands) = COMMANDS.get() {
            let _ = commands.unbounded_send(Command::RefreshLabels);
        }
    }

    /// Shows the main window, reopening it if it was closed to the tray.
    /// For a later launch of the app (see `single_instance`).
    pub fn request_show() {
        if let Some(commands) = COMMANDS.get() {
            let _ = commands.unbounded_send(Command::Show(None));
        }
    }

    /// Starts a StatusNotifierItem without a GTK event loop. Closing the window
    /// closes it while the item is available, and quits if setup fails.
    pub fn install(
        cx: &mut App,
        initial_window: Option<AnyWindowHandle>,
        view: Entity<AppView>,
        reopen: fn(&mut App, &Entity<AppView>, Option<String>) -> AnyWindowHandle,
    ) -> bool {
        let (commands, mut queue) = mpsc::unbounded();
        if COMMANDS.set(commands.clone()).is_err() {
            return false;
        }

        let tray = LinuxTray {
            status: None,
            commands,
        };

        if let Some(window) = initial_window {
            set_close_handler(cx, window);
        }

        cx.spawn(async move |cx| {
            let app_view = view;
            let mut window = initial_window;
            // Without a tray the loop keeps running so later launches
            // (`request_show`) still reach the window; closing it quits.
            let handle = match tray.spawn().await {
                Ok(handle) => {
                    cx.update(|cx| cx.set_quit_mode(QuitMode::Explicit));
                    Some(handle)
                }
                Err(error) => {
                    crate::logging::log(&format!("[tray] could not start StatusNotifierItem: {error}"));
                    if let Some(window) = initial_window {
                        let _ = cx.update_window(window, |_, window, _| window.activate_window());
                        ACTIVITY.set_active(true);
                    } else {
                        cx.update(|cx| {
                            let reopened = reopen(cx, &app_view, None);
                            set_close_handler(cx, reopened);
                            let _ = cx.update_window(reopened, |_, window, _| window.minimize_window());
                            window = Some(reopened);
                        });
                        ACTIVITY.set_active(false);
                    }
                    None
                }
            };

            while let Some(command) = queue.next().await {
                match command {
                    Command::Show(token) => {
                        if let Some(current) = window {
                            if cx.update_window(current, |_, window, _| window.activate_window()).is_ok() {
                                ACTIVITY.set_active(true);
                                continue;
                            }
                        }
                        cx.update(|cx| {
                            let reopened = reopen(cx, &app_view, token);
                            set_close_handler(cx, reopened);
                            window = Some(reopened);
                        });
                        ACTIVITY.set_active(true);
                    }
                    Command::Quit => {
                        crate::macro_runner::shutdown();
                        cx.update(|cx| cx.quit());
                        break;
                    }
                    Command::TrayHost(true) => {
                        crate::logging::log("[tray] StatusNotifierWatcher is back");
                        cx.update(|cx| cx.set_quit_mode(QuitMode::Explicit));
                    }
                    Command::TrayHost(false) => {
                        crate::logging::log("[tray] StatusNotifierWatcher went offline; showing the window");
                        let open = window.is_some_and(|current| cx.update_window(current, |_, _, _| ()).is_ok());
                        cx.update(|cx| {
                            cx.set_quit_mode(QuitMode::Default);
                            if !open {
                                let reopened = reopen(cx, &app_view, None);
                                set_close_handler(cx, reopened);
                                window = Some(reopened);
                                // An existing window keeps its own activity
                                // state; only a new one is in front.
                                ACTIVITY.set_active(true);
                            }
                        });
                    }
                    Command::Battery(status) => {
                        if let Some(handle) = &handle {
                            let _ = handle.update(|tray| tray.status = status).await;
                        }
                    }
                    Command::RefreshLabels => {
                        if let Some(handle) = &handle {
                            let _ = handle.update(|_| {}).await;
                        }
                    }
                }
            }
        })
        .detach();

        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn status_notifier_icon_uses_argb32_channel_order() {
            let icon = icon_from_rgba(vec![1, 2, 3, 4], 1, 1);
            assert_eq!(icon.data, [4, 1, 2, 3]);
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::sync::OnceLock;

    use futures::channel::mpsc;
    use futures::StreamExt as _;
    use gpui_kit::{AnyWindowHandle, App, AppContext as _, AsyncApp, Window};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    use super::{format_menu_status, format_tooltip, render_battery_rgba, BatteryStatus, TrayBatteryTheme};
    use crate::activity::ACTIVITY;

    static COMMANDS: OnceLock<mpsc::UnboundedSender<Command>> = OnceLock::new();

    enum Command {
        Show,
        Quit,
        Battery(Option<BatteryStatus>),
        /// Re-apply menu/tooltip text after a language switch; the menu is
        /// built once at install and its items are cached.
        RefreshLabels,
        #[cfg(windows)]
        Taskbar(bool),
    }

    #[cfg(windows)]
    mod platform {
        use gpui_kit::{AnyWindowHandle, AppContext as _, AsyncApp, Window};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use tray_icon::Icon;

        #[link(name = "user32")]
        extern "system" {
            fn IsWindow(hwnd: isize) -> i32;
            fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
            fn IsIconic(hwnd: isize) -> i32;
            fn GetDpiForSystem() -> u32;
            fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(process: isize, min: usize, max: usize) -> i32;
        }

        const SW_HIDE: i32 = 0;
        const SW_SHOW: i32 = 5;
        /// Shows a hidden window and un-minimizes a minimized one.
        const SW_RESTORE: i32 = 9;
        /// The app icon `build.rs` embeds as the exe's first icon resource.
        const APP_ICON_RESOURCE: u16 = 1;

        fn hwnd_of(window: &Window) -> Option<isize> {
            match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            }
        }

        pub fn icon() -> Option<Icon> {
            Icon::from_resource(APP_ICON_RESOURCE, Some((32, 32))).ok()
        }

        pub fn tray_icon_size() -> u32 {
            const SM_CXSMICON: i32 = 49;
            unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.max(0) as u32
        }

        /// Hides the window and its taskbar button, then asks Windows to trim
        /// cold pages from our working set while we sit in the tray.
        pub fn hide_window(window: &Window) {
            if let Some(hwnd) = hwnd_of(window) {
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                    SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                }
            }
        }

        pub fn show_window(cx: &mut AsyncApp, window: AnyWindowHandle) {
            let Some(hwnd) = cx.update_window(window, |_, window, _| hwnd_of(window)).ok().flatten() else {
                return;
            };
            // Run outside GPUI's App RefCell borrow: ShowWindow re-enters GPUI's
            // WndProc synchronously (WM_SHOWWINDOW / WM_ACTIVATE / WM_SIZE),
            // which panics with "RefCell already borrowed" inside `update_window`.
            // Keeping it synchronous here (rather than ShowWindowAsync) ensures
            // the window is visible and un-minimized before `activate_window()`
            // runs its foreground task.
            unsafe {
                if IsWindow(hwnd) == 0 {
                    return;
                }
                ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) mod platform {
        use cocoa::base::{id, nil};
        use gpui_kit::{AnyWindowHandle, AsyncApp, Window};
        use objc::{class, msg_send, sel, sel_impl};
        use tray_icon::Icon;

        pub fn icon() -> Option<Icon> {
            let image = image::load_from_memory(include_bytes!("../assets/logo.png")).ok()?.into_rgba8();
            let (width, height) = image.dimensions();
            Icon::from_rgba(image.into_raw(), width, height).ok()
        }

        /// Hides the whole app (like Cmd+H); the menu bar icon stays.
        pub fn hide_window(_window: &Window) {
            unsafe {
                let app: id = msg_send![class!(NSApplication), sharedApplication];
                let _: () = msg_send![app, hide: nil];
            }
        }

        pub fn show_window(_cx: &mut AsyncApp, _window: AnyWindowHandle) {
            unsafe {
                let app: id = msg_send![class!(NSApplication), sharedApplication];
                let _: () = msg_send![app, unhide: nil];
                // Needed when running in Accessory (menu-bar-only) mode so
                // opening from the tray brings the window to the front.
                let _: () = msg_send![app, activateIgnoringOtherApps: objc::runtime::YES];
            }
        }

        /// Switches between Regular (Dock icon) and Accessory (menu bar only).
        pub fn set_show_in_dock(show: bool) {
            // NSApplicationActivationPolicyRegular = 0, Accessory = 1.
            let policy: isize = if show { 0 } else { 1 };
            unsafe {
                let app: id = msg_send![class!(NSApplication), sharedApplication];
                let _: objc::runtime::BOOL = msg_send![app, setActivationPolicy: policy];
                if show {
                    let _: () = msg_send![app, activateIgnoringOtherApps: objc::runtime::YES];
                }
            }
        }
    }

    /// Hides the window (no taskbar button either) and tells the background
    /// loops nobody is looking.
    pub fn hide(window: &Window) {
        platform::hide_window(window);
        ACTIVITY.set_active(false);
    }

    /// Brings `window` back from the tray or from minimized, focuses it and
    /// tells the background loops someone is looking again.
    pub fn show(cx: &mut AsyncApp, window: AnyWindowHandle) {
        platform::show_window(cx, window);
        let _ = cx.update_window(window, |_, window, _| window.activate_window());
        ACTIVITY.set_active(true);
    }

    /// Updates the tray icon, tooltip and menu status with the active mouse's
    /// battery, or reverts to the default app icon when `None`.
    pub fn set_battery(status: Option<BatteryStatus>) {
        if let Some(tx) = COMMANDS.get() {
            let _ = tx.unbounded_send(Command::Battery(status));
        }
    }

    /// Re-applies the tray menu and tooltip text in the current language.
    pub fn refresh_labels() {
        if let Some(tx) = COMMANDS.get() {
            let _ = tx.unbounded_send(Command::RefreshLabels);
        }
    }

    fn battery_icon(percent: u8, charging: bool, theme: TrayBatteryTheme, alert_threshold: u8, light: bool, ink: Option<[u8; 4]>) -> Option<Icon> {
        #[cfg(windows)]
        if theme == TrayBatteryTheme::Badge {
            let size = platform::tray_icon_size();
            if size >= 16 && size % 16 == 0 {
                let rgba = super::render_badge_rgba(percent, charging, alert_threshold, light, ink, size as usize / 16);
                return Icon::from_rgba(rgba, size, size).ok();
            }
        }
        Icon::from_rgba(render_battery_rgba(percent, charging, theme, alert_threshold, light, ink), 32, 32).ok()
    }

    /// Creates the tray icon and makes closing `window` hide it. Returns
    /// whether the tray exists; without one, closing still quits.
    pub fn install(cx: &mut App, window: AnyWindowHandle) -> bool {
        let Some(icon) = platform::icon() else {
            return false;
        };
        let status_item = MenuItem::with_id("status", "OpenMouse Desktop", false, None);
        let open = MenuItem::with_id("open", crate::i18n::t("Open OpenMouse"), true, None);
        let quit = MenuItem::with_id("quit", crate::i18n::t("Quit"), true, None);
        let menu = Menu::new();
        if menu
            .append_items(&[
                &status_item,
                &PredefinedMenuItem::separator(),
                &open,
                &PredefinedMenuItem::separator(),
                &quit,
            ])
            .is_err()
        {
            return false;
        }
        let Ok(tray) = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("OpenMouse Desktop")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
        else {
            return false;
        };

        // The handlers run inside the tray's window procedure on the main
        // thread; they only queue a command for the task below.
        let (commands, mut queue) = mpsc::unbounded();
        let _ = COMMANDS.set(commands.clone());
        let menu_commands = commands.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let command = match event.id.as_ref() {
                "open" => Command::Show,
                "quit" => Command::Quit,
                _ => return,
            };
            let _ = menu_commands.unbounded_send(command);
        }));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let clicked = matches!(
                event,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if clicked {
                let _ = commands.unbounded_send(Command::Show);
            }
        }));

        // Owns the icon, so it lives as long as the app does.
        cx.spawn(async move |cx| {
            let tray = tray;
            let status_item = status_item;
            let open_item = open;
            let quit_item = quit;
            let mut last_battery: Option<BatteryStatus> = None;
            while let Some(command) = queue.next().await {
                let status = match command {
                    Command::Show => {
                        show(cx, window);
                        continue;
                    }
                    Command::Quit => {
                        crate::macro_runner::shutdown();
                        cx.update(|cx| cx.quit());
                        continue;
                    }
                    Command::RefreshLabels => {
                        open_item.set_text(crate::i18n::t("Open OpenMouse"));
                        quit_item.set_text(crate::i18n::t("Quit"));
                        status_item.set_text(format_menu_status(last_battery.as_ref()));
                        let tooltip = format_tooltip(last_battery.as_ref());
                        let _ = tray.set_tooltip(Some(&tooltip));
                        continue;
                    }
                    Command::Battery(status) => status,
                    #[cfg(windows)]
                    Command::Taskbar(light) => last_battery.clone().map(|b| BatteryStatus { light_taskbar: light, ..b }),
                };
                if status == last_battery {
                    continue;
                }
                last_battery = status;
                let tooltip = format_tooltip(last_battery.as_ref());
                let _ = tray.set_tooltip(Some(&tooltip));
                status_item.set_text(format_menu_status(last_battery.as_ref()));
                match &last_battery {
                    Some(b) => {
                        let _ = tray.set_icon(
                            battery_icon(b.percent, b.charging, b.theme, b.alert_threshold, b.light_taskbar, b.ink)
                                .or_else(platform::icon),
                        );
                        #[cfg(target_os = "macos")]
                        tray.set_title(Some(format!("{}%", b.percent)));
                    }
                    None => {
                        let _ = tray.set_icon(platform::icon());
                        #[cfg(target_os = "macos")]
                        tray.set_title(None::<&str>);
                    }
                }
            }
        })
        .detach();

        #[cfg(windows)]
        cx.spawn(async move |cx| {
            let mut light = super::light_taskbar();
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                if super::light_taskbar() != light {
                    light = !light;
                    if let Some(commands) = COMMANDS.get() {
                        let _ = commands.unbounded_send(Command::Taskbar(light));
                    }
                }
            }
        })
        .detach();

        let _ = cx.update_window(window, |_, window, cx| {
            window.on_window_should_close(cx, |window, _| {
                hide(window);
                false
            });
        });
        true
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub use imp::{hide, install, refresh_labels, set_battery, show};

#[cfg(target_os = "linux")]
pub use linux_imp::{hide, install, refresh_labels, request_show, set_battery};

#[cfg(target_os = "macos")]
pub fn set_show_in_dock(show: bool) {
    imp::platform::set_show_in_dock(show);
}

#[cfg(not(target_os = "macos"))]
pub fn set_show_in_dock(_show: bool) {}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn install(_cx: &mut gpui_kit::App, _window: gpui_kit::AnyWindowHandle) -> bool {
    false
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn hide(_window: &gpui_kit::Window) {}

/// Without a tray the window is never hidden, only possibly minimized or
/// behind others: ask the window manager to bring it forward.
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn show(cx: &mut gpui_kit::AsyncApp, window: gpui_kit::AnyWindowHandle) {
    use gpui_kit::AppContext as _;
    let _ = cx.update_window(window, |_, window, _| window.activate_window());
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn set_battery(_status: Option<BatteryStatus>) {}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn refresh_labels() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_and_menu_format_battery_and_charging() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        assert_eq!(format_tooltip(None), "OpenMouse Desktop");
        assert_eq!(format_menu_status(None), "OpenMouse Desktop");

        let status = BatteryStatus {
            name: "Superlight 2".into(),
            percent: 84,
            charging: false,
            theme: TrayBatteryTheme::Classic,
            alert_threshold: 15,
            estimate: None,
            light_taskbar: false,
            ink: None,
        };
        assert_eq!(format_tooltip(Some(&status)), "Superlight 2 - 84%");
        assert_eq!(format_menu_status(Some(&status)), "Superlight 2 · 84%");

        let charging = BatteryStatus { charging: true, ..status.clone() };
        assert_eq!(format_tooltip(Some(&charging)), "Superlight 2 - 84% (Charging)");
        assert_eq!(format_menu_status(Some(&charging)), "Superlight 2 · 84% (Charging)");

        let draining = BatteryStatus { estimate: Some("about 15h of use left".into()), ..status.clone() };
        assert_eq!(format_tooltip(Some(&draining)), "Superlight 2 - 84% - about 15h of use left");
        assert_eq!(format_menu_status(Some(&draining)), "Superlight 2 · 84%");

        let filling = BatteryStatus { charging: true, estimate: Some("full in about 40m".into()), ..status };
        assert_eq!(format_tooltip(Some(&filling)), "Superlight 2 - 84% (Charging) - full in about 40m");
    }

    #[test]
    fn a_tray_entry_matches_its_exe_directly_or_through_a_known_folder() {
        let Ok(root) = std::env::var("ProgramW6432") else { return };
        let exe = &format!(r"{root}\OpenMouse Desktop\OpenMouse Desktop.exe");
        assert!(same_exe(&format!(r"{}\openmouse desktop\OpenMouse Desktop.exe", root.to_lowercase()), exe));
        assert!(same_exe(r"{6D809377-6AF0-444B-8957-A3773F02200E}\OpenMouse Desktop\OpenMouse Desktop.exe", exe));
        assert!(!same_exe(r"C:\Other\OpenMouse Desktop.exe", exe));
        assert!(!same_exe(r"{6D809377-6AF0-444B-8957-A3773F02200E}", exe));
        assert!(!same_exe(r"{6D809377-6AF0-444B-8957-A3773F02200E}\OpenMouse Desktop\OpenMouse Desktop.exe", r"D:\Portable\OpenMouse Desktop\OpenMouse Desktop.exe"));
    }

    #[test]
    fn battery_icon_renders_valid_32x32_rgba_for_all_themes_and_ranges() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        for theme in TrayBatteryTheme::ALL {
            for (pct, charging) in [(0, false), (10, false), (20, false), (45, false), (84, false), (100, true)] {
                let rgba = render_battery_rgba(pct, charging, theme, 15, false, None);
                assert_eq!(rgba.len(), 32 * 32 * 4);
                assert_eq!(px_at(&rgba, 0, 0)[3], 0);
            }
        }
        // Classic: 0% has empty interior; 100% fills the full interior; colors match level.
        assert_eq!(px_at(&render_battery_rgba(0, false, TrayBatteryTheme::Classic, 15, false, None), 6, 16)[3], 0);
        assert_eq!(px_at(&render_battery_rgba(10, false, TrayBatteryTheme::Classic, 15, false, None), 6, 16), [239, 68, 68, 255]);
        assert_eq!(px_at(&render_battery_rgba(40, false, TrayBatteryTheme::Classic, 15, false, None), 6, 16), [245, 158, 11, 255]);
        assert_eq!(px_at(&render_battery_rgba(85, false, TrayBatteryTheme::Classic, 15, false, None), 6, 16), [34, 197, 94, 255]);
        assert_eq!(px_at(&render_battery_rgba(100, false, TrayBatteryTheme::Classic, 15, false, None), 22, 16), [34, 197, 94, 255]);
        // Minimal: stays monochrome above 15%, turns red at <= 15%.
        assert_eq!(px_at(&render_battery_rgba(85, false, TrayBatteryTheme::Minimal, 15, false, None), 6, 16), [244, 244, 248, 255]);
        assert_eq!(px_at(&render_battery_rgba(15, false, TrayBatteryTheme::Minimal, 15, false, None), 6, 16), [239, 68, 68, 255]);
        // Percent: plain transparent background (no box/bar), white -> yellow -> red at alert_threshold.
        let p_high = render_battery_rgba(71, false, TrayBatteryTheme::Percent, 20, false, None);
        assert_eq!(px_at(&p_high, 16, 28)[3], 0);
        assert_eq!(px_at(&p_high, 1, 6), [255, 255, 255, 255]);
        let p_warn = render_battery_rgba(35, false, TrayBatteryTheme::Percent, 20, false, None);
        assert_eq!(px_at(&p_warn, 4, 6), [250, 204, 21, 255]);
        let p_alert = render_battery_rgba(20, false, TrayBatteryTheme::Percent, 20, false, None);
        assert_eq!(px_at(&p_alert, 4, 6), [239, 68, 68, 255]);
    }

    #[test]
    fn a_light_taskbar_gets_dark_outlines_and_digits_but_keeps_level_colors() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let classic = render_battery_rgba(85, false, TrayBatteryTheme::Classic, 15, true, None);
        assert_eq!(px_at(&classic, 2, 16), [64, 68, 78, 255]);
        assert_eq!(px_at(&classic, 6, 16), [34, 197, 94, 255]);
        assert_eq!(px_at(&render_battery_rgba(85, false, TrayBatteryTheme::Minimal, 15, true, None), 6, 16), [40, 42, 50, 255]);
        assert_eq!(px_at(&render_battery_rgba(10, false, TrayBatteryTheme::Classic, 15, true, None), 2, 16), [239, 68, 68, 255]);
        assert_eq!(px_at(&render_battery_rgba(71, false, TrayBatteryTheme::Percent, 20, true, None), 1, 6), [32, 34, 42, 255]);
        assert_eq!(px_at(&render_battery_rgba(35, false, TrayBatteryTheme::Percent, 20, true, None), 4, 6), [180, 120, 0, 255]);
        assert_eq!(px_at(&render_battery_rgba(85, false, TrayBatteryTheme::Classic, 15, false, None), 2, 16), [218, 222, 230, 255]);
    }

    #[test]
    fn badge_fills_the_pill_up_to_the_level_and_turns_red_when_low() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        assert_eq!(TrayBatteryTheme::parse("badge"), TrayBatteryTheme::Badge);
        let dark = render_battery_rgba(69, false, TrayBatteryTheme::Badge, 15, false, None);
        assert_eq!(px_at(&dark, 2, 16), [244, 244, 248, 255]);
        assert_eq!(px_at(&dark, 30, 16), [128, 132, 142, 255]);
        assert_eq!(px_at(&dark, 8, 8), [24, 24, 28, 255]);
        assert_eq!(px_at(&dark, 22, 8), [24, 24, 28, 255]);
        assert_eq!(px_at(&dark, 0, 6)[3], 0);
        let light = render_battery_rgba(69, false, TrayBatteryTheme::Badge, 15, true, None);
        assert_eq!(px_at(&light, 2, 16), [40, 42, 50, 255]);
        assert_eq!(px_at(&light, 8, 8), [255, 255, 255, 255]);
        assert_eq!(px_at(&light, 22, 8), [24, 24, 28, 255]);
        let low = render_battery_rgba(15, false, TrayBatteryTheme::Badge, 15, false, None);
        assert_eq!(px_at(&low, 2, 16), [239, 68, 68, 255]);
        assert_eq!(px_at(&low, 30, 16), [153, 27, 27, 255]);
        let charging = render_battery_rgba(15, true, TrayBatteryTheme::Badge, 15, false, None);
        assert_eq!(px_at(&charging, 2, 16), [52, 211, 153, 255]);
        let native = render_badge_rgba(69, false, 15, false, None, 1);
        assert_eq!(native.len(), 16 * 16 * 4);
        let px16 = |x: usize, y: usize| -> [u8; 4] { let i = (y * 16 + x) * 4; [native[i], native[i + 1], native[i + 2], native[i + 3]] };
        assert_eq!(px16(1, 8), [244, 244, 248, 255]);
        assert_eq!(px16(14, 8), [128, 132, 142, 255]);
        assert_eq!(px16(4, 4), [24, 24, 28, 255]);
    }

    #[test]
    fn theme_tray_ink_replaces_primary_ink() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let custom = [18, 52, 86, 255];
        let minimal = render_battery_rgba(85, false, TrayBatteryTheme::Minimal, 15, false, Some(custom));
        assert_eq!(px_at(&minimal, 6, 16), custom);
        let classic = render_battery_rgba(85, false, TrayBatteryTheme::Classic, 15, false, Some(custom));
        assert_eq!(px_at(&classic, 2, 16), custom);
        let percent = render_battery_rgba(71, false, TrayBatteryTheme::Percent, 20, false, Some(custom));
        assert_eq!(px_at(&percent, 1, 6), custom);
        let badge = render_battery_rgba(69, false, TrayBatteryTheme::Badge, 15, false, Some(custom));
        assert_eq!(px_at(&badge, 2, 16), custom);
        assert_eq!(px_at(&badge, 8, 8), [255, 255, 255, 255]);
        let pill = render_battery_rgba(50, false, TrayBatteryTheme::Pill, 15, false, Some(custom));
        assert_eq!(px_at(&pill, 29, 16), custom);
    }

    #[test]
    fn outline_charging_bolt_contrasts_on_both_filled_and_empty_interior() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let white = [255, 255, 255, 255];
        let dark = [24, 24, 28, 255];

        // Minimal on dark taskbar at 29%: bolt sits in empty interior -> white (not dark-on-dark).
        let min_dark_low = render_battery_rgba(29, true, TrayBatteryTheme::Minimal, 15, false, None);
        assert_eq!(px_at(&min_dark_low, 14, 15), white);

        // Minimal on dark taskbar at 50%: fill ends at x=14 -> left bolt pixel is dark on white fill, right is white on empty.
        let min_dark_mid = render_battery_rgba(50, true, TrayBatteryTheme::Minimal, 15, false, None);
        assert_eq!(px_at(&min_dark_mid, 12, 15), dark);
        assert_eq!(px_at(&min_dark_mid, 15, 15), white);

        // Minimal on dark taskbar at 100%: bolt is dark on white fill.
        let min_dark_full = render_battery_rgba(100, true, TrayBatteryTheme::Minimal, 15, false, None);
        assert_eq!(px_at(&min_dark_full, 14, 15), dark);

        // Minimal on light taskbar at 29% -> dark on empty; at 100% -> white on dark fill.
        let min_light_low = render_battery_rgba(29, true, TrayBatteryTheme::Minimal, 15, true, None);
        assert_eq!(px_at(&min_light_low, 14, 15), dark);
        let min_light_full = render_battery_rgba(100, true, TrayBatteryTheme::Minimal, 15, true, None);
        assert_eq!(px_at(&min_light_full, 14, 15), white);

        // Classic on light taskbar at 29%: empty interior gets dark bolt instead of white-on-light.
        let classic_light_low = render_battery_rgba(29, true, TrayBatteryTheme::Classic, 15, true, None);
        assert_eq!(px_at(&classic_light_low, 14, 15), dark);
        let classic_light_full = render_battery_rgba(100, true, TrayBatteryTheme::Classic, 15, true, None);
        assert_eq!(px_at(&classic_light_full, 14, 15), white);
    }

    #[test]
    fn theme_tray_ink_light_and_charging_contrast() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let light_custom = [240, 238, 230, 255];
        let badge = render_battery_rgba(69, false, TrayBatteryTheme::Badge, 15, false, Some(light_custom));
        assert_eq!(px_at(&badge, 2, 16), light_custom);
        assert_eq!(px_at(&badge, 8, 8), [24, 24, 28, 255]);
        let minimal = render_battery_rgba(50, true, TrayBatteryTheme::Minimal, 15, false, Some(light_custom));
        assert_eq!(px_at(&minimal, 12, 15), [24, 24, 28, 255]);
        assert_eq!(px_at(&minimal, 15, 15), light_custom);
        let dark_custom = [18, 52, 86, 255];
        let minimal_dark = render_battery_rgba(50, true, TrayBatteryTheme::Minimal, 15, false, Some(dark_custom));
        assert_eq!(px_at(&minimal_dark, 12, 15), [255, 255, 255, 255]);
        assert_eq!(px_at(&minimal_dark, 15, 15), dark_custom);
    }

    #[test]
    fn theme_tray_ink_warning_and_low_colors() {
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 32 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let warn_dark_panel_dark_ink = render_battery_rgba(35, false, TrayBatteryTheme::Percent, 20, false, Some([18, 52, 86, 255]));
        assert_eq!(px_at(&warn_dark_panel_dark_ink, 4, 6), [250, 204, 21, 255]);
        let warn_dark_panel_light_ink = render_battery_rgba(35, false, TrayBatteryTheme::Percent, 20, false, Some([240, 238, 230, 255]));
        assert_eq!(px_at(&warn_dark_panel_light_ink, 4, 6), [250, 204, 21, 255]);
        let warn_light_panel_light_ink = render_battery_rgba(35, false, TrayBatteryTheme::Percent, 20, true, Some([240, 238, 230, 255]));
        assert_eq!(px_at(&warn_light_panel_light_ink, 4, 6), [180, 120, 0, 255]);
        let low = render_battery_rgba(20, false, TrayBatteryTheme::Percent, 20, false, Some([18, 52, 86, 255]));
        assert_eq!(px_at(&low, 4, 6), [239, 68, 68, 255]);
    }

    #[test]
    fn tray_ink_color_stores_and_clears() {
        let theme = crate::marketplace::parse_css_theme("tray", ":root { --tray-fg: #112233; }").unwrap();
        set_tray_ink_color(theme.tray_ink);
        assert_eq!(tray_ink_color(), Some([0x11, 0x22, 0x33, 0xff]));
        set_tray_ink_color(None);
        assert_eq!(tray_ink_color(), None);
    }
}
