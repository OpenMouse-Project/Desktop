//! Visual CSS Theme Studio: create, live-preview, edit, save, and publish
//! custom themes with full control over colors, typography, ASCII art,
//! geometry, surfaces, gradients, and custom backdrops.

use super::*;
use crate::marketplace::{
    build_theme_css_with_ascii, hsla_to_css_hex, parse_css_color, parse_css_theme, quote_css_string,
    sanitize_id, AsciiAnimate, AsciiArtMode, AsciiOrigin, AsciiPattern, AsciiThemeConfig,
    BackdropFit, BackdropThemeConfig, CssTheme, InstalledTheme, LayoutThemeConfig, NavStyle,
    TypographyConfig, UiDensity,
};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};

/// Eight core required color tokens in display order: `(css_var, label, default_hex)`.
const CORE_COLOR_SLOTS: [(&str, &str, &str); 8] = [
    ("bg", "Background", "#111318"),
    ("sidebar", "Sidebar", "#0c0e12"),
    ("muted", "Muted / Chip", "#1b1f27"),
    ("border", "Border", "#2a2f3a"),
    ("fg", "Text", "#f1f5f9"),
    ("muted-fg", "Muted text", "#94a3b8"),
    ("accent", "Accent", "#38bdf8"),
    ("danger", "Danger", "#f43f5e"),
];

/// Seven optional semantic & surface color tokens: `(css_var, label, placeholder_hex)`.
const EXTRA_COLOR_SLOTS: [(&str, &str, &str); 7] = [
    ("card", "Card surface", "#161922"),
    ("titlebar", "Titlebar", "#0a0c10"),
    ("success", "Success", "#22c55e"),
    ("warning", "Warning", "#f59e0b"),
    ("info", "Info", "#38bdf8"),
    ("selection", "Selection", "#264f78"),
    ("input", "Input fill", "#151821"),
];

/// All CSS variables managed directly by visual controls (so extra hand-written CSS
/// properties are preserved when syncing Visual -> CSS without duplicating managed keys).
const MANAGED_CSS_KEYS: &[&str] = &[
    "bg", "background", "ink",
    "sidebar",
    "muted", "surface",
    "border", "line",
    "fg", "foreground", "text",
    "muted-fg", "muted-foreground", "faint", "subtext",
    "accent", "primary",
    "danger", "error", "red",
    "card", "card-bg", "panel",
    "titlebar", "title-bar",
    "success", "green",
    "warning", "warn", "amber", "yellow",
    "info", "blue", "cyan",
    "selection", "highlight",
    "input", "input-bg",
    "font-family", "font", "ui-font",
    "mono-font-family", "mono-font", "font-mono",
    "font-size", "ui-font-size",
    "mono-font-size", "font-mono-size",
    "font-file", "ui-font-file",
    "mono-font-file",
    "ascii-enabled", "ascii",
    "ascii-pattern", "ascii-style", "ascii-mode",
    "ascii-chars", "ascii-ramp", "ascii-charset",
    "ascii-origin", "ascii-anchor", "ascii-position",
    "ascii-opacity", "ascii-alpha",
    "ascii-color", "ascii-ink",
    "ascii-size", "ascii-font-size",
    "ascii-scale", "ascii-density",
    "ascii-reach", "ascii-fade",
    "ascii-animate", "ascii-animation",
    "ascii-seed",
    "ascii-art", "ascii-text",
    "ascii-art-mode", "ascii-repeat",
    "radius", "border-radius",
    "radius-lg", "card-radius", "panel-radius",
    "border-width", "stroke-width",
    "border-opacity", "border-alpha",
    "card-opacity", "panel-opacity", "surface-opacity",
    "sidebar-opacity", "sidebar-alpha",
    "sidebar-width",
    "nav-style", "sidebar-nav-style",
    "density", "ui-density", "spacing",
    "shadow", "shadows",
    "bg-gradient-from", "gradient-from",
    "bg-gradient-to", "gradient-to",
    "bg-gradient-angle", "gradient-angle",
    "bg-gradient-opacity", "gradient-opacity",
    "bg-image", "background-image", "wallpaper",
    "bg-image-opacity", "background-image-opacity",
    "bg-image-fit", "background-size",
];

/// Quick character ramp presets for the ASCII art generator.
const ASCII_RAMP_PRESETS: [(&str, &str); 6] = [
    ("Classic", " .:-=+*x#%@"),
    ("Blocks", " ░▒▓█"),
    ("Braille", " ⠁⠃⠇⠏⠟⠿⡿⣿"),
    ("Binary", " 01"),
    ("Minimal", " .·+×✦"),
    ("Cyber", " /\\|_-=+*#"),
];

/// Built-in custom ASCII art snippets for one-click inspiration.
const CUSTOM_ART_SAMPLES: [(&str, &str); 4] = [
    (
        "Mouse",
        "   .---.\n  /  |  \\\n |   |   |\n |  (_)  |\n |       |\n |       |\n  \\     /\n   '---'",
    ),
    (
        "OpenMouse",
        "  ___  ___ \n / _ \\|  \\/  |\n| (_) | |\\/| |\n \\___/|_|  |_|",
    ),
    (
        "Diamond",
        "    /\\\n   /  \\\n  / /\\ \\\n / /  \\ \\\n \\ \\  / /\n  \\ \\/ /\n   \\  /\n    \\/",
    ),
    (
        "Cat",
        "  /\\_/\\\n ( o.o )\n  > ^ <",
    ),
];

/// Complete starter presets showcasing colors, ASCII patterns, geometry, and backdrops.
struct StudioPreset {
    label: &'static str,
    is_light: bool,
    colors: [&'static str; 8],
    ascii_pattern: AsciiPattern,
    ascii_chars: Option<&'static str>,
    ascii_origin: AsciiOrigin,
    ascii_opacity: Option<f32>,
    radius: Option<f32>,
    border_width: f32,
    nav_style: NavStyle,
    density: UiDensity,
    shadow: bool,
    gradient: Option<(&'static str, &'static str, f32, f32)>,
}

const STUDIO_PRESETS: [StudioPreset; 7] = [
    StudioPreset {
        label: "Midnight",
        is_light: false,
        colors: ["#111318", "#0c0e12", "#1b1f27", "#2a2f3a", "#f1f5f9", "#94a3b8", "#38bdf8", "#f43f5e"],
        ascii_pattern: AsciiPattern::Clouds,
        ascii_chars: None,
        ascii_origin: AsciiOrigin::TopRight,
        ascii_opacity: None,
        radius: Some(8.0),
        border_width: 1.0,
        nav_style: NavStyle::Pill,
        density: UiDensity::Comfortable,
        shadow: true,
        gradient: None,
    },
    StudioPreset {
        label: "Catppuccin",
        is_light: false,
        colors: ["#1e1e2e", "#181825", "#313244", "#45475a", "#cdd6f4", "#a6adc8", "#cba6f7", "#f38ba8"],
        ascii_pattern: AsciiPattern::Clouds,
        ascii_chars: Some(" .·+×✦"),
        ascii_origin: AsciiOrigin::TopRight,
        ascii_opacity: Some(0.11),
        radius: Some(12.0),
        border_width: 1.0,
        nav_style: NavStyle::Pill,
        density: UiDensity::Comfortable,
        shadow: true,
        gradient: None,
    },
    StudioPreset {
        label: "Terminal",
        is_light: false,
        colors: ["#060a07", "#09100b", "#101c13", "#1e4228", "#d8ffe3", "#6ba87c", "#22ff66", "#ff4757"],
        ascii_pattern: AsciiPattern::Matrix,
        ascii_chars: Some(" 01.:+*#@"),
        ascii_origin: AsciiOrigin::Full,
        ascii_opacity: Some(0.14),
        radius: Some(0.0),
        border_width: 1.0,
        nav_style: NavStyle::Outline,
        density: UiDensity::Compact,
        shadow: false,
        gradient: None,
    },
    StudioPreset {
        label: "Synthwave",
        is_light: false,
        colors: ["#120c1f", "#18102b", "#23173d", "#3c2963", "#f3e8ff", "#a48ec9", "#ff4fd8", "#ff477e"],
        ascii_pattern: AsciiPattern::Waves,
        ascii_chars: Some(" ░▒▓█"),
        ascii_origin: AsciiOrigin::BottomRight,
        ascii_opacity: Some(0.13),
        radius: Some(12.0),
        border_width: 1.0,
        nav_style: NavStyle::Pill,
        density: UiDensity::Comfortable,
        shadow: true,
        gradient: Some(("#ff4fd8", "#38d9ff", 135.0, 0.14)),
    },
    StudioPreset {
        label: "Tokyo Night",
        is_light: false,
        colors: ["#1a1b26", "#16161e", "#292e42", "#3b4261", "#c0caf5", "#787c99", "#7aa2f7", "#f7768e"],
        ascii_pattern: AsciiPattern::Topo,
        ascii_chars: Some(" .:-=+*#%"),
        ascii_origin: AsciiOrigin::TopRight,
        ascii_opacity: Some(0.11),
        radius: Some(8.0),
        border_width: 1.0,
        nav_style: NavStyle::Bar,
        density: UiDensity::Comfortable,
        shadow: true,
        gradient: Some(("#7aa2f7", "#bb9af7", 150.0, 0.08)),
    },
    StudioPreset {
        label: "Nord",
        is_light: false,
        colors: ["#2e3440", "#272c36", "#3b4252", "#4c566a", "#eceff4", "#9aa7bc", "#88c0d0", "#bf616a"],
        ascii_pattern: AsciiPattern::Rings,
        ascii_chars: None,
        ascii_origin: AsciiOrigin::Center,
        ascii_opacity: Some(0.09),
        radius: Some(10.0),
        border_width: 1.0,
        nav_style: NavStyle::Pill,
        density: UiDensity::Spacious,
        shadow: true,
        gradient: None,
    },
    StudioPreset {
        label: "Paper",
        is_light: true,
        colors: ["#f6f5f0", "#eceae2", "#e2dfd5", "#d1cdc0", "#18181b", "#6b6b70", "#2563eb", "#dc2626"],
        ascii_pattern: AsciiPattern::Grid,
        ascii_chars: Some(" .·+"),
        ascii_origin: AsciiOrigin::Full,
        ascii_opacity: Some(0.12),
        radius: Some(6.0),
        border_width: 1.0,
        nav_style: NavStyle::Solid,
        density: UiDensity::Comfortable,
        shadow: false,
        gradient: None,
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StudioTab {
    Colors,
    Typography,
    Ascii,
    Layout,
}

impl StudioTab {
    const ALL: [StudioTab; 4] = [
        StudioTab::Colors,
        StudioTab::Typography,
        StudioTab::Ascii,
        StudioTab::Layout,
    ];

    fn label(self) -> &'static str {
        match self {
            StudioTab::Colors => "Colors",
            StudioTab::Typography => "Typography",
            StudioTab::Ascii => "ASCII Art",
            StudioTab::Layout => "Layout & Backdrop",
        }
    }
}

static STUDIO_SESSION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Formats a CSS numeric value without rounding away fractional overrides.
fn fmt_css_num(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Live state for the open Theme Studio editor.
#[derive(Default)]
struct StudioPreviewCache {
    draft_id: String,
    draft_css: String,
    draft_theme: Option<CssTheme>,
    ascii_fingerprint: u64,
    ascii_enabled: bool,
    ascii_lines: Vec<String>,
    backdrop_image_key: Option<String>,
    backdrop_image_path: Option<std::path::PathBuf>,
}

pub(super) struct ThemeStudio {
    session_id: u64,
    backdrop_image_req_id: u64,
    editing_id: Option<String>,
    tab: StudioTab,
    name: Entity<InputState>,
    author: Entity<InputState>,
    description: Entity<InputState>,
    is_light: bool,
    /// Core 8 hex inputs & pickers (`CORE_COLOR_SLOTS`).
    colors: Vec<Entity<InputState>>,
    pickers: Vec<Entity<ColorPickerState>>,
    /// Optional 7 semantic/surface inputs & pickers (`EXTRA_COLOR_SLOTS`).
    extra_colors: Vec<Entity<InputState>>,
    extra_pickers: Vec<Entity<ColorPickerState>>,
    /// Typography fields + cached system/custom font list.
    ui_font: Entity<InputState>,
    mono_font: Entity<InputState>,
    font_search: Entity<InputState>,
    available_fonts: Vec<String>,
    typography: TypographyConfig,
    /// ASCII art fields & state.
    ascii: AsciiThemeConfig,
    ascii_chars_input: Entity<InputState>,
    ascii_color_input: Entity<InputState>,
    ascii_color_picker: Entity<ColorPickerState>,
    ascii_art_editor: Entity<EditorState>,
    /// Layout & backdrop fields.
    layout: LayoutThemeConfig,
    backdrop: BackdropThemeConfig,
    grad_from_input: Entity<InputState>,
    grad_from_picker: Entity<ColorPickerState>,
    grad_to_input: Entity<InputState>,
    grad_to_picker: Entity<ColorPickerState>,
    /// Raw CSS code editor synced bidirectionally with every visual control.
    css_editor: Entity<EditorState>,
    syncing: bool,
    preview_cache: std::cell::RefCell<StudioPreviewCache>,
    _subs: Vec<Subscription>,
}

impl ThemeStudio {
    fn open(
        existing: Option<&InstalledTheme>,
        default_author: Option<String>,
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) -> Self {
        let (
            editing_id,
            name_v,
            author_v,
            desc_v,
            is_light,
            hexes,
            extra_hexes,
            typography,
            ascii,
            layout,
            backdrop,
            initial_raw_css,
        ) = match existing {
            Some(inst) => {
                let t = &inst.theme;
                let raw = std::fs::read_to_string(&inst.path).ok();
                (
                    Some(t.id.clone()),
                    t.name.clone(),
                    t.author.clone(),
                    t.description.clone(),
                    t.is_light,
                    [
                        hsla_to_css_hex(t.bg),
                        hsla_to_css_hex(t.sidebar),
                        hsla_to_css_hex(t.muted),
                        hsla_to_css_hex(t.border),
                        hsla_to_css_hex(t.fg),
                        hsla_to_css_hex(t.muted_fg),
                        hsla_to_css_hex(t.accent),
                        hsla_to_css_hex(t.danger.unwrap_or_else(|| parse_css_color("#f43f5e").unwrap())),
                    ],
                    [
                        t.card.map(hsla_to_css_hex).unwrap_or_default(),
                        t.titlebar.map(hsla_to_css_hex).unwrap_or_default(),
                        t.success.map(hsla_to_css_hex).unwrap_or_default(),
                        t.warning.map(hsla_to_css_hex).unwrap_or_default(),
                        t.info.map(hsla_to_css_hex).unwrap_or_default(),
                        t.selection.map(hsla_to_css_hex).unwrap_or_default(),
                        t.input.map(hsla_to_css_hex).unwrap_or_default(),
                    ],
                    t.typography.clone(),
                    t.ascii.clone(),
                    t.layout.clone(),
                    t.backdrop.clone(),
                    raw,
                )
            }
            None => (
                None,
                "My Custom Theme".to_string(),
                default_author.unwrap_or_else(|| "Community".to_string()),
                "Custom CSS theme for OpenMouse Desktop.".to_string(),
                false,
                CORE_COLOR_SLOTS.map(|(_, _, hex)| hex.to_string()),
                std::array::from_fn(|_| String::new()),
                TypographyConfig::default(),
                AsciiThemeConfig::default(),
                LayoutThemeConfig::default(),
                BackdropThemeConfig::default(),
                None,
            ),
        };

        let name = cx.new(|cx| InputState::new(window, cx).default_value(name_v.clone()));
        let author = cx.new(|cx| InputState::new(window, cx).default_value(author_v.clone()));
        let description = cx.new(|cx| InputState::new(window, cx).default_value(desc_v.clone()));

        let colors: Vec<Entity<InputState>> = hexes
            .iter()
            .map(|hex| {
                let val = hex.clone();
                cx.new(|cx| InputState::new(window, cx).default_value(val))
            })
            .collect();
        let pickers: Vec<Entity<ColorPickerState>> = hexes
            .iter()
            .map(|hex| {
                let initial = parse_css_color(hex).unwrap_or(Hsla { h: 0.0, s: 0.0, l: 0.5, a: 1.0 });
                cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial))
            })
            .collect();

        let extra_colors: Vec<Entity<InputState>> = extra_hexes
            .iter()
            .zip(EXTRA_COLOR_SLOTS.iter())
            .map(|(hex, &(_, _, placeholder))| {
                let val = hex.clone();
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(val))
            })
            .collect();
        let extra_pickers: Vec<Entity<ColorPickerState>> = extra_hexes
            .iter()
            .zip(EXTRA_COLOR_SLOTS.iter())
            .map(|(hex, &(_, _, fallback))| {
                let initial = parse_css_color(hex)
                    .or_else(|| parse_css_color(fallback))
                    .unwrap_or(Hsla { h: 0.0, s: 0.0, l: 0.5, a: 1.0 });
                cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial))
            })
            .collect();

        let ui_font_val = typography.font_family.clone().unwrap_or_default();
        let mono_font_val = typography.mono_font_family.clone().unwrap_or_default();
        let ui_font = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("System UI default")).default_value(ui_font_val));
        let mono_font = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("System Mono default")).default_value(mono_font_val));
        let font_search = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Filter installed fonts…")));
        let available_fonts = crate::theme::available_font_families(cx);

        let ascii_chars_val = ascii.chars.clone().unwrap_or_default();
        let ascii_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(super::ascii::DEFAULT_ASCII_RAMP)
                .default_value(ascii_chars_val)
        });
        let ascii_col_val = ascii.color.map(hsla_to_css_hex).unwrap_or_default();
        let ascii_color_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Follow accent")).default_value(ascii_col_val.clone()));
        let ascii_color_picker = {
            let init = ascii.color.unwrap_or_else(|| parse_css_color("#38bdf8").unwrap());
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(init))
        };
        let ascii_art_val = ascii.custom_art.clone().unwrap_or_default();
        let ascii_art_editor = cx.new(|cx| EditorState::new(window, cx).default_value(ascii_art_val));

        let gf_val = backdrop.gradient_from.map(hsla_to_css_hex).unwrap_or_default();
        let gt_val = backdrop.gradient_to.map(hsla_to_css_hex).unwrap_or_default();
        let grad_from_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("None")).default_value(gf_val));
        let grad_from_picker = {
            let init = backdrop.gradient_from.unwrap_or_else(|| parse_css_color("#38bdf8").unwrap());
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(init))
        };
        let grad_to_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Transparent")).default_value(gt_val));
        let grad_to_picker = {
            let init = backdrop.gradient_to.unwrap_or_else(|| parse_css_color("#a855f7").unwrap());
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(init))
        };

        let initial_css = initial_raw_css.unwrap_or_else(|| {
            let pairs: Vec<(&str, &str)> = CORE_COLOR_SLOTS
                .iter()
                .zip(hexes.iter())
                .map(|((var, _, _), val)| (*var, val.as_str()))
                .collect();
            build_theme_css_with_ascii(&name_v, &author_v, "1.0.0", &desc_v, is_light, &pairs, None)
        });
        let css_editor = cx.new(|cx| EditorState::new(window, cx).default_value(initial_css));

        let mut subs = Vec::new();
        for entity in [
            &name,
            &author,
            &description,
            &ui_font,
            &mono_font,
            &ascii_chars_input,
            &ascii_color_input,
            &grad_from_input,
            &grad_to_input,
        ]
        .into_iter()
        .chain(colors.iter())
        .chain(extra_colors.iter())
        {
            subs.push(cx.subscribe_in(entity, window, |this: &mut AppView, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_studio_visual_to_css(window, cx);
                }
            }));
        }
        subs.push(cx.subscribe_in(&font_search, window, |_: &mut AppView, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&ascii_art_editor, window, |this: &mut AppView, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_studio_visual_to_css(window, cx);
            }
        }));
        for (idx, picker) in pickers.iter().enumerate() {
            subs.push(cx.subscribe_in(
                picker,
                window,
                move |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                    if let ColorPickerEvent::Change(Some(color)) = event {
                        this.sync_studio_core_picker(idx, *color, window, cx);
                    }
                },
            ));
        }
        for (idx, picker) in extra_pickers.iter().enumerate() {
            subs.push(cx.subscribe_in(
                picker,
                window,
                move |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                    if let ColorPickerEvent::Change(Some(color)) = event {
                        this.sync_studio_extra_picker(idx, *color, window, cx);
                    }
                },
            ));
        }
        subs.push(cx.subscribe_in(
            &ascii_color_picker,
            window,
            |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.sync_studio_single_picker(SinglePicker::Ascii, *color, window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &grad_from_picker,
            window,
            |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.sync_studio_single_picker(SinglePicker::GradFrom, *color, window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &grad_to_picker,
            window,
            |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.sync_studio_single_picker(SinglePicker::GradTo, *color, window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(&css_editor, window, |this: &mut AppView, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_studio_css_to_visual(window, cx);
            }
        }));

        Self {
            editing_id,
            tab: StudioTab::Colors,
            name,
            author,
            description,
            is_light,
            colors,
            pickers,
            extra_colors,
            extra_pickers,
            ui_font,
            mono_font,
            font_search,
            available_fonts,
            typography,
            ascii,
            ascii_chars_input,
            ascii_color_input,
            ascii_color_picker,
            ascii_art_editor,
            layout,
            backdrop,
            grad_from_input,
            grad_from_picker,
            grad_to_input,
            grad_to_picker,
            css_editor,
            syncing: false,
            preview_cache: std::cell::RefCell::new(StudioPreviewCache::default()),
            session_id: STUDIO_SESSION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            backdrop_image_req_id: 0,
            _subs: subs,
        }
    }

    fn draft_css(&self, cx: &App) -> (String, String) {
        let name = self.name.read(cx).value().trim().to_string();
        let name = if name.is_empty() { "Custom Theme".to_string() } else { name };
        let author = self.author.read(cx).value().trim().to_string();
        let author = if author.is_empty() { "Community".to_string() } else { author };
        let desc = self.description.read(cx).value().trim().to_string();
        let id = self.editing_id.clone().unwrap_or_else(|| sanitize_id(&name));

        let raw = self.css_editor.read(cx).value().to_string();
        let version = crate::marketplace::parse_metadata_comments(&raw)
            .remove("version")
            .unwrap_or_else(|| "1.0.0".to_string());

        let mut tokens: Vec<(String, String)> = Vec::new();

        // Core 8 palette colors.
        for ((var, _, _), input) in CORE_COLOR_SLOTS.iter().zip(self.colors.iter()) {
            let val = input.read(cx).value().trim().to_string();
            if !val.is_empty() {
                tokens.push(((*var).to_string(), val));
            }
        }
        // Optional semantic / surface colors.
        for ((var, _, _), input) in EXTRA_COLOR_SLOTS.iter().zip(self.extra_colors.iter()) {
            let val = input.read(cx).value().trim().to_string();
            if !val.is_empty() {
                tokens.push(((*var).to_string(), val));
            }
        }

        // Typography.
        let ui_font = self.ui_font.read(cx).value().trim().to_string();
        if !ui_font.is_empty() {
            tokens.push(("font-family".to_string(), quote_css_string(&ui_font)));
        }
        let mono_font = self.mono_font.read(cx).value().trim().to_string();
        if !mono_font.is_empty() {
            tokens.push(("mono-font-family".to_string(), quote_css_string(&mono_font)));
        }
        if let Some(sz) = self.typography.font_size {
            tokens.push(("font-size".to_string(), format!("{}px", fmt_css_num(sz))));
        }
        if let Some(sz) = self.typography.mono_font_size {
            tokens.push(("mono-font-size".to_string(), format!("{}px", fmt_css_num(sz))));
        }
        if let Some(file) = self.typography.font_file.as_deref().filter(|s| !s.is_empty()) {
            tokens.push(("font-file".to_string(), quote_css_string(file)));
        }
        if let Some(file) = self.typography.mono_font_file.as_deref().filter(|s| !s.is_empty()) {
            tokens.push(("mono-font-file".to_string(), quote_css_string(file)));
        }

        // ASCII art (always preserve configured settings even when currently disabled
        // or switched away from Custom so re-enabling restores them).
        if !self.ascii.enabled {
            tokens.push(("ascii-enabled".to_string(), "false".to_string()));
        }
        if self.ascii.pattern != AsciiPattern::Clouds {
            tokens.push(("ascii-pattern".to_string(), self.ascii.pattern.as_str().to_string()));
        }
        let chars_val = self.ascii_chars_input.read(cx).value().to_string();
        if !chars_val.is_empty() {
            tokens.push(("ascii-chars".to_string(), quote_css_string(&chars_val)));
        }
        if self.ascii.origin != AsciiOrigin::TopRight {
            tokens.push(("ascii-origin".to_string(), self.ascii.origin.as_str().to_string()));
        }
        if let Some(op) = self.ascii.opacity {
            tokens.push(("ascii-opacity".to_string(), fmt_css_num(op)));
        }
        let ascii_col = self.ascii_color_input.read(cx).value().trim().to_string();
        if !ascii_col.is_empty() {
            tokens.push(("ascii-color".to_string(), ascii_col));
        }
        if let Some(sz) = self.ascii.font_size {
            tokens.push(("ascii-size".to_string(), format!("{}px", fmt_css_num(sz))));
        }
        if (self.ascii.scale - 1.0).abs() > 1e-4 {
            tokens.push(("ascii-scale".to_string(), fmt_css_num(self.ascii.scale)));
        }
        if (self.ascii.reach - 0.9).abs() > 1e-4 {
            tokens.push(("ascii-reach".to_string(), fmt_css_num(self.ascii.reach)));
        }
        if self.ascii.animate != AsciiAnimate::Sweep {
            tokens.push(("ascii-animate".to_string(), self.ascii.animate.as_str().to_string()));
        }
        if let Some(seed) = self.ascii.seed {
            tokens.push(("ascii-seed".to_string(), seed.to_string()));
        }
        if self.ascii.custom_art_mode != AsciiArtMode::Single {
            tokens.push(("ascii-art-mode".to_string(), self.ascii.custom_art_mode.as_str().to_string()));
        }

        // Layout & surfaces.
        if let Some(r) = self.layout.radius {
            tokens.push(("radius".to_string(), format!("{}px", fmt_css_num(r))));
        }
        if let Some(r) = self.layout.radius_lg {
            tokens.push(("radius-lg".to_string(), format!("{}px", fmt_css_num(r))));
        }
        if (self.layout.border_width - 1.0).abs() > 1e-4 {
            tokens.push(("border-width".to_string(), format!("{}px", fmt_css_num(self.layout.border_width))));
        }
        if let Some(op) = self.layout.border_opacity {
            tokens.push(("border-opacity".to_string(), fmt_css_num(op)));
        }
        if let Some(op) = self.layout.card_opacity {
            tokens.push(("card-opacity".to_string(), fmt_css_num(op)));
        }
        if let Some(op) = self.layout.sidebar_opacity {
            tokens.push(("sidebar-opacity".to_string(), fmt_css_num(op)));
        }
        if let Some(w) = self.layout.sidebar_width {
            tokens.push(("sidebar-width".to_string(), format!("{}px", fmt_css_num(w))));
        }
        if self.layout.nav_style != NavStyle::Pill {
            tokens.push(("nav-style".to_string(), self.layout.nav_style.as_str().to_string()));
        }
        if self.layout.density != UiDensity::Comfortable {
            tokens.push(("density".to_string(), self.layout.density.as_str().to_string()));
        }
        if !self.layout.shadow {
            tokens.push(("shadow".to_string(), "false".to_string()));
        }

        // Backdrop gradient & image.
        let gf = self.grad_from_input.read(cx).value().trim().to_string();
        let gt = self.grad_to_input.read(cx).value().trim().to_string();
        if !gf.is_empty() {
            tokens.push(("bg-gradient-from".to_string(), gf.clone()));
        }
        if !gt.is_empty() {
            tokens.push(("bg-gradient-to".to_string(), gt.clone()));
        }
        if !gf.is_empty() || !gt.is_empty() {
            if (self.backdrop.gradient_angle - 135.0).abs() > 1e-4 {
                tokens.push(("bg-gradient-angle".to_string(), fmt_css_num(self.backdrop.gradient_angle)));
            }
            if (self.backdrop.gradient_opacity - 0.35).abs() > 1e-4 {
                tokens.push(("bg-gradient-opacity".to_string(), fmt_css_num(self.backdrop.gradient_opacity)));
            }
        }
        if let Some(img) = self.backdrop.image.as_deref().filter(|s| !s.is_empty()) {
            tokens.push(("bg-image".to_string(), quote_css_string(img)));
            if (self.backdrop.image_opacity - 0.22).abs() > 1e-4 {
                tokens.push(("bg-image-opacity".to_string(), fmt_css_num(self.backdrop.image_opacity)));
            }
            if self.backdrop.image_fit != BackdropFit::Cover {
                tokens.push(("bg-image-fit".to_string(), self.backdrop.image_fit.as_str().to_string()));
            }
        }

        // Preserve any extra custom CSS variables the user typed directly in the editor.
        let mut extras: Vec<(String, String)> = crate::marketplace::parse_css_variables(&raw)
            .into_iter()
            .filter(|(k, _)| !MANAGED_CSS_KEYS.iter().any(|managed| managed == k))
            .collect();
        extras.sort();
        tokens.extend(extras);

        let pairs: Vec<(&str, &str)> = tokens
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let art_val = self.ascii_art_editor.read(cx).value().to_string();
        let art_block = if !art_val.trim().is_empty() {
            Some(art_val.as_str())
        } else {
            None
        };
        let css = build_theme_css_with_ascii(&name, &author, &version, &desc, self.is_light, &pairs, art_block);
        (id, css)
    }

    fn current_css(&self, cx: &App) -> (String, String) {
        let raw = self.css_editor.read(cx).value().to_string();
        let name = self.name.read(cx).value().trim().to_string();
        let id = self.editing_id.clone().unwrap_or_else(|| sanitize_id(&name));
        (id, raw)
    }

    fn draft_theme(&self, cx: &App) -> Option<CssTheme> {
        let (id, css) = self.current_css(cx);
        let mut cache = self.preview_cache.borrow_mut();
        if cache.draft_id == id && cache.draft_css == css {
            return cache.draft_theme.clone();
        }
        let parsed = parse_css_theme(&id, &css).ok();
        cache.draft_id = id;
        cache.draft_css = css;
        cache.draft_theme = parsed.clone();
        parsed
    }

    fn cached_ascii_preview(&self, config: &AsciiThemeConfig) -> Vec<String> {
        let fp = config.grid_fingerprint();
        let mut cache = self.preview_cache.borrow_mut();
        if cache.ascii_enabled == config.enabled && cache.ascii_fingerprint == fp && (!config.enabled || !cache.ascii_lines.is_empty()) {
            return cache.ascii_lines.clone();
        }
        let lines = super::ascii::ascii_preview_lines(config, 36, 13);
        cache.ascii_enabled = config.enabled;
        cache.ascii_fingerprint = fp;
        cache.ascii_lines = lines.clone();
        lines
    }

    fn cached_backdrop_image(&self, key: Option<&str>) -> Option<std::path::PathBuf> {
        let mut cache = self.preview_cache.borrow_mut();
        if cache.backdrop_image_key.as_deref() == key {
            return cache.backdrop_image_path.clone();
        }
        let resolved = key.and_then(crate::marketplace::resolve_theme_asset);
        cache.backdrop_image_key = key.map(str::to_string);
        cache.backdrop_image_path = resolved.clone();
        resolved
    }
}

#[derive(Clone, Copy)]
enum SinglePicker {
    Ascii,
    GradFrom,
    GradTo,
}

impl AppView {
    pub(super) fn open_theme_studio(
        &mut self,
        existing: Option<&InstalledTheme>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_author = self
            .settings
            .marketplace_session
            .as_ref()
            .map(|s| s.username.clone());
        self.theme_studio = Some(ThemeStudio::open(existing, default_author, window, cx));
        cx.notify();
    }

    pub(super) fn close_theme_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_studio = None;
        if self.marketplace_preview.is_some() {
            self.set_preview_theme(None, window, cx);
        } else {
            cx.notify();
        }
    }

    fn sync_studio_core_picker(
        &mut self,
        idx: usize,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let Some(input) = studio.colors.get(idx).cloned() else { return };
        studio.syncing = true;
        input.update(cx, |state, cx| state.set_value(hsla_to_css_hex(color), window, cx));
        self.finish_studio_visual_sync(window, cx);
    }

    fn sync_studio_extra_picker(
        &mut self,
        idx: usize,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let Some(input) = studio.extra_colors.get(idx).cloned() else { return };
        studio.syncing = true;
        input.update(cx, |state, cx| state.set_value(hsla_to_css_hex(color), window, cx));
        self.finish_studio_visual_sync(window, cx);
    }

    fn sync_studio_single_picker(
        &mut self,
        which: SinglePicker,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let input = match which {
            SinglePicker::Ascii => studio.ascii_color_input.clone(),
            SinglePicker::GradFrom => studio.grad_from_input.clone(),
            SinglePicker::GradTo => studio.grad_to_input.clone(),
        };
        studio.syncing = true;
        input.update(cx, |state, cx| state.set_value(hsla_to_css_hex(color), window, cx));
        self.finish_studio_visual_sync(window, cx);
    }

    fn finish_studio_visual_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(studio) = &mut self.theme_studio {
            let (_, css) = studio.draft_css(cx);
            let editor = studio.css_editor.clone();
            editor.update(cx, |state, cx| state.set_value(css, window, cx));
            studio.syncing = false;
        }
        if self.marketplace_preview.is_some() {
            if let Some(draft) = self.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
                self.marketplace_preview = Some(draft);
                self.repaint_theme(Some(window), cx);
            }
        }
        cx.notify();
    }

    fn sync_studio_visual_to_css(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        studio.syncing = true;
        let sync_pairs = |inputs: &[Entity<InputState>], pickers: &[Entity<ColorPickerState>], cx: &App| -> Vec<(Entity<ColorPickerState>, Hsla)> {
            inputs
                .iter()
                .zip(pickers.iter())
                .filter_map(|(input, picker)| {
                    parse_css_color(input.read(cx).value().as_ref()).map(|c| (picker.clone(), c))
                })
                .collect()
        };
        let mut updates = sync_pairs(&studio.colors, &studio.pickers, cx);
        updates.extend(sync_pairs(&studio.extra_colors, &studio.extra_pickers, cx));
        if let Some(c) = parse_css_color(studio.ascii_color_input.read(cx).value().as_ref()) {
            updates.push((studio.ascii_color_picker.clone(), c));
        }
        if let Some(c) = parse_css_color(studio.grad_from_input.read(cx).value().as_ref()) {
            updates.push((studio.grad_from_picker.clone(), c));
        }
        if let Some(c) = parse_css_color(studio.grad_to_input.read(cx).value().as_ref()) {
            updates.push((studio.grad_to_picker.clone(), c));
        }
        for (picker, c) in updates {
            picker.update(cx, |state, cx| state.set_value(c, window, cx));
        }
        self.finish_studio_visual_sync(window, cx);
    }

    fn sync_studio_css_to_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let (id, raw_css) = studio.current_css(cx);
        let Ok(parsed) = parse_css_theme(&id, &raw_css) else {
            cx.notify();
            return;
        };
        studio.syncing = true;
        studio.is_light = parsed.is_light;
        studio.typography = parsed.typography.clone();
        studio.ascii = parsed.ascii.clone();
        studio.layout = parsed.layout.clone();
        studio.backdrop = parsed.backdrop.clone();

        let name_ent = studio.name.clone();
        let author_ent = studio.author.clone();
        let desc_ent = studio.description.clone();
        let color_ents = studio.colors.clone();
        let picker_ents = studio.pickers.clone();
        let extra_ents = studio.extra_colors.clone();
        let extra_picker_ents = studio.extra_pickers.clone();
        let ui_font_ent = studio.ui_font.clone();
        let mono_font_ent = studio.mono_font.clone();
        let ascii_chars_ent = studio.ascii_chars_input.clone();
        let ascii_color_ent = studio.ascii_color_input.clone();
        let ascii_picker_ent = studio.ascii_color_picker.clone();
        let ascii_art_ent = studio.ascii_art_editor.clone();
        let gf_ent = studio.grad_from_input.clone();
        let gf_picker_ent = studio.grad_from_picker.clone();
        let gt_ent = studio.grad_to_input.clone();
        let gt_picker_ent = studio.grad_to_picker.clone();

        let set_if_diff = |ent: &Entity<InputState>, next: &str, window: &mut Window, cx: &mut Context<Self>| {
            if ent.read(cx).value().as_ref() != next {
                let owned = next.to_string();
                ent.update(cx, |s, cx| s.set_value(owned, window, cx));
            }
        };

        set_if_diff(&name_ent, &parsed.name, window, cx);
        set_if_diff(&author_ent, &parsed.author, window, cx);
        set_if_diff(&desc_ent, &parsed.description, window, cx);

        let core_hsla = [
            parsed.bg,
            parsed.sidebar,
            parsed.muted,
            parsed.border,
            parsed.fg,
            parsed.muted_fg,
            parsed.accent,
            parsed.danger.unwrap_or_else(|| parse_css_color("#f43f5e").unwrap()),
        ];
        for ((ent, picker), hsla) in color_ents.iter().zip(picker_ents.iter()).zip(core_hsla.into_iter()) {
            let hex = hsla_to_css_hex(hsla);
            if !ent.read(cx).value().trim().eq_ignore_ascii_case(&hex) {
                ent.update(cx, |s, cx| s.set_value(hex, window, cx));
            }
            picker.update(cx, |s, cx| s.set_value(hsla, window, cx));
        }

        let extra_opts = [
            parsed.card,
            parsed.titlebar,
            parsed.success,
            parsed.warning,
            parsed.info,
            parsed.selection,
            parsed.input,
        ];
        for ((ent, picker), opt) in extra_ents.iter().zip(extra_picker_ents.iter()).zip(extra_opts.into_iter()) {
            match opt {
                Some(hsla) => {
                    let hex = hsla_to_css_hex(hsla);
                    if !ent.read(cx).value().trim().eq_ignore_ascii_case(&hex) {
                        ent.update(cx, |s, cx| s.set_value(hex, window, cx));
                    }
                    picker.update(cx, |s, cx| s.set_value(hsla, window, cx));
                }
                None => set_if_diff(ent, "", window, cx),
            }
        }

        set_if_diff(&ui_font_ent, parsed.typography.font_family.as_deref().unwrap_or(""), window, cx);
        set_if_diff(&mono_font_ent, parsed.typography.mono_font_family.as_deref().unwrap_or(""), window, cx);
        set_if_diff(&ascii_chars_ent, parsed.ascii.chars.as_deref().unwrap_or(""), window, cx);
        if let Some(c) = parsed.ascii.color {
            set_if_diff(&ascii_color_ent, &hsla_to_css_hex(c), window, cx);
            ascii_picker_ent.update(cx, |s, cx| s.set_value(c, window, cx));
        } else {
            set_if_diff(&ascii_color_ent, "", window, cx);
        }
        let next_art = parsed.ascii.custom_art.as_deref().unwrap_or("");
        if ascii_art_ent.read(cx).value().as_ref() != next_art {
            let owned = next_art.to_string();
            ascii_art_ent.update(cx, |s, cx| s.set_value(owned, window, cx));
        }
        if let Some(c) = parsed.backdrop.gradient_from {
            set_if_diff(&gf_ent, &hsla_to_css_hex(c), window, cx);
            gf_picker_ent.update(cx, |s, cx| s.set_value(c, window, cx));
        } else {
            set_if_diff(&gf_ent, "", window, cx);
        }
        if let Some(c) = parsed.backdrop.gradient_to {
            set_if_diff(&gt_ent, &hsla_to_css_hex(c), window, cx);
            gt_picker_ent.update(cx, |s, cx| s.set_value(c, window, cx));
        } else {
            set_if_diff(&gt_ent, "", window, cx);
        }

        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = false;
        }
        if self.marketplace_preview.is_some() {
            self.marketplace_preview = Some(parsed);
            self.repaint_theme(Some(window), cx);
        }
        cx.notify();
    }

    fn apply_studio_preset(
        &mut self,
        preset: &StudioPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = true;
            studio.is_light = preset.is_light;
            for ((input, picker), hex) in studio.colors.iter().zip(studio.pickers.iter()).zip(preset.colors.iter()) {
                let value = (*hex).to_string();
                input.update(cx, |state, cx| state.set_value(value, window, cx));
                if let Some(c) = parse_css_color(hex) {
                    picker.update(cx, |state, cx| state.set_value(c, window, cx));
                }
            }
            for input in &studio.extra_colors {
                input.update(cx, |state, cx| state.set_value(String::new(), window, cx));
            }
            studio.ascii = AsciiThemeConfig {
                enabled: true,
                pattern: preset.ascii_pattern,
                chars: preset.ascii_chars.map(str::to_string),
                origin: preset.ascii_origin,
                opacity: preset.ascii_opacity,
                ..AsciiThemeConfig::default()
            };
            studio.ascii_chars_input.update(cx, |s, cx| {
                s.set_value(preset.ascii_chars.unwrap_or("").to_string(), window, cx)
            });
            studio.ascii_color_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));

            studio.layout = LayoutThemeConfig {
                radius: preset.radius,
                border_width: preset.border_width,
                nav_style: preset.nav_style,
                density: preset.density,
                shadow: preset.shadow,
                ..LayoutThemeConfig::default()
            };

            match preset.gradient {
                Some((from, to, angle, op)) => {
                    studio.backdrop.gradient_from = parse_css_color(from);
                    studio.backdrop.gradient_to = parse_css_color(to);
                    studio.backdrop.gradient_angle = angle;
                    studio.backdrop.gradient_opacity = op;
                    studio.grad_from_input.update(cx, |s, cx| s.set_value(from.to_string(), window, cx));
                    studio.grad_to_input.update(cx, |s, cx| s.set_value(to.to_string(), window, cx));
                    if let Some(c) = studio.backdrop.gradient_from {
                        studio.grad_from_picker.update(cx, |s, cx| s.set_value(c, window, cx));
                    }
                    if let Some(c) = studio.backdrop.gradient_to {
                        studio.grad_to_picker.update(cx, |s, cx| s.set_value(c, window, cx));
                    }
                }
                None => {
                    studio.backdrop.gradient_from = None;
                    studio.backdrop.gradient_to = None;
                    studio.grad_from_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    studio.grad_to_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                }
            }

            let (_, css) = studio.draft_css(cx);
            let editor = studio.css_editor.clone();
            editor.update(cx, |state, cx| state.set_value(css, window, cx));
            studio.syncing = false;
        }
        if let Some(draft) = self.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
            self.set_preview_theme(Some(draft), window, cx);
        }
        cx.notify();
    }

    fn import_studio_font(&mut self, for_mono: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.theme_studio.as_ref().map(|s| s.session_id) else {
            return;
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Import .ttf or .otf font").into()),
        });
        let win = window.window_handle();
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(source) = paths.into_iter().next() else { return };
            let imported = cx
                .background_executor()
                .spawn(async move { crate::marketplace::import_font_file(&source) })
                .await;
            let _ = cx.update_window(win, |_, window, cx| {
                if let Some(entity) = view.upgrade() {
                    entity.update(cx, |this: &mut Self, cx| {
                        if this.theme_studio.as_ref().is_none_or(|s| s.session_id != session_id) {
                            return;
                        }
                        match imported {
                            Ok((filename, dest)) => {
                                if let Err(err) = crate::theme::load_font_file(&dest, cx) {
                                    this.show_toast(err, true, cx);
                                    return;
                                }
                                let updated_fonts = crate::theme::available_font_families(cx);
                                if let Some(studio) = &mut this.theme_studio {
                                    studio.available_fonts = updated_fonts;
                                    if for_mono {
                                        studio.typography.mono_font_file = Some(filename.clone());
                                    } else {
                                        studio.typography.font_file = Some(filename.clone());
                                    }
                                }
                                this.sync_studio_visual_to_css(window, cx);
                                this.show_toast(crate::i18n::tf("Loaded font “{filename}” — pick its family name below.", &[("filename", &filename)]), false, cx);
                            }
                            Err(err) => this.show_toast(err, true, cx),
                        }
                    });
                }
            });
        })
        .detach();
    }

    fn import_studio_backdrop_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session_id, req_id)) = self.theme_studio.as_mut().map(|s| {
            s.backdrop_image_req_id = s.backdrop_image_req_id.wrapping_add(1);
            (s.session_id, s.backdrop_image_req_id)
        }) else {
            return;
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Choose backdrop image").into()),
        });
        let win = window.window_handle();
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(source) = paths.into_iter().next() else { return };
            let imported = cx
                .background_executor()
                .spawn(async move { crate::marketplace::import_theme_image(&source) })
                .await;
            let _ = cx.update_window(win, |_, window, cx| {
                if let Some(entity) = view.upgrade() {
                    entity.update(cx, |this: &mut Self, cx| {
                        if this.theme_studio.as_ref().is_none_or(|s| {
                            s.session_id != session_id || s.backdrop_image_req_id != req_id
                        }) {
                            return;
                        }
                        match imported {
                            Ok(asset_rel) => {
                                if let Some(studio) = &mut this.theme_studio {
                                    studio.backdrop.image = Some(asset_rel.clone());
                                    let mut cache = studio.preview_cache.borrow_mut();
                                    cache.backdrop_image_key = None;
                                    cache.backdrop_image_path = None;
                                }
                                this.sync_studio_visual_to_css(window, cx);
                                this.show_toast(crate::i18n::tf("Added backdrop image ({path})", &[("path", &asset_rel)]), false, cx);
                            }
                            Err(err) => this.show_toast(err, true, cx),
                        }
                    });
                }
            });
        })
        .detach();
    }

    fn save_studio_theme(&mut self, also_upload: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &self.theme_studio else { return };
        let (mut id, css) = studio.current_css(cx);
        if studio.editing_id.is_none() {
            if let Some(dir) = crate::marketplace::themes_dir() {
                let base = id.clone();
                let mut n = 2;
                while dir.join(format!("{id}.css")).exists() {
                    id = format!("{base}-{n}");
                    n += 1;
                }
            }
        }
        let missing = crate::marketplace::missing_theme_fields(&css);
        if !missing.is_empty() {
            self.show_toast(
                crate::i18n::tf("Complete all required fields first - missing or invalid: {fields}", &[("fields", &missing.join(", "))]),
                true,
                cx,
            );
            return;
        }
        match crate::marketplace::install_theme_css(&id, &css) {
            Ok(installed) => {
                let name = installed.theme.name.clone();
                let saved_id = installed.theme.id.clone();
                self.installed_themes = crate::marketplace::list_installed_themes();
                self.theme_studio = None;
                self.set_custom_theme(Some(saved_id), window, cx);
                if also_upload {
                    self.upload_local_theme(installed, cx);
                } else {
                    self.show_toast(crate::i18n::tf("Saved & applied “{name}”", &[("name", &name)]), false, cx);
                }
            }
            Err(err) => {
                self.show_toast(crate::i18n::tf("Couldn't save theme: {error}", &[("error", &err.to_string())]), true, cx);
            }
        }
    }

    /// Pill option button used throughout Theme Studio's visual controls.
    fn studio_pill(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let id: SharedString = id.into();
        // Shown as given: callers translate UI labels, while raw values
        // such as font-family names must pass through untouched.
        let label: SharedString = label.into();
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let style = crate::theme::active_style();
        div()
            .id(id)
            .cursor_pointer()
            .px_2p5()
            .py_1()
            .rounded(style.radius_sm())
            .border_1()
            .border_color(if selected { accent } else { Hsla { a: 0.4, ..border } })
            .bg(if selected { Hsla { a: 0.22, ..accent } } else { Hsla { a: 0.04, ..fg } })
            .text_xs()
            .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
            .text_color(if selected { fg } else { muted })
            .hover(move |el| el.border_color(accent).text_color(fg))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
    }

    fn studio_card(&self, cx: &App) -> Div {
        let style = crate::theme::active_style();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p(style.card_padding())
            .rounded(style.radius_lg())
            .border(px(style.border_width()))
            .border_color(style.border_color(cx.theme().border, 0.55))
            .bg(style.card_surface(cx))
    }

    fn render_studio_colors_tab(&self, studio: &ThemeStudio, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let style = crate::theme::active_style();

        let mode_toggle = h_flex()
            .gap_1()
            .p_1()
            .rounded(style.radius_md())
            .bg(Hsla { a: 0.08, ..fg })
            .child(
                div()
                    .id("studio-mode-dark")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded(style.radius_sm())
                    .text_sm()
                    .when(!studio.is_light, |c| c.bg(Hsla { a: 0.22, ..accent }).font_weight(FontWeight::MEDIUM).text_color(fg))
                    .when(studio.is_light, |c| c.text_color(muted))
                    .child(crate::i18n::t("Dark"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(s) = &mut this.theme_studio {
                            s.is_light = false;
                        }
                        this.sync_studio_visual_to_css(window, cx);
                    })),
            )
            .child(
                div()
                    .id("studio-mode-light")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded(style.radius_sm())
                    .text_sm()
                    .when(studio.is_light, |c| c.bg(Hsla { a: 0.22, ..accent }).font_weight(FontWeight::MEDIUM).text_color(fg))
                    .when(!studio.is_light, |c| c.text_color(muted))
                    .child(crate::i18n::t("Light"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(s) = &mut this.theme_studio {
                            s.is_light = true;
                        }
                        this.sync_studio_visual_to_css(window, cx);
                    })),
            );

        let field = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w(px(180.))
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t(label)))
                .child(Input::new(input))
        };

        let details_card = self
            .studio_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Theme details")))
                    .child(mode_toggle),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(field("Name", &studio.name))
                    .child(field("Author", &studio.author)),
            )
            .child(field("Description", &studio.description));

        let mut core_grid = div().grid().grid_cols(2).gap_3().w_full();
        for (idx, &(var, label, _)) in CORE_COLOR_SLOTS.iter().enumerate() {
            let input = &studio.colors[idx];
            let picker = &studio.pickers[idx];
            let parsed = parse_css_color(input.read(cx).value().as_ref());
            core_grid = core_grid.child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .p_2p5()
                    .rounded(style.radius_md())
                    .border_1()
                    .border_color(if parsed.is_some() { Hsla { a: 0.35, ..border } } else { cx.theme().danger })
                    .bg(Hsla { a: 0.04, ..fg })
                    .child(ColorPicker::new(picker))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t(label)))
                                    .child(div().text_xs().text_color(muted).child(format!("--{var}"))),
                            )
                            .child(Input::new(input)),
                    ),
            );
        }

        let core_card = self
            .studio_card(cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Core palette")))
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Required tokens. Enter any hex, rgb(), or hsl() value."))),
            )
            .child(core_grid);

        let mut extra_grid = div().grid().grid_cols(2).gap_3().w_full();
        for (idx, &(var, label, _)) in EXTRA_COLOR_SLOTS.iter().enumerate() {
            let input = &studio.extra_colors[idx];
            let picker = &studio.extra_pickers[idx];
            let raw = input.read(cx).value().trim().to_string();
            let valid = raw.is_empty() || parse_css_color(&raw).is_some();
            extra_grid = extra_grid.child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .p_2p5()
                    .rounded(style.radius_md())
                    .border_1()
                    .border_color(if valid { Hsla { a: 0.3, ..border } } else { cx.theme().danger })
                    .bg(Hsla { a: 0.03, ..fg })
                    .child(ColorPicker::new(picker))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .gap_1()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t(label)))
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(div().text_xs().text_color(muted).child(format!("--{var}")))
                                            .when(!raw.is_empty(), |r| {
                                                r.child(
                                                    div()
                                                        .id(SharedString::from(format!("clear-extra-{idx}")))
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .text_color(muted)
                                                        .hover(move |el| el.text_color(fg))
                                                        .child("×")
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            if let Some(s) = &this.theme_studio {
                                                                if let Some(ent) = s.extra_colors.get(idx).cloned() {
                                                                    ent.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                                                }
                                                            }
                                                            this.sync_studio_visual_to_css(window, cx);
                                                        })),
                                                )
                                            }),
                                    ),
                            )
                            .child(Input::new(input)),
                    ),
            );
        }

        let extra_card = self
            .studio_card(cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Extended surface & semantic colors")))
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Optional overrides for cards, titlebar, status indicators, and inputs. Leave blank for auto."))),
            )
            .child(extra_grid);

        div().flex().flex_col().gap_4().child(details_card).child(core_card).child(extra_card)
    }

    fn render_studio_typography_tab(&self, studio: &ThemeStudio, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let current_ui = studio.ui_font.read(cx).value().trim().to_string();
        let current_mono = studio.mono_font.read(cx).value().trim().to_string();
        let query = studio.font_search.read(cx).value().trim().to_lowercase();

        let filtered_fonts: Vec<String> = studio
            .available_fonts
            .iter()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .take(36)
            .cloned()
            .collect();

        let ui_sizes: [(Option<f32>, &str); 7] = [
            (None, "Auto"),
            (Some(12.0), "12px"),
            (Some(13.0), "13px"),
            (Some(14.0), "14px"),
            (Some(15.0), "15px"),
            (Some(16.0), "16px"),
            (Some(18.0), "18px"),
        ];
        let mono_sizes: [(Option<f32>, &str); 6] = [
            (None, "Auto"),
            (Some(11.0), "11px"),
            (Some(12.0), "12px"),
            (Some(13.0), "13px"),
            (Some(14.0), "14px"),
            (Some(16.0), "16px"),
        ];

        let ui_font_card = self
            .studio_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("UI typeface")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Applied across headings, sidebar, buttons, and cards (--font-family)."))),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("studio-import-ui-font")
                                    .compact()
                                    .icon(IconName::Plus)
                                    .label(crate::i18n::t("Import .ttf / .otf"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_studio_font(false, window, cx);
                                    })),
                            )
                            .when(!current_ui.is_empty() || studio.typography.font_file.is_some(), |r| {
                                r.child(
                                    Button::new("studio-clear-ui-font")
                                        .compact()
                                        .ghost()
                                        .label(crate::i18n::t("Reset"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(s) = &mut this.theme_studio {
                                                s.typography.font_file = None;
                                                let ent = s.ui_font.clone();
                                                ent.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .child(Input::new(&studio.ui_font))
            .when_some(studio.typography.font_file.clone(), |card, file| {
                card.child(div().text_xs().text_color(muted).child(crate::i18n::tf("Loaded font file: {file}", &[("file", &file)])))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Base UI font size (--font-size)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(ui_sizes.into_iter().map(|(val, label)| {
                        let selected = studio.typography.font_size == val;
                        self.studio_pill(format!("ui-size-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.typography.font_size = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            );

        let mono_font_card = self
            .studio_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Monospace typeface")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Used by ASCII art, the CSS editor, and telemetry (--mono-font-family)."))),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("studio-import-mono-font")
                                    .compact()
                                    .icon(IconName::Plus)
                                    .label(crate::i18n::t("Import .ttf / .otf"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_studio_font(true, window, cx);
                                    })),
                            )
                            .when(!current_mono.is_empty() || studio.typography.mono_font_file.is_some(), |r| {
                                r.child(
                                    Button::new("studio-clear-mono-font")
                                        .compact()
                                        .ghost()
                                        .label(crate::i18n::t("Reset"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(s) = &mut this.theme_studio {
                                                s.typography.mono_font_file = None;
                                                let ent = s.mono_font.clone();
                                                ent.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .child(Input::new(&studio.mono_font))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Monospace font size (--mono-font-size)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(mono_sizes.into_iter().map(|(val, label)| {
                        let selected = studio.typography.mono_font_size == val;
                        self.studio_pill(format!("mono-size-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.typography.mono_font_size = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            );

        let font_browser_card = self
            .studio_card(cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Installed & custom fonts")))
                    .child(div().text_xs().text_color(muted).child(
                        crate::i18n::tf("{n} families detected. Click to set UI font, or use the Mono button beside it.", &[("n", &studio.available_fonts.len().to_string())])
                    )),
            )
            .child(Input::new(&studio.font_search))
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .children(filtered_fonts.into_iter().enumerate().map(|(i, font_name)| {
                        let is_ui = current_ui.eq_ignore_ascii_case(&font_name);
                        let is_mono = current_mono.eq_ignore_ascii_case(&font_name);
                        let ui_pick = font_name.clone();
                        let mono_pick = font_name.clone();
                        let preview_family = SharedString::from(font_name.clone());
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                self.studio_pill(
                                    format!("font-ui-{i}"),
                                    font_name.clone(),
                                    is_ui,
                                    cx,
                                    move |this, window, cx| {
                                        if let Some(s) = &this.theme_studio {
                                            let ent = s.ui_font.clone();
                                            ent.update(cx, |st, cx| st.set_value(ui_pick.clone(), window, cx));
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    },
                                )
                                .font_family(preview_family),
                            )
                            .child(self.studio_pill(
                                format!("font-mono-{i}"),
                                crate::i18n::t("Mono"),
                                is_mono,
                                cx,
                                move |this, window, cx| {
                                    if let Some(s) = &this.theme_studio {
                                        let ent = s.mono_font.clone();
                                        ent.update(cx, |st, cx| st.set_value(mono_pick.clone(), window, cx));
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                },
                            ))
                    })),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(ui_font_card)
            .child(mono_font_card)
            .child(font_browser_card)
    }

    fn render_studio_ascii_tab(&self, studio: &ThemeStudio, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let style = crate::theme::active_style();
        let ascii = &studio.ascii;

        let header_card = self
            .studio_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("ASCII art backdrop")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Procedural noise, digital rain, waves, contours, or your own custom ASCII art."))),
                    )
                    .child(
                        Switch::new("studio-ascii-enabled")
                            .checked(ascii.enabled)
                            .on_change(cx.listener(|this, enabled: &bool, window, cx| {
                                if let Some(s) = &mut this.theme_studio {
                                    s.ascii.enabled = *enabled;
                                }
                                this.sync_studio_visual_to_css(window, cx);
                            })),
                    ),
            );

        if !ascii.enabled {
            return div().flex().flex_col().gap_4().child(header_card);
        }

        let current_chars = studio.ascii_chars_input.read(cx).value().to_string();
        let pattern_card = self
            .studio_card(cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Pattern (--ascii-pattern)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(AsciiPattern::ALL.into_iter().map(|pat| {
                        self.studio_pill(
                            format!("ascii-pat-{}", pat.as_str()),
                            crate::i18n::t(pat.label()),
                            ascii.pattern == pat,
                            cx,
                            move |this, window, cx| {
                                if let Some(s) = &mut this.theme_studio {
                                    s.ascii.pattern = pat;
                                }
                                this.sync_studio_visual_to_css(window, cx);
                            },
                        )
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Origin / Falloff anchor (--ascii-origin)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(AsciiOrigin::ALL.into_iter().map(|origin| {
                        self.studio_pill(
                            format!("ascii-origin-{}", origin.as_str()),
                            crate::i18n::t(origin.label()),
                            ascii.origin == origin,
                            cx,
                            move |this, window, cx| {
                                if let Some(s) = &mut this.theme_studio {
                                    s.ascii.origin = origin;
                                }
                                this.sync_studio_visual_to_css(window, cx);
                            },
                        )
                    }))),
            )
            .when(ascii.pattern != AsciiPattern::Custom, |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Character ramp (--ascii-chars, lightest → densest, Unicode supported)")))
                        .child(h_flex().gap_1p5().flex_wrap().children(ASCII_RAMP_PRESETS.iter().map(|&(label, ramp)| {
                            let selected = current_chars == ramp
                                || (current_chars.is_empty() && ramp == super::ascii::DEFAULT_ASCII_RAMP);
                            self.studio_pill(
                                format!("ascii-ramp-{label}"),
                                format!("{}  {ramp}", crate::i18n::t(label)),
                                selected,
                                cx,
                                move |this, window, cx| {
                                    if let Some(s) = &this.theme_studio {
                                        let ent = s.ascii_chars_input.clone();
                                        let next = if ramp == super::ascii::DEFAULT_ASCII_RAMP {
                                            String::new()
                                        } else {
                                            ramp.to_string()
                                        };
                                        ent.update(cx, |st, cx| st.set_value(next, window, cx));
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                },
                            )
                        })))
                        .child(Input::new(&studio.ascii_chars_input)),
                )
            });

        let custom_art_card = (ascii.pattern == AsciiPattern::Custom).then(|| {
            self.studio_card(cx)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Custom ASCII art")))
                                .child(div().text_xs().text_color(muted).child(crate::i18n::t("Saved in a clean /* @ascii ... */ block inside the CSS file."))),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .child(self.studio_pill(
                                    "ascii-art-single",
                                    crate::i18n::t("Single"),
                                    ascii.custom_art_mode == AsciiArtMode::Single,
                                    cx,
                                    |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.ascii.custom_art_mode = AsciiArtMode::Single;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    },
                                ))
                                .child(self.studio_pill(
                                    "ascii-art-tile",
                                    crate::i18n::t("Tiled"),
                                    ascii.custom_art_mode == AsciiArtMode::Tile,
                                    cx,
                                    |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.ascii.custom_art_mode = AsciiArtMode::Tile;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    },
                                )),
                        ),
                )
                .child(h_flex().gap_1p5().flex_wrap().items_center().child(div().text_xs().text_color(muted).child(crate::i18n::t("Samples:"))).children(
                    CUSTOM_ART_SAMPLES.iter().map(|&(label, art)| {
                        self.studio_pill(
                            format!("ascii-sample-{label}"),
                            crate::i18n::t(label),
                            false,
                            cx,
                            move |this, window, cx| {
                                if let Some(s) = &this.theme_studio {
                                    let ed = s.ascii_art_editor.clone();
                                    ed.update(cx, |st, cx| st.set_value(art.to_string(), window, cx));
                                }
                                this.sync_studio_visual_to_css(window, cx);
                            },
                        )
                    }),
                ))
                .child(Editor::new(&studio.ascii_art_editor).h(px(150.)))
        });

        let opacities: [(Option<f32>, &str); 6] = [
            (Some(0.05), "5%"),
            (None, "9% (default)"),
            (Some(0.15), "15%"),
            (Some(0.24), "24%"),
            (Some(0.38), "38%"),
            (Some(0.55), "55%"),
        ];
        let cell_sizes: [(Option<f32>, &str); 5] = [
            (None, "Auto"),
            (Some(10.0), "10px"),
            (Some(12.0), "12px"),
            (Some(15.0), "15px"),
            (Some(20.0), "20px"),
        ];
        let scales: [(f32, &str); 4] = [(0.55, "0.55×"), (1.0, "1.0×"), (1.5, "1.5×"), (2.2, "2.2×")];
        let reaches: [(f32, &str); 4] = [(0.55, "Tight"), (0.9, "Default"), (1.35, "Wide"), (1.9, "Full")];
        let ascii_col_raw = studio.ascii_color_input.read(cx).value().trim().to_string();

        let tuning_card = self
            .studio_card(cx)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Appearance & motion")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Opacity (--ascii-opacity)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(opacities.into_iter().map(|(val, label)| {
                        let selected = match (ascii.opacity, val) {
                            (None, None) => true,
                            (Some(a), Some(b)) => (a - b).abs() < 0.015,
                            _ => false,
                        };
                        self.studio_pill(format!("ascii-op-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.ascii.opacity = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Cell size (--ascii-size)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(cell_sizes.into_iter().map(|(val, label)| {
                                self.studio_pill(format!("ascii-sz-{label}"), crate::i18n::t(label), ascii.font_size == val, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.ascii.font_size = val;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Pattern scale (--ascii-scale)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(scales.into_iter().map(|(val, label)| {
                                self.studio_pill(format!("ascii-sc-{label}"), crate::i18n::t(label), (ascii.scale - val).abs() < 0.05, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.ascii.scale = val;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Fade reach (--ascii-reach)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(reaches.into_iter().map(|(val, label)| {
                                self.studio_pill(format!("ascii-reach-{label}"), crate::i18n::t(label), (ascii.reach - val).abs() < 0.05, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.ascii.reach = val;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Entrance & seed")))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .child(self.studio_pill(
                                        "ascii-anim-sweep",
                                        crate::i18n::t("Sweep"),
                                        ascii.animate == AsciiAnimate::Sweep,
                                        cx,
                                        |this, window, cx| {
                                            if let Some(s) = &mut this.theme_studio {
                                                s.ascii.animate = AsciiAnimate::Sweep;
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        },
                                    ))
                                    .child(self.studio_pill(
                                        "ascii-anim-none",
                                        crate::i18n::t("Static"),
                                        ascii.animate == AsciiAnimate::None,
                                        cx,
                                        |this, window, cx| {
                                            if let Some(s) = &mut this.theme_studio {
                                                s.ascii.animate = AsciiAnimate::None;
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        },
                                    ))
                                    .child(self.studio_pill(
                                        "ascii-seed-roll",
                                        match ascii.seed {
                                            Some(n) => crate::i18n::tf("Seed #{n} ↻", &[("n", &n.to_string())]),
                                            None => crate::i18n::t("Lock random seed").to_string(),
                                        },
                                        ascii.seed.is_some(),
                                        cx,
                                        |this, window, cx| {
                                            let next = std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .map_or(42, |d| (d.subsec_millis() * 97 + d.as_secs() as u32) % 9999);
                                            if let Some(s) = &mut this.theme_studio {
                                                s.ascii.seed = Some(next.max(1));
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        },
                                    ))
                                    .when(ascii.seed.is_some(), |r| {
                                        r.child(self.studio_pill(
                                            "ascii-seed-clear",
                                            crate::i18n::t("Auto seed"),
                                            false,
                                            cx,
                                            |this, window, cx| {
                                                if let Some(s) = &mut this.theme_studio {
                                                    s.ascii.seed = None;
                                                }
                                                this.sync_studio_visual_to_css(window, cx);
                                            },
                                        ))
                                    }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .p_2p5()
                    .rounded(style.radius_md())
                    .border_1()
                    .border_color(Hsla { a: 0.3, ..border })
                    .bg(Hsla { a: 0.03, ..fg })
                    .child(ColorPicker::new(&studio.ascii_color_picker))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("ASCII ink color (--ascii-color)")))
                                    .when(!ascii_col_raw.is_empty(), |r| {
                                        r.child(
                                            Button::new("studio-clear-ascii-color")
                                                .compact()
                                                .ghost()
                                                .label(crate::i18n::t("Follow accent"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if let Some(s) = &this.theme_studio {
                                                        let ent = s.ascii_color_input.clone();
                                                        ent.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                                    }
                                                    this.sync_studio_visual_to_css(window, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(Input::new(&studio.ascii_color_input)),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header_card)
            .child(pattern_card)
            .children(custom_art_card)
            .child(tuning_card)
    }

    fn render_studio_layout_tab(&self, studio: &ThemeStudio, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let style = crate::theme::active_style();
        let layout = &studio.layout;
        let backdrop = &studio.backdrop;

        let radii: [(Option<f32>, &str); 6] = [
            (Some(0.0), "Sharp 0px"),
            (Some(4.0), "Subtle 4px"),
            (None, "Default 8px"),
            (Some(12.0), "Rounded 12px"),
            (Some(16.0), "Soft 16px"),
            (Some(22.0), "Pill 22px"),
        ];
        let border_widths: [(f32, &str); 3] = [(0.0, "Borderless 0px"), (1.0, "Crisp 1px"), (2.0, "Bold 2px")];
        let border_opacities: [(Option<f32>, &str); 5] = [
            (Some(0.20), "20%"),
            (None, "55% (default)"),
            (Some(0.75), "75%"),
            (Some(0.90), "90%"),
            (Some(1.0), "100%"),
        ];
        let card_opacities: [(Option<f32>, &str); 5] = [
            (Some(0.45), "Glass 45%"),
            (Some(0.68), "Translucent 68%"),
            (None, "Default 82%"),
            (Some(0.94), "Solid 94%"),
            (Some(1.0), "Opaque 100%"),
        ];
        let sidebar_opacities: [(Option<f32>, &str); 5] = [
            (Some(0.0), "Clear 0%"),
            (Some(0.18), "18%"),
            (None, "Default 35%"),
            (Some(0.65), "65%"),
            (Some(0.95), "95%"),
        ];
        let sidebar_widths: [(Option<f32>, &str); 3] = [
            (Some(220.0), "Compact 220px"),
            (None, "Default 264px"),
            (Some(300.0), "Wide 300px"),
        ];

        let geometry_card = self
            .studio_card(cx)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Shape, borders & density")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Corner radius (--radius)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(radii.into_iter().map(|(val, label)| {
                        self.studio_pill(format!("rad-{label}"), crate::i18n::t(label), layout.radius == val, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.layout.radius = val;
                                s.layout.radius_lg = None;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Border width (--border-width)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(border_widths.into_iter().map(|(val, label)| {
                                self.studio_pill(format!("bw-{label}"), crate::i18n::t(label), (layout.border_width - val).abs() < 0.05, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.layout.border_width = val;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Border opacity (--border-opacity)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(border_opacities.into_iter().map(|(val, label)| {
                                let selected = match (layout.border_opacity, val) {
                                    (None, None) => true,
                                    (Some(a), Some(b)) => (a - b).abs() < 0.02,
                                    _ => false,
                                };
                                self.studio_pill(format!("bop-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.layout.border_opacity = val;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Active nav style (--nav-style)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(NavStyle::ALL.into_iter().map(|ns| {
                                self.studio_pill(format!("nav-{}", ns.as_str()), crate::i18n::t(ns.label()), layout.nav_style == ns, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.layout.nav_style = ns;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .flex_1()
                            .min_w(px(180.))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("UI density (--density)")))
                            .child(h_flex().gap_1p5().flex_wrap().children(UiDensity::ALL.into_iter().map(|den| {
                                self.studio_pill(format!("den-{}", den.as_str()), crate::i18n::t(den.label()), layout.density == den, cx, move |this, window, cx| {
                                    if let Some(s) = &mut this.theme_studio {
                                        s.layout.density = den;
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })
                            }))),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .pt_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Drop shadows (--shadow)")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Turn off for crisp flat / terminal aesthetics."))),
                    )
                    .child(
                        Switch::new("studio-shadow")
                            .checked(layout.shadow)
                            .on_change(cx.listener(|this, enabled: &bool, window, cx| {
                                if let Some(s) = &mut this.theme_studio {
                                    s.layout.shadow = *enabled;
                                }
                                this.sync_studio_visual_to_css(window, cx);
                            })),
                    ),
            );

        let surfaces_card = self
            .studio_card(cx)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Surfaces & sidebar")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Card surface opacity (--card-opacity)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(card_opacities.into_iter().map(|(val, label)| {
                        let selected = match (layout.card_opacity, val) {
                            (None, None) => true,
                            (Some(a), Some(b)) => (a - b).abs() < 0.02,
                            _ => false,
                        };
                        self.studio_pill(format!("cop-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.layout.card_opacity = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Sidebar backdrop opacity (--sidebar-opacity)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(sidebar_opacities.into_iter().map(|(val, label)| {
                        let selected = match (layout.sidebar_opacity, val) {
                            (None, None) => true,
                            (Some(a), Some(b)) => (a - b).abs() < 0.02,
                            _ => false,
                        };
                        self.studio_pill(format!("sop-{label}"), crate::i18n::t(label), selected, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.layout.sidebar_opacity = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Sidebar width (--sidebar-width)")))
                    .child(h_flex().gap_1p5().flex_wrap().children(sidebar_widths.into_iter().map(|(val, label)| {
                        self.studio_pill(format!("sw-{label}"), crate::i18n::t(label), layout.sidebar_width == val, cx, move |this, window, cx| {
                            if let Some(s) = &mut this.theme_studio {
                                s.layout.sidebar_width = val;
                            }
                            this.sync_studio_visual_to_css(window, cx);
                        })
                    }))),
            );

        let gf_raw = studio.grad_from_input.read(cx).value().trim().to_string();
        let gt_raw = studio.grad_to_input.read(cx).value().trim().to_string();
        let has_grad = !gf_raw.is_empty() || !gt_raw.is_empty();
        let grad_angles: [(f32, &str); 6] = [
            (0.0, "0°"),
            (45.0, "45°"),
            (90.0, "90°"),
            (135.0, "135°"),
            (180.0, "180°"),
            (225.0, "225°"),
        ];
        let grad_ops: [(f32, &str); 5] = [(0.10, "10%"), (0.20, "20%"), (0.35, "35%"), (0.55, "55%"), (0.80, "80%")];
        let img_ops: [(f32, &str); 5] = [(0.10, "10%"), (0.22, "22%"), (0.38, "38%"), (0.55, "55%"), (0.80, "80%")];

        let backdrop_card = self
            .studio_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Backdrop gradient & image")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Layered behind the ASCII field for subtle glow or custom wallpaper textures."))),
                    )
                    .when(has_grad, |r| {
                        r.child(
                            Button::new("studio-clear-grad")
                                .compact()
                                .ghost()
                                .label(crate::i18n::t("Clear gradient"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(s) = &this.theme_studio {
                                        let f = s.grad_from_input.clone();
                                        let t = s.grad_to_input.clone();
                                        f.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                        t.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                                    }
                                    this.sync_studio_visual_to_css(window, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_3()
                    .w_full()
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .p_2p5()
                            .rounded(style.radius_md())
                            .border_1()
                            .border_color(Hsla { a: 0.3, ..border })
                            .bg(Hsla { a: 0.03, ..fg })
                            .child(ColorPicker::new(&studio.grad_from_picker))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Gradient start")))
                                    .child(Input::new(&studio.grad_from_input)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .p_2p5()
                            .rounded(style.radius_md())
                            .border_1()
                            .border_color(Hsla { a: 0.3, ..border })
                            .bg(Hsla { a: 0.03, ..fg })
                            .child(ColorPicker::new(&studio.grad_to_picker))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Gradient end")))
                                    .child(Input::new(&studio.grad_to_input)),
                            ),
                    ),
            )
            .when(has_grad, |card| {
                card.child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .flex_1()
                                .min_w(px(180.))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Angle")))
                                .child(h_flex().gap_1p5().flex_wrap().children(grad_angles.into_iter().map(|(val, label)| {
                                    self.studio_pill(format!("ga-{label}"), crate::i18n::t(label), (backdrop.gradient_angle - val).abs() < 1.0, cx, move |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.backdrop.gradient_angle = val;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    })
                                }))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .flex_1()
                                .min_w(px(180.))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Gradient opacity")))
                                .child(h_flex().gap_1p5().flex_wrap().children(grad_ops.into_iter().map(|(val, label)| {
                                    self.studio_pill(format!("go-{label}"), crate::i18n::t(label), (backdrop.gradient_opacity - val).abs() < 0.02, cx, move |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.backdrop.gradient_opacity = val;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    })
                                }))),
                        ),
                )
            })
            .child(div().h(px(1.)).w_full().bg(Hsla { a: 0.35, ..border }))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Custom background image (--bg-image)")))
                            .child(div().text_xs().text_color(muted).child(
                                backdrop
                                    .image
                                    .clone()
                                    .unwrap_or_else(|| crate::i18n::t("None selected — local image stored in themes/assets/.").to_string()),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("studio-pick-bg-image")
                                    .compact()
                                    .icon(IconName::Image)
                                    .label(crate::i18n::t("Browse image"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_studio_backdrop_image(window, cx);
                                    })),
                            )
                            .when(backdrop.image.is_some(), |r| {
                                r.child(
                                    Button::new("studio-clear-bg-image")
                                        .compact()
                                        .ghost()
                                        .label(crate::i18n::t("Clear"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(s) = &mut this.theme_studio {
                                                s.backdrop_image_req_id = s.backdrop_image_req_id.wrapping_add(1);
                                                s.backdrop.image = None;
                                            }
                                            this.sync_studio_visual_to_css(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .when(backdrop.image.is_some(), |card| {
                card.child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .flex_1()
                                .min_w(px(160.))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Image fit")))
                                .child(h_flex().gap_1p5().flex_wrap().children(BackdropFit::ALL.into_iter().map(|fit| {
                                    self.studio_pill(format!("bfit-{}", fit.as_str()), crate::i18n::t(fit.label()), backdrop.image_fit == fit, cx, move |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.backdrop.image_fit = fit;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    })
                                }))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .flex_1()
                                .min_w(px(160.))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(crate::i18n::t("Image opacity")))
                                .child(h_flex().gap_1p5().flex_wrap().children(img_ops.into_iter().map(|(val, label)| {
                                    self.studio_pill(format!("bop-img-{label}"), crate::i18n::t(label), (backdrop.image_opacity - val).abs() < 0.02, cx, move |this, window, cx| {
                                        if let Some(s) = &mut this.theme_studio {
                                            s.backdrop.image_opacity = val;
                                        }
                                        this.sync_studio_visual_to_css(window, cx);
                                    })
                                }))),
                        ),
                )
            });

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(geometry_card)
            .child(surfaces_card)
            .child(backdrop_card)
    }

    pub(super) fn render_theme_studio(&self, cx: &mut Context<Self>) -> Div {
        let Some(studio) = &self.theme_studio else {
            return div();
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let style = crate::theme::active_style();
        let surface = style.card_surface(cx);
        let draft = studio.draft_theme(cx);
        let is_previewing = self.marketplace_preview.is_some();

        // Top bar.
        let top = h_flex()
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("studio-back")
                            .ghost()
                            .compact()
                            .icon(IconName::ArrowLeft)
                            .label(crate::i18n::t("Marketplace"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_theme_studio(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::t(if studio.editing_id.is_some() {
                                "Edit Theme"
                            } else {
                                "Theme Studio"
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("studio-preview-live")
                            .compact()
                            .label(crate::i18n::t(if is_previewing { "Exit live preview" } else { "Preview on app" }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.marketplace_preview.is_some() {
                                    this.set_preview_theme(None, window, cx);
                                } else if let Some(d) = this.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
                                    this.set_preview_theme(Some(d), window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("studio-copy-css")
                            .compact()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(crate::i18n::t("Copy CSS"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(studio) = &this.theme_studio {
                                    let (_, css) = studio.current_css(cx);
                                    cx.write_to_clipboard(ClipboardItem::new_string(css));
                                    this.show_toast("Copied theme CSS to clipboard", false, cx);
                                }
                            })),
                    ),
            );

        // Starter preset strip.
        let presets = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Start from:")))
            .children(STUDIO_PRESETS.iter().enumerate().map(|(idx, preset)| {
                let swatch_bg = parse_css_color(preset.colors[0]).unwrap_or(surface);
                let swatch_accent = parse_css_color(preset.colors[6]).unwrap_or(accent);
                h_flex()
                    .id(SharedString::from(format!("studio-preset-{}", preset.label)))
                    .cursor_pointer()
                    .gap_1p5()
                    .items_center()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..border })
                    .bg(Hsla { a: 0.05, ..fg })
                    .hover(move |p| p.border_color(accent).bg(Hsla { a: 0.12, ..fg }))
                    .child(
                        div()
                            .size(px(12.))
                            .rounded_full()
                            .bg(swatch_bg)
                            .border_2()
                            .border_color(swatch_accent),
                    )
                    .child(div().text_xs().text_color(fg).child(preset.label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_studio_preset(&STUDIO_PRESETS[idx], window, cx);
                    }))
            }));

        // Section tabs for the left workbench.
        let tab_bar = h_flex()
            .gap_1()
            .p_1()
            .rounded(style.radius_md())
            .bg(Hsla { a: 0.06, ..fg })
            .children(StudioTab::ALL.into_iter().map(|tab| {
                let active = studio.tab == tab;
                div()
                    .id(SharedString::from(format!("studio-tab-{}", tab.label())))
                    .cursor_pointer()
                    .flex_1()
                    .px_3()
                    .py_1p5()
                    .rounded(style.radius_sm())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if active { fg } else { muted })
                    .when(active, |el| el.bg(Hsla { a: 0.22, ..accent }))
                    .when(!active, |el| el.hover(move |h| h.bg(Hsla { a: 0.06, ..fg }).text_color(fg)))
                    .child(crate::i18n::t(tab.label()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(s) = &mut this.theme_studio {
                            s.tab = tab;
                        }
                        cx.notify();
                    }))
            }));

        let left_body = match studio.tab {
            StudioTab::Colors => self.render_studio_colors_tab(studio, cx),
            StudioTab::Typography => self.render_studio_typography_tab(studio, cx),
            StudioTab::Ascii => self.render_studio_ascii_tab(studio, cx),
            StudioTab::Layout => self.render_studio_layout_tab(studio, cx),
        };

        // Live preview mockup on the right — reflects font, ASCII art, gradient, radius, borders, and nav style.
        let p_bg = draft.as_ref().map(|t| t.bg).unwrap_or(cx.theme().background);
        let p_sidebar = draft.as_ref().map(|t| t.sidebar).unwrap_or(surface);
        let p_card_base = draft.as_ref().and_then(|t| t.card).unwrap_or(p_sidebar);
        let p_border = draft.as_ref().map(|t| t.border).unwrap_or(border);
        let p_fg = draft.as_ref().map(|t| t.fg).unwrap_or(fg);
        let p_muted = draft.as_ref().map(|t| t.muted_fg).unwrap_or(muted);
        let p_accent = draft.as_ref().map(|t| t.accent).unwrap_or(accent);
        let p_accent_fg = draft.as_ref().map(|t| t.accent_fg).unwrap_or(fg);
        let p_danger = draft.as_ref().and_then(|t| t.danger).unwrap_or(cx.theme().danger);
        let p_layout = draft.as_ref().map(|t| t.layout.clone()).unwrap_or_default();
        let p_ascii = draft.as_ref().map(|t| t.ascii.clone()).unwrap_or_default();
        let p_backdrop = draft.as_ref().map(|t| t.backdrop.clone()).unwrap_or_default();
        let p_font = draft
            .as_ref()
            .and_then(|t| t.typography.font_family.clone())
            .map(SharedString::from)
            .unwrap_or_else(|| cx.theme().font_family.clone());
        let p_mono = draft
            .as_ref()
            .and_then(|t| t.typography.mono_font_family.clone())
            .map(SharedString::from)
            .unwrap_or_else(|| cx.theme().mono_font_family.clone());
        let p_rad = px(p_layout.radius.unwrap_or(8.0).min(16.0));
        let p_rad_sm = px((p_layout.radius.unwrap_or(8.0) * 0.75).min(12.0));
        let p_bw = px(p_layout.border_width);
        let p_card = Hsla { a: p_layout.card_opacity.unwrap_or(0.82), ..p_card_base };
        let p_side_fill = Hsla { a: p_layout.sidebar_opacity.unwrap_or(0.55), ..p_sidebar };
        let preview_title = studio.name.read(cx).value().to_string();

        let p_ui_scale = (draft
            .as_ref()
            .and_then(|t| t.typography.font_size)
            .unwrap_or(14.0)
            / 14.0)
            .clamp(0.75, 1.5);
        let p_title_size = px(13.0 * p_ui_scale);
        let p_body_size = px(11.0 * p_ui_scale);
        let p_ascii_px = (p_ascii.font_size.unwrap_or(12.0) * 0.85).clamp(7.0, 20.0);
        let p_ascii_lh = (p_ascii_px * 1.35).max(9.0);

        let mini_ascii_lines = studio.cached_ascii_preview(&p_ascii);
        let mini_ascii_alpha = match p_ascii.opacity {
            Some(op) if op <= 0.0 => 0.0,
            Some(op) => (op * 2.2).clamp(0.08, 0.7),
            None => (0.14 * 2.2_f32).clamp(0.08, 0.7),
        };
        let mini_ascii_color = Hsla {
            a: mini_ascii_alpha,
            ..p_ascii.color.unwrap_or(p_accent)
        };
        let has_preview_grad = p_backdrop.gradient_from.is_some() || p_backdrop.gradient_to.is_some();
        let preview_image = studio.cached_backdrop_image(p_backdrop.image.as_deref());

        let active_nav = {
            let is_solid = p_layout.nav_style == NavStyle::Solid;
            let is_outline = p_layout.nav_style == NavStyle::Outline;
            let is_pill = p_layout.nav_style == NavStyle::Pill;
            let is_bar = p_layout.nav_style == NavStyle::Bar;
            let nav_ink = if is_solid { p_accent_fg } else { p_fg };
            h_flex()
                .gap_1p5()
                .items_center()
                .px_2()
                .py_1()
                .rounded(p_rad_sm)
                .when(is_pill, |el| el.bg(Hsla { a: 0.18, ..p_accent }))
                .when(is_bar, |el| el.bg(Hsla { a: 0.10, ..p_accent }))
                .when(is_solid, |el| el.bg(p_accent))
                .when(is_outline, |el| el.border_1().border_color(p_accent).bg(Hsla { a: 0.08, ..p_accent }))
                .when(is_bar, |el| el.child(div().w(px(3.)).h(px(12.)).rounded_full().bg(p_accent)))
                .child(div().size(px(6.)).rounded_full().bg(if is_solid { p_accent_fg } else { p_accent }))
                .child(div().text_size(p_body_size).font_weight(FontWeight::MEDIUM).text_color(nav_ink).child(crate::i18n::t("Overview")))
        };

        let live_mockup = div()
            .relative()
            .w_full()
            .h(px(236.))
            .rounded(p_rad)
            .overflow_hidden()
            .border(p_bw)
            .border_color(p_border)
            .bg(p_bg)
            .font_family(p_font)
            .when_some(preview_image, |el, path| {
                let fit = match p_backdrop.image_fit {
                    BackdropFit::Cover => gpui::ObjectFit::Cover,
                    BackdropFit::Contain => gpui::ObjectFit::Contain,
                    BackdropFit::Fill => gpui::ObjectFit::Fill,
                };
                el.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .w_full()
                        .h_full()
                        .opacity(p_backdrop.image_opacity.clamp(0.0, 1.0))
                        .child(img(path).size_full().object_fit(fit)),
                )
            })
            .when(has_preview_grad, |el| {
                let alpha = p_backdrop.gradient_opacity.clamp(0.0, 1.0);
                let from = p_backdrop
                    .gradient_from
                    .or(p_backdrop.gradient_to)
                    .map(|c| Hsla { a: c.a * alpha, ..c })
                    .unwrap_or(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.0 });
                let to = p_backdrop
                    .gradient_to
                    .map(|c| Hsla { a: c.a * alpha, ..c })
                    .unwrap_or(Hsla { a: 0.0, ..from });
                el.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .w_full()
                        .h_full()
                        .bg(linear_gradient(
                            p_backdrop.gradient_angle,
                            linear_color_stop(from, 0.0),
                            linear_color_stop(to, 1.0),
                        )),
                )
            })
            .when(p_ascii.enabled && mini_ascii_alpha > 0.0 && !mini_ascii_lines.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .w_full()
                        .h_full()
                        .overflow_hidden()
                        .font_family(p_mono)
                        .text_size(px(p_ascii_px))
                        .line_height(px(p_ascii_lh))
                        .text_color(mini_ascii_color)
                        .flex()
                        .flex_col()
                        .children(mini_ascii_lines.into_iter().map(|line| {
                            div().h(px(p_ascii_lh)).whitespace_nowrap().child(line)
                        })),
                )
            })
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .w(px(116.))
                            .h_full()
                            .bg(p_side_fill)
                            .border_r(p_bw)
                            .border_color(p_border)
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(div().text_size(p_body_size).font_weight(FontWeight::SEMIBOLD).text_color(p_fg).child("OpenMouse"))
                            .child(active_nav)
                            .child(div().px_2().text_size(p_body_size).text_color(p_muted).child(crate::i18n::t("Games")))
                            .child(div().px_2().text_size(p_body_size).text_color(p_muted).child(crate::i18n::t("Marketplace")))
                            .child(div().flex_1())
                            .child(div().px_2().text_size(p_body_size).text_color(p_muted).child(crate::i18n::t("Settings"))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .p_4()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(p_title_size)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p_fg)
                                            .truncate()
                                            .child(if preview_title.trim().is_empty() {
                                                crate::i18n::t("Live Preview").to_string()
                                            } else {
                                                preview_title
                                            }),
                                    )
                                    .child(div().text_size(p_body_size).text_color(p_muted).child(crate::i18n::t("Colors, font, ASCII & shape"))),
                            )
                            .child(
                                div()
                                    .p_3()
                                    .rounded(p_rad)
                                    .bg(p_card)
                                    .border(p_bw)
                                    .border_color(p_border)
                                    .flex()
                                    .flex_col()
                                    .gap_2p5()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p_fg).child("Superlight 2"))
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded(if p_layout.radius == Some(0.0) { px(2.) } else { px(999.) })
                                                    .bg(Hsla { a: 0.16, ..p_accent })
                                                    .text_xs()
                                                    .text_color(p_accent)
                                                    .child("84%"),
                                            ),
                                    )
                                    .child(div().text_xs().text_color(p_muted).child(crate::i18n::t("800 DPI · 1000 Hz · Wireless")))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .h(px(26.))
                                                    .rounded(p_rad_sm)
                                                    .border_1()
                                                    .border_color(Hsla { a: 0.45, ..p_accent })
                                                    .bg(Hsla { a: 0.20, ..p_accent })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p_fg)
                                                    .child(crate::i18n::t("Configure")),
                                            )
                                            .child(
                                                div()
                                                    .px_2p5()
                                                    .h(px(26.))
                                                    .rounded(p_rad_sm)
                                                    .border_1()
                                                    .border_color(Hsla { a: 0.45, ..p_danger })
                                                    .bg(Hsla { a: 0.14, ..p_danger })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_xs()
                                                    .text_color(p_danger)
                                                    .child(crate::i18n::t("Reset")),
                                            ),
                                    ),
                            ),
                    ),
            );

        let actions = h_flex()
            .gap_2()
            .child(
                div()
                    .id("studio-save-local")
                    .flex_1()
                    .h(px(36.))
                    .rounded(style.radius_md())
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..border })
                    .bg(Hsla { a: 0.06, ..fg })
                    .hover(move |b| b.bg(Hsla { a: 0.12, ..fg }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(crate::i18n::t("Save & Apply"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_studio_theme(false, window, cx);
                    })),
            )
            .child(
                div()
                    .id("studio-save-publish")
                    .flex_1()
                    .h(px(36.))
                    .rounded(style.radius_md())
                    .border_1()
                    .border_color(Hsla { a: 0.50, ..accent })
                    .bg(Hsla { a: 0.20, ..accent })
                    .hover(move |b| b.bg(Hsla { a: 0.30, ..accent }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(crate::i18n::t("Save & Publish"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_studio_theme(true, window, cx);
                    })),
            );

        let (_, current_css) = studio.current_css(cx);
        let missing_fields = crate::marketplace::missing_theme_fields(&current_css);
        let is_complete = missing_fields.is_empty();
        let css_valid = draft.is_some() && is_complete;
        let css_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(style.card_padding())
            .rounded(style.radius_lg())
            .border_1()
            .border_color(if css_valid { style.border_color(border, 0.55) } else { cx.theme().danger })
            .bg(surface)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("CSS editor")))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if css_valid { muted } else { cx.theme().danger })
                            .child(crate::i18n::t(if css_valid {
                                "Complete & synced"
                            } else {
                                "Missing or invalid fields"
                            })),
                    ),
            )
            .child(Editor::new(&studio.css_editor).h(px(280.)));

        let right_col = div()
            .flex()
            .flex_col()
            .gap_4()
            .w(px(420.))
            .flex_none()
            .child(
                self.studio_card(cx)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Live preview")))
                    .child(live_mockup)
                    .when(!is_complete, |card| {
                        card.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(crate::i18n::tf("Missing or invalid: {fields}", &[("fields", &missing_fields.join(", "))])),
                        )
                    })
                    .child(actions)
                    .child(div().text_xs().text_color(muted).child(
                        match &self.settings.marketplace_session {
                            Some(s) => crate::i18n::tf("Publishing as {username} (Discord verified).", &[("username", &s.username)]),
                            None => crate::i18n::t("Publishing requires Discord sign-in to prevent spam and bot activity.").to_string(),
                        },
                    )),
            )
            .child(css_card);

        let left_col = div()
            .flex()
            .flex_col()
            .gap_4()
            .flex_1()
            .min_w(px(400.))
            .child(tab_bar)
            .child(left_body);

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(top)
            .child(presets)
            .child(h_flex().gap_5().items_start().flex_wrap().child(left_col).child(right_col))
    }
}
