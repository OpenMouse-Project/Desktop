//! CSS custom themes and the OpenMouse Marketplace catalog.
//!
//! Designed as a unified extension system: **Themes** ship today, and the same
//! catalog schema (`MarketplaceCatalog.plugins`) is ready to host community
//! **Plugins** in the future without breaking existing clients.
//!
//! ## CSS Theme Format
//! Themes are plain `.css` files stored in `<config_dir>/openmouse/themes/`:
//!
//! ```css
//! /* @name: Catppuccin Mocha
//!  * @author: OpenMouse
//!  * @version: 1.0.0
//!  * @description: Soothing pastel dark theme.
//!  * @mode: dark
//!  */
//! :root {
//!   /* Core palette */
//!   --bg: #1e1e2e;
//!   --sidebar: #181825;
//!   --card: #1b1b29;
//!   --border: #45475a;
//!   --muted: #313244;
//!   --muted-fg: #a6adc8;
//!   --fg: #cdd6f4;
//!   --accent: #cba6f7;
//!   --accent-fg: #11111b;
//!   --danger: #f38ba8;
//!   --success: #a6e3a1;
//!   --warning: #f9e2af;
//!   --info: #89b4fa;
//!
//!   /* Typography (optional) */
//!   --font-family: "Inter";
//!   --mono-font-family: "JetBrains Mono";
//!   --font-size: 14px;
//!   --mono-font-size: 13px;
//!
//!   /* ASCII backdrop (optional) */
//!   --ascii-enabled: true;
//!   --ascii-pattern: clouds; /* clouds | matrix | waves | grid | rings | topo | stars | custom */
//!   --ascii-chars: " .:-=+*x#%@";
//!   --ascii-origin: top-right; /* top-right | top-left | bottom-right | bottom-left | center | full */
//!   --ascii-opacity: 0.09;
//!
//!   /* Layout & backdrop (optional) */
//!   --radius: 8px;
//!   --border-width: 1px;
//!   --card-opacity: 0.82;
//!   --sidebar-opacity: 0.35;
//!   --nav-style: pill; /* pill | bar | solid | outline */
//!   --density: comfortable; /* compact | comfortable | spacious */
//! }
//! ```
//!
//! Pure data tokens only - no arbitrary selectors or executable code.
//! All tokens beyond the core 8 palette colors are optional so existing
//! Marketplace themes remain 100% compatible.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::Hsla;
use serde::{Deserialize, Serialize};

use crate::theme::{best_contrast_ink, rgb_to_hsla};

/// Default remote Marketplace index (can be overridden via `OPENMOUSE_MARKETPLACE_URL`).
pub const DEFAULT_CATALOG_URL: &str = "https://marketplace.openmouse.app/index.json";

/// Default Marketplace submission endpoint (can be overridden via `OPENMOUSE_MARKETPLACE_API`).
pub const DEFAULT_SUBMIT_URL: &str = "https://marketplace.openmouse.app/api/themes/submit";

/// Default Marketplace plugin submission endpoint (can be overridden via `OPENMOUSE_MARKETPLACE_PLUGIN_API`).
pub const DEFAULT_PLUGIN_SUBMIT_URL: &str = "https://marketplace.openmouse.app/api/plugins/submit";

/// Default Discord OAuth2 start endpoint (can be overridden via `OPENMOUSE_MARKETPLACE_AUTH_URL`).
pub const DEFAULT_AUTH_START_URL: &str = "https://marketplace.openmouse.app/auth/discord/start";

/// Signed-in Discord Marketplace session (persisted in `settings.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketplaceSession {
    pub user_id: String,
    pub username: String,
    pub token: String,
}

/// Maximum accepted `.css` theme file size (256 KiB).
const MAX_THEME_BYTES: usize = 256 * 1024;
const MAX_CATALOG_BYTES: usize = 8 * 1024 * 1024;

/// Pattern generator for the ASCII art backdrop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AsciiPattern {
    #[default]
    Clouds,
    Matrix,
    Waves,
    Grid,
    Rings,
    Topo,
    Stars,
    Custom,
}

impl AsciiPattern {
    pub const ALL: [AsciiPattern; 8] = [
        AsciiPattern::Clouds,
        AsciiPattern::Matrix,
        AsciiPattern::Waves,
        AsciiPattern::Grid,
        AsciiPattern::Rings,
        AsciiPattern::Topo,
        AsciiPattern::Stars,
        AsciiPattern::Custom,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AsciiPattern::Clouds => "clouds",
            AsciiPattern::Matrix => "matrix",
            AsciiPattern::Waves => "waves",
            AsciiPattern::Grid => "grid",
            AsciiPattern::Rings => "rings",
            AsciiPattern::Topo => "topo",
            AsciiPattern::Stars => "stars",
            AsciiPattern::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AsciiPattern::Clouds => "Clouds",
            AsciiPattern::Matrix => "Matrix",
            AsciiPattern::Waves => "Waves",
            AsciiPattern::Grid => "Grid",
            AsciiPattern::Rings => "Rings",
            AsciiPattern::Topo => "Topo",
            AsciiPattern::Stars => "Stars",
            AsciiPattern::Custom => "Custom",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "clouds" | "cloud" | "noise" | "fbm" => Some(AsciiPattern::Clouds),
            "matrix" | "rain" | "digital" => Some(AsciiPattern::Matrix),
            "waves" | "wave" | "sine" | "ripple" => Some(AsciiPattern::Waves),
            "grid" | "dots" | "lattice" | "mesh" => Some(AsciiPattern::Grid),
            "rings" | "ring" | "radar" | "radial" => Some(AsciiPattern::Rings),
            "topo" | "topographic" | "contour" | "contours" => Some(AsciiPattern::Topo),
            "stars" | "starfield" | "scatter" | "sparkle" => Some(AsciiPattern::Stars),
            "custom" | "art" | "text" | "banner" => Some(AsciiPattern::Custom),
            _ => None,
        }
    }
}

/// Anchor / falloff origin for the ASCII art field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AsciiOrigin {
    #[default]
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
    Center,
    Full,
}

impl AsciiOrigin {
    pub const ALL: [AsciiOrigin; 6] = [
        AsciiOrigin::TopRight,
        AsciiOrigin::TopLeft,
        AsciiOrigin::BottomRight,
        AsciiOrigin::BottomLeft,
        AsciiOrigin::Center,
        AsciiOrigin::Full,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AsciiOrigin::TopRight => "top-right",
            AsciiOrigin::TopLeft => "top-left",
            AsciiOrigin::BottomRight => "bottom-right",
            AsciiOrigin::BottomLeft => "bottom-left",
            AsciiOrigin::Center => "center",
            AsciiOrigin::Full => "full",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AsciiOrigin::TopRight => "Top Right",
            AsciiOrigin::TopLeft => "Top Left",
            AsciiOrigin::BottomRight => "Bottom Right",
            AsciiOrigin::BottomLeft => "Bottom Left",
            AsciiOrigin::Center => "Center",
            AsciiOrigin::Full => "Full",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top-right" | "topright" | "tr" => Some(AsciiOrigin::TopRight),
            "top-left" | "topleft" | "tl" => Some(AsciiOrigin::TopLeft),
            "bottom-right" | "bottomright" | "br" => Some(AsciiOrigin::BottomRight),
            "bottom-left" | "bottomleft" | "bl" => Some(AsciiOrigin::BottomLeft),
            "center" | "middle" => Some(AsciiOrigin::Center),
            "full" | "all" | "uniform" | "everywhere" => Some(AsciiOrigin::Full),
            _ => None,
        }
    }
}

/// Entrance motion for the ASCII backdrop when switching themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AsciiAnimate {
    #[default]
    Sweep,
    None,
}

impl AsciiAnimate {
    pub fn as_str(self) -> &'static str {
        match self {
            AsciiAnimate::Sweep => "sweep",
            AsciiAnimate::None => "none",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sweep" | "slide" | "true" | "on" | "yes" | "1" => Some(AsciiAnimate::Sweep),
            "none" | "off" | "false" | "static" | "no" | "0" => Some(AsciiAnimate::None),
            _ => None,
        }
    }
}

/// Placement mode when `AsciiPattern::Custom` renders user-supplied ASCII art.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AsciiArtMode {
    #[default]
    Single,
    Tile,
}

impl AsciiArtMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AsciiArtMode::Single => "single",
            AsciiArtMode::Tile => "tile",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "single" | "once" | "anchor" | "anchored" => Some(AsciiArtMode::Single),
            "tile" | "tiled" | "repeat" => Some(AsciiArtMode::Tile),
            _ => None,
        }
    }
}

/// Full ASCII backdrop configuration for a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct AsciiThemeConfig {
    pub enabled: bool,
    pub pattern: AsciiPattern,
    /// Ordered character ramp (lightest/space -> densest). `None` uses `" .:-=+*x#%@"`.
    pub chars: Option<String>,
    pub origin: AsciiOrigin,
    /// Peak opacity (`0.0..=1.0`). `None` uses the default `0.09`.
    pub opacity: Option<f32>,
    /// Ink color override. `None` follows the active theme's primary accent.
    pub color: Option<Hsla>,
    /// Cell font size in px (`8.0..=28.0`). `None` uses the active mono font size.
    pub font_size: Option<f32>,
    /// Noise/pattern frequency multiplier (`0.3..=3.0`). Default `1.0`.
    pub scale: f32,
    /// Falloff reach (`0.2..=2.0`). Default `0.9`.
    pub reach: f32,
    pub animate: AsciiAnimate,
    /// Optional fixed seed for deterministic generation; `None` uses per-launch seed.
    pub seed: Option<u32>,
    /// Multi-line custom ASCII art (used when `pattern == AsciiPattern::Custom`).
    pub custom_art: Option<String>,
    pub custom_art_mode: AsciiArtMode,
}

impl Default for AsciiThemeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            pattern: AsciiPattern::Clouds,
            chars: None,
            origin: AsciiOrigin::TopRight,
            opacity: None,
            color: None,
            font_size: None,
            scale: 1.0,
            reach: 0.9,
            animate: AsciiAnimate::Sweep,
            seed: None,
            custom_art: None,
            custom_art_mode: AsciiArtMode::Single,
        }
    }
}

impl AsciiThemeConfig {
    /// Deterministic cache key for all properties that change the generated cell grid.
    pub fn grid_fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&[self.enabled as u8, self.pattern as u8, self.origin as u8, self.custom_art_mode as u8]);
        mix(&self.scale.to_bits().to_le_bytes());
        mix(&self.reach.to_bits().to_le_bytes());
        if let Some(op) = self.opacity {
            mix(&[1]);
            mix(&op.to_bits().to_le_bytes());
        } else {
            mix(&[0]);
        }
        if let Some(seed) = self.seed {
            mix(&[1]);
            mix(&seed.to_le_bytes());
        } else {
            mix(&[0]);
        }
        if let Some(chars) = &self.chars {
            mix(&[1]);
            mix(chars.as_bytes());
        } else {
            mix(&[0]);
        }
        if let Some(art) = &self.custom_art {
            mix(&[1]);
            mix(art.as_bytes());
        } else {
            mix(&[0]);
        }
        h
    }
}

/// Font and typography overrides for a theme.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TypographyConfig {
    pub font_family: Option<String>,
    pub mono_font_family: Option<String>,
    pub font_size: Option<f32>,
    pub mono_font_size: Option<f32>,
    /// Optional `.ttf`/`.otf` filename in `<config_dir>/openmouse/fonts/` or absolute path.
    pub font_file: Option<String>,
    /// Optional monospace `.ttf`/`.otf` filename in `<config_dir>/openmouse/fonts/` or path.
    pub mono_font_file: Option<String>,
}

/// Active sidebar nav item indicator style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NavStyle {
    #[default]
    Pill,
    Bar,
    Solid,
    Outline,
}

impl NavStyle {
    pub const ALL: [NavStyle; 4] = [NavStyle::Pill, NavStyle::Bar, NavStyle::Solid, NavStyle::Outline];

    pub fn as_str(self) -> &'static str {
        match self {
            NavStyle::Pill => "pill",
            NavStyle::Bar => "bar",
            NavStyle::Solid => "solid",
            NavStyle::Outline => "outline",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NavStyle::Pill => "Pill",
            NavStyle::Bar => "Bar",
            NavStyle::Solid => "Solid",
            NavStyle::Outline => "Outline",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pill" | "soft" | "tinted" => Some(NavStyle::Pill),
            "bar" | "line" | "minimal" => Some(NavStyle::Bar),
            "solid" | "filled" | "bold" => Some(NavStyle::Solid),
            "outline" | "border" | "bordered" => Some(NavStyle::Outline),
            _ => None,
        }
    }
}

/// Spacing & padding density across cards and chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl UiDensity {
    pub const ALL: [UiDensity; 3] = [UiDensity::Compact, UiDensity::Comfortable, UiDensity::Spacious];

    pub fn as_str(self) -> &'static str {
        match self {
            UiDensity::Compact => "compact",
            UiDensity::Comfortable => "comfortable",
            UiDensity::Spacious => "spacious",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UiDensity::Compact => "Compact",
            UiDensity::Comfortable => "Comfortable",
            UiDensity::Spacious => "Spacious",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" | "tight" | "dense" => Some(UiDensity::Compact),
            "comfortable" | "default" | "normal" => Some(UiDensity::Comfortable),
            "spacious" | "relaxed" | "airy" => Some(UiDensity::Spacious),
            _ => None,
        }
    }
}

/// Geometry, surfaces, borders, and shell chrome styling for a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutThemeConfig {
    /// Base corner radius in px (`0.0..=24.0`). `None` keeps toolkit/app defaults.
    pub radius: Option<f32>,
    /// Large card/panel corner radius in px (`0.0..=28.0`). `None` derives from `radius` or default `12.0`.
    pub radius_lg: Option<f32>,
    /// Card & chrome border thickness in px (`0.0..=3.0`). Default `1.0`.
    pub border_width: f32,
    /// Border alpha (`0.0..=1.0`). `None` keeps default `0.55`.
    pub border_opacity: Option<f32>,
    /// Card/panel surface alpha (`0.0..=1.0`). `None` keeps default `0.82`.
    pub card_opacity: Option<f32>,
    /// Sidebar backdrop alpha (`0.0..=1.0`). `None` keeps default `0.35`.
    pub sidebar_opacity: Option<f32>,
    /// Expanded sidebar width in px (`200.0..=320.0`). `None` keeps default `264.0`.
    pub sidebar_width: Option<f32>,
    pub nav_style: NavStyle,
    pub density: UiDensity,
    pub shadow: bool,
}

impl Default for LayoutThemeConfig {
    fn default() -> Self {
        Self {
            radius: None,
            radius_lg: None,
            border_width: 1.0,
            border_opacity: None,
            card_opacity: None,
            sidebar_opacity: None,
            sidebar_width: None,
            nav_style: NavStyle::Pill,
            density: UiDensity::Comfortable,
            shadow: true,
        }
    }
}

/// Object-fit mode for custom background images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BackdropFit {
    #[default]
    Cover,
    Contain,
    Fill,
}

impl BackdropFit {
    pub const ALL: [BackdropFit; 3] = [BackdropFit::Cover, BackdropFit::Contain, BackdropFit::Fill];

    pub fn as_str(self) -> &'static str {
        match self {
            BackdropFit::Cover => "cover",
            BackdropFit::Contain => "contain",
            BackdropFit::Fill => "fill",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BackdropFit::Cover => "Cover",
            BackdropFit::Contain => "Contain",
            BackdropFit::Fill => "Stretch",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cover" => Some(BackdropFit::Cover),
            "contain" => Some(BackdropFit::Contain),
            "fill" | "stretch" => Some(BackdropFit::Fill),
            _ => None,
        }
    }
}

/// Optional gradient wash and background image layered behind the UI shell.
#[derive(Debug, Clone, PartialEq)]
pub struct BackdropThemeConfig {
    pub gradient_from: Option<Hsla>,
    pub gradient_to: Option<Hsla>,
    pub gradient_angle: f32,
    pub gradient_opacity: f32,
    pub image: Option<String>,
    pub image_opacity: f32,
    pub image_fit: BackdropFit,
}

impl Default for BackdropThemeConfig {
    fn default() -> Self {
        Self {
            gradient_from: None,
            gradient_to: None,
            gradient_angle: 135.0,
            gradient_opacity: 0.35,
            image: None,
            image_opacity: 0.22,
            image_fit: BackdropFit::Cover,
        }
    }
}

/// Parsed CSS theme ready to paint onto the live GPUI [`Theme`](gpui_kit::component::Theme).
#[derive(Debug, Clone)]
pub struct CssTheme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub is_light: bool,
    pub bg: Hsla,
    pub sidebar: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_fg: Hsla,
    pub fg: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub danger: Option<Hsla>,
    /// Optional dedicated card/panel surface color (defaults to `sidebar`).
    pub card: Option<Hsla>,
    /// Optional dedicated titlebar color (defaults to `sidebar`).
    pub titlebar: Option<Hsla>,
    /// Optional semantic colors.
    pub success: Option<Hsla>,
    pub warning: Option<Hsla>,
    pub info: Option<Hsla>,
    pub selection: Option<Hsla>,
    pub input: Option<Hsla>,
    pub typography: TypographyConfig,
    pub ascii: AsciiThemeConfig,
    pub layout: LayoutThemeConfig,
    pub backdrop: BackdropThemeConfig,
    /// Five preview hex swatches (`bg`, `sidebar`, `muted`, `accent`, `fg`).
    pub swatches: [Hsla; 5],
}

/// An installed `.css` theme living in `<config_dir>/openmouse/themes/`.
#[derive(Debug, Clone)]
pub struct InstalledTheme {
    pub theme: CssTheme,
    pub path: PathBuf,
}

/// Remote/bundled Marketplace index. `plugins` is reserved for future plugin
/// marketplace support so the schema won't need a breaking version bump later.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MarketplaceCatalog {
    #[serde(default = "default_catalog_version")]
    pub version: u32,
    #[serde(default)]
    pub themes: Vec<MarketplaceTheme>,
    #[serde(default)]
    pub plugins: Vec<MarketplacePlugin>,
}

fn default_catalog_version() -> u32 {
    1
}

/// One theme listing in the Marketplace catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplaceTheme {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// `"dark"` or `"light"`.
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub verified: bool,
    /// Up to 5 hex colors shown on the card before downloading the CSS.
    #[serde(default)]
    pub swatches: Vec<String>,
    /// Remote `.css` URL (optional for bundled starter themes).
    #[serde(default)]
    pub css_url: Option<String>,
    /// Inline CSS payload (used by the built-in starter catalog).
    #[serde(default)]
    pub css: Option<String>,
}

/// Downloadable / bundled community plugin payload (`plugin.json` + JS entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginBundle {
    pub manifest: crate::plugins::PluginManifest,
    pub script: String,
}

/// One plugin listing in the Marketplace catalog (official built-in or community).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketplacePlugin {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default = "default_plugin_icon")]
    pub icon: String,
    #[serde(default)]
    pub permissions: Vec<crate::plugins::PluginPermission>,
    #[serde(default)]
    pub homepage: Option<String>,
    /// Remote JSON bundle URL (`GET /plugins/<id>/bundle.json`).
    #[serde(default)]
    pub bundle_url: Option<String>,
    /// Inline plugin bundle (for bundled starter community plugins).
    #[serde(default)]
    pub bundle: Option<PluginBundle>,
}

fn default_plugin_icon() -> String {
    "plug".to_string()
}

fn default_version() -> String {
    "1.0.0".to_string()
}

fn default_mode() -> String {
    "dark".to_string()
}

/// `<config_dir>/openmouse/themes`.
pub fn themes_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("openmouse").join("themes"))
}

/// `<config_dir>/openmouse/plugins` — community Marketplace plugins live here,
/// each in its own `<id>/` subfolder containing `plugin.json` and `main.js`.
pub fn plugins_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("openmouse").join("plugins"))
}

/// Opens `<config_dir>/openmouse/plugins` in the OS file manager (creating it first).
pub fn open_plugins_folder() {
    let Some(dir) = plugins_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(&dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
}

/// Downloads a remote community plugin bundle or returns its inline bundle.
pub fn fetch_plugin_bundle(entry: &MarketplacePlugin) -> Result<PluginBundle, String> {
    if let Some(bundle) = &entry.bundle {
        return Ok(bundle.clone());
    }
    let url = entry
        .bundle_url
        .as_deref()
        .ok_or_else(|| "Plugin has no download URL.".to_string())?;
    let raw = curl_get(url, MAX_THEME_BYTES * 2)?;
    serde_json::from_str::<PluginBundle>(&raw)
        .map_err(|e| format!("Invalid plugin bundle: {e}"))
}

/// Installs a community plugin bundle into `<config_dir>/openmouse/plugins/<id>/`.
pub fn install_plugin_bundle(bundle: &PluginBundle) -> Result<PathBuf, String> {
    let dir = plugins_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    install_plugin_bundle_in(&dir, bundle)
}

pub fn install_plugin_bundle_in(root: &Path, bundle: &PluginBundle) -> Result<PathBuf, String> {
    let id = sanitize_id(&bundle.manifest.id);
    if id.is_empty() {
        return Err("Invalid plugin id.".to_string());
    }
    if id == crate::plugins::PLUGIN_ID_OBS || id == crate::plugins::PLUGIN_ID_DISCORD {
        return Err(format!("Cannot overwrite built-in plugin \"{id}\"."));
    }
    let mut manifest = bundle.manifest.clone();
    manifest.id = id.clone();
    manifest.builtin = false;
    let entry_name = manifest.entry.clone().unwrap_or_else(|| "main.js".to_string());
    if entry_name.contains("..") || entry_name.contains('/') || entry_name.contains('\\') {
        return Err("Invalid plugin entry filename.".to_string());
    }
    manifest.entry = Some(entry_name.clone());

    let plugin_dir = root.join(&id);
    std::fs::create_dir_all(&plugin_dir)
        .map_err(|e| format!("Could not create plugin folder: {e}"))?;
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Could not serialize plugin manifest: {e}"))?;
    std::fs::write(plugin_dir.join("plugin.json"), manifest_json)
        .map_err(|e| format!("Could not write plugin.json: {e}"))?;
    std::fs::write(plugin_dir.join(&entry_name), &bundle.script)
        .map_err(|e| format!("Could not write {entry_name}: {e}"))?;
    Ok(plugin_dir)
}

/// Removes an installed community plugin folder from `<config_dir>/openmouse/plugins/<id>`.
pub fn remove_plugin(id: &str) -> Result<(), String> {
    let clean = sanitize_id(id);
    if clean == crate::plugins::PLUGIN_ID_OBS || clean == crate::plugins::PLUGIN_ID_DISCORD {
        return Err("Built-in official plugins cannot be uninstalled.".to_string());
    }
    let Some(dir) = plugins_dir() else {
        return Err("Could not locate config directory.".to_string());
    };
    let target = dir.join(&clean);
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .map_err(|e| format!("Could not remove plugin folder: {e}"))?;
    }
    Ok(())
}

/// Scaffolds a working starter community JS plugin in `<config_dir>/openmouse/plugins/`
/// and opens the plugins folder so developers can iterate immediately.
pub fn create_starter_plugin() -> Result<PathBuf, String> {
    let root = plugins_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("Could not create plugins folder: {e}"))?;
    let mut id = "my-plugin".to_string();
    let mut n = 1u32;
    while root.join(&id).exists() {
        n += 1;
        id = format!("my-plugin-{n}");
    }
    let manifest = crate::plugins::PluginManifest {
        id: id.clone(),
        name: "My Custom Plugin".to_string(),
        author: "Community".to_string(),
        version: "1.0.0".to_string(),
        description: "Logs active mouse DPI and running game changes.".to_string(),
        verified: false,
        builtin: false,
        icon: "plug".to_string(),
        permissions: vec![
            crate::plugins::PluginPermission::DeviceRead,
            crate::plugins::PluginPermission::GameRead,
        ],
        settings: vec![crate::plugins::PluginSettingDef::Toggle {
            key: "log_changes".to_string(),
            title: "Log changes".to_string(),
            description: "Write device and game updates to the OpenMouse log.".to_string(),
            default: true,
            icon: Some("gauge".to_string()),
        }],
        entry: Some("main.js".to_string()),
        homepage: None,
    };
    let script = r#"// OpenMouse Community Plugin (QuickJS)
// Host API: openmouse.log(msg), openmouse.setStatus(kind, text), openmouse.setNote(text)

let config = { log_changes: true };

function summarize(state) {
  const mice = (state.devices || []).filter((d) => !d.keyboard && d.dpi);
  const active = mice.find((d) => d.key === state.activeMouseKey) || mice[0];
  const mouseText = active ? `${active.name} (${Math.round(active.dpi)} DPI)` : "No active mouse";
  const gameText = state.runningGame ? ` · Playing ${state.runningGame}` : "";
  const summary = mouseText + gameText;
  openmouse.setNote(summary);
  if (config.log_changes) {
    openmouse.log(summary);
  }
}

module.exports = {
  onEnable(cfg, state) {
    config = Object.assign({ log_changes: true }, cfg);
    openmouse.setStatus("running", "Running");
    summarize(state);
  },
  onConfigChange(cfg, state) {
    config = Object.assign({ log_changes: true }, cfg);
    summarize(state);
  },
  onStateChange(state) {
    summarize(state);
  },
  onDisable() {
    openmouse.log("Plugin disabled");
  },
};
"#
    .to_string();
    let dir = install_plugin_bundle_in(&root, &PluginBundle { manifest, script })?;
    open_plugins_folder();
    Ok(dir)
}

/// Uploads a local community plugin directly to the Marketplace Worker.
pub fn submit_plugin(plugin_dir: &Path, session_token: &str) -> Result<String, String> {
    if session_token.trim().is_empty() {
        return Err("Sign in with Discord first to publish plugins.".to_string());
    }
    let manifest_raw = std::fs::read_to_string(plugin_dir.join("plugin.json"))
        .map_err(|e| format!("Could not read plugin.json: {e}"))?;
    let manifest: crate::plugins::PluginManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Invalid plugin.json: {e}"))?;
    let entry_name = manifest.entry.as_deref().unwrap_or("main.js");
    if entry_name.contains("..") || entry_name.contains('/') || entry_name.contains('\\') {
        return Err("Invalid plugin entry filename.".to_string());
    }
    let script = std::fs::read_to_string(plugin_dir.join(entry_name))
        .map_err(|e| format!("Could not read {entry_name}: {e}"))?;

    let payload = serde_json::json!({
        "manifest": manifest,
        "script": script,
    });
    let body = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let url = std::env::var("OPENMOUSE_MARKETPLACE_PLUGIN_API")
        .unwrap_or_else(|_| DEFAULT_PLUGIN_SUBMIT_URL.to_string());
    let curl_quote = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    let config = format!(
        "header = {}\ndata-binary = {}\n",
        curl_quote(&format!("Authorization: Bearer {session_token}")),
        curl_quote(&body)
    );

    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .args([
            "-sS",
            "--max-time",
            "15",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-K",
            "-",
            "-w",
            "\n%{http_code}",
            &url,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(config.as_bytes());
            }
            child.wait_with_output()
        })
        .map_err(|e| format!("Upload failed: {e}"))?;

    let text = String::from_utf8_lossy(&output.stdout);
    let (resp_body, status_line) = text.rsplit_once('\n').unwrap_or((&text, "0"));
    let status: u16 = status_line.trim().parse().unwrap_or(0);
    let parsed: serde_json::Value = serde_json::from_str(resp_body).unwrap_or_default();

    if (200..300).contains(&status) {
        let state = parsed
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("published")
            .to_string();
        return Ok(state);
    }
    if let Some(err) = parsed.get("error").and_then(|v| v.as_str()) {
        return Err(err.to_string());
    }
    Err(format!("Plugin upload failed (HTTP {status})."))
}

/// `<config_dir>/openmouse/fonts` — custom `.ttf`/`.otf` fonts dropped or imported here
/// are automatically registered with GPUI so any CSS theme can reference them by family name.
pub fn fonts_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("openmouse").join("fonts"))
}

/// Resolves a theme asset path (such as `--bg-image` or `--font-file`):
/// accepts an absolute path, or a filename relative to `themes/`, `themes/assets/`,
/// `fonts/`, or `<config_dir>/openmouse/`.
pub fn resolve_theme_asset(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let direct = PathBuf::from(trimmed);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct);
    }
    if let Some(dir) = themes_dir() {
        let in_themes = dir.join(trimmed);
        if in_themes.is_file() {
            return Some(in_themes);
        }
        let in_assets = dir.join("assets").join(trimmed);
        if in_assets.is_file() {
            return Some(in_assets);
        }
    }
    if let Some(dir) = fonts_dir() {
        let in_fonts = dir.join(trimmed);
        if in_fonts.is_file() {
            return Some(in_fonts);
        }
    }
    if let Some(dir) = dirs::config_dir().map(|c| c.join("openmouse")) {
        let in_root = dir.join(trimmed);
        if in_root.is_file() {
            return Some(in_root);
        }
    }
    None
}

/// Allocates a collision-free filename in `dir` for `source`: reuses an
/// existing file only when it refers to the same path or has identical bytes.
fn allocate_asset_dest(
    dir: &Path,
    stem: &str,
    ext: &str,
    source: &Path,
) -> Result<(String, PathBuf, bool), String> {
    let source_bytes = std::fs::read(source)
        .map_err(|e| format!("Could not read source file: {e}"))?;
    let mut n = 1usize;
    loop {
        let filename = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let dest = dir.join(&filename);
        if !dest.exists() {
            return Ok((filename, dest, false));
        }
        if source == dest
            || std::fs::read(&dest)
                .ok()
                .is_some_and(|existing| existing == source_bytes)
        {
            return Ok((filename, dest, true));
        }
        n += 1;
    }
}

/// Copies a user-selected `.ttf` or `.otf` font file into `<config_dir>/openmouse/fonts/`
/// and returns its stored filename.
pub fn import_font_file(source: &Path) -> Result<(String, PathBuf), String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "ttf" | "otf") {
        return Err("Choose a .ttf or .otf font file.".to_string());
    }
    let dir = fonts_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create fonts folder: {e}"))?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_id)
        .unwrap_or_else(|| "custom-font".to_string());
    let (filename, dest, already_present) = allocate_asset_dest(&dir, &stem, &ext, source)?;
    if !already_present {
        std::fs::copy(source, &dest).map_err(|e| format!("Could not copy font file: {e}"))?;
    }
    Ok((filename, dest))
}

/// Copies a user-selected background image into `<config_dir>/openmouse/themes/assets/`
/// and returns its relative asset name (`assets/<file>`).
pub fn import_theme_image(source: &Path) -> Result<String, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif") {
        return Err("Choose a PNG, JPG, WebP, BMP, or GIF image.".to_string());
    }
    let dir = themes_dir()
        .ok_or_else(|| "Could not locate config directory.".to_string())?
        .join("assets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create theme assets folder: {e}"))?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_id)
        .unwrap_or_else(|| "backdrop".to_string());
    let (filename, dest, already_present) = allocate_asset_dest(&dir, &stem, &ext, source)?;
    if !already_present {
        std::fs::copy(source, &dest).map_err(|e| format!("Could not copy image file: {e}"))?;
    }
    Ok(format!("assets/{filename}"))
}

/// Sanitizes a theme id into a safe lowercase filename stem (`a-z`, `0-9`, `-`, `_`).
pub fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-theme".to_string()
    } else {
        trimmed
    }
}

/// Parses a CSS custom-property theme file into a [`CssTheme`].
pub fn parse_css_theme(id: &str, css: &str) -> Result<CssTheme, String> {
    if css.len() > MAX_THEME_BYTES {
        return Err("Theme file is too large (max 256 KB).".to_string());
    }
    let meta = parse_metadata_comments(css);
    let vars = parse_css_variables(css);
    if vars.is_empty() {
        return Err("No CSS custom properties (`--bg`, `--accent`, etc.) found.".to_string());
    }

    let is_light = meta
        .get("mode")
        .map(|m| m.eq_ignore_ascii_case("light"))
        .unwrap_or(false);

    // Base fallback shell (matches Matt dark / Matt light in `theme.rs`).
    let (def_bg, def_sidebar, def_border, def_muted, def_muted_fg, def_fg, def_accent) = if is_light {
        (
            rgb_to_hsla((247, 247, 244)),
            rgb_to_hsla((239, 239, 234)),
            rgb_to_hsla((220, 220, 214)),
            rgb_to_hsla((228, 228, 223)),
            rgb_to_hsla((115, 115, 112)),
            rgb_to_hsla((20, 20, 20)),
            rgb_to_hsla((47, 158, 90)),
        )
    } else {
        (
            rgb_to_hsla((13, 13, 15)),
            rgb_to_hsla((13, 13, 15)),
            rgb_to_hsla((41, 41, 45)),
            rgb_to_hsla((28, 28, 32)),
            rgb_to_hsla((133, 133, 138)),
            rgb_to_hsla((247, 247, 247)),
            rgb_to_hsla((93, 222, 137)),
        )
    };

    let pick = |keys: &[&str]| -> Option<Hsla> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                if let Some(color) = parse_css_color(val) {
                    return Some(color);
                }
            }
        }
        None
    };

    let bg = pick(&["bg", "background", "ink"]).unwrap_or(def_bg);
    let sidebar = pick(&["sidebar", "titlebar", "title-bar"]).unwrap_or(bg);
    let border = pick(&["border", "line"]).unwrap_or(def_border);
    let muted = pick(&["muted", "surface", "card"]).unwrap_or(def_muted);
    let muted_fg = pick(&["muted-fg", "muted-foreground", "faint", "subtext"]).unwrap_or(def_muted_fg);
    let fg = pick(&["fg", "foreground", "text"]).unwrap_or(def_fg);
    let accent = pick(&["accent", "primary"]).unwrap_or(def_accent);
    let accent_fg = pick(&["accent-fg", "accent-foreground", "primary-fg", "primary-foreground"])
        .unwrap_or_else(|| best_contrast_ink(accent));
    let danger = pick(&["danger", "error", "red"]);
    let card = pick(&["card", "card-bg", "panel"]);
    let titlebar = pick(&["titlebar", "title-bar"]);
    let success = pick(&["success", "green"]);
    let warning = pick(&["warning", "warn", "amber", "yellow"]);
    let info = pick(&["info", "blue", "cyan"]);
    let selection = pick(&["selection", "highlight"]);
    let input = pick(&["input", "input-bg"]);

    // If `--sidebar` wasn't explicitly set and `--bg` wasn't either, keep `def_sidebar`.
    let sidebar = if pick(&["sidebar", "titlebar", "title-bar"]).is_none()
        && pick(&["bg", "background", "ink"]).is_none()
    {
        def_sidebar
    } else {
        sidebar
    };

    let pick_str = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                let s = unquote_css_value(val);
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    };

    // Same as `pick_str`, but preserves leading/trailing whitespace inside quotes
    // (critical for `--ascii-chars: " .:-=+*x#%@"` where space is density 0).
    let pick_raw_str = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                let s = unquote_css_value_preserve_ws(val);
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    };

    let pick_px = |keys: &[&str], min: f32, max: f32| -> Option<f32> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                if let Some(n) = parse_css_px(val) {
                    return Some(n.clamp(min, max));
                }
            }
        }
        None
    };

    let pick_unit = |keys: &[&str], min: f32, max: f32| -> Option<f32> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                if let Some(n) = parse_css_unit_or_pct(val) {
                    return Some(n.clamp(min, max));
                }
            }
        }
        None
    };

    let pick_float = |keys: &[&str], min: f32, max: f32| -> Option<f32> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                let cleaned = unquote_css_value(val);
                let num = cleaned
                    .trim_end_matches("deg")
                    .trim_end_matches("px")
                    .trim_end_matches('%')
                    .trim();
                if let Ok(n) = num.parse::<f32>() {
                    if n.is_finite() {
                        return Some(n.clamp(min, max));
                    }
                }
            }
        }
        None
    };

    let pick_bool = |keys: &[&str]| -> Option<bool> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                if let Some(b) = parse_css_bool(val) {
                    return Some(b);
                }
            }
        }
        None
    };

    let pick_font_family = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(val) = vars.get(k) {
                let name = first_font_name(val);
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        None
    };

    let typography = TypographyConfig {
        font_family: pick_font_family(&["font-family", "font", "ui-font"]),
        mono_font_family: pick_font_family(&["mono-font-family", "mono-font", "font-mono"]),
        font_size: pick_px(&["font-size", "ui-font-size"], 11.0, 22.0),
        mono_font_size: pick_px(&["mono-font-size", "font-mono-size"], 10.0, 24.0),
        font_file: pick_str(&["font-file", "ui-font-file"]),
        mono_font_file: pick_str(&["mono-font-file"]),
    };

    let mut ascii = AsciiThemeConfig::default();
    if let Some(enabled) = pick_bool(&["ascii-enabled", "ascii"]) {
        ascii.enabled = enabled;
    }
    if let Some(raw_pat) = pick_str(&["ascii-pattern", "ascii-style", "ascii-mode"]) {
        if raw_pat.eq_ignore_ascii_case("none") || raw_pat.eq_ignore_ascii_case("off") {
            ascii.enabled = false;
        } else if let Some(pat) = AsciiPattern::parse(&raw_pat) {
            ascii.pattern = pat;
        }
    }
    ascii.chars = pick_raw_str(&["ascii-chars", "ascii-ramp", "ascii-charset"]);
    if let Some(raw_origin) = pick_str(&["ascii-origin", "ascii-anchor", "ascii-position"]) {
        if let Some(origin) = AsciiOrigin::parse(&raw_origin) {
            ascii.origin = origin;
        }
    }
    ascii.opacity = pick_unit(&["ascii-opacity", "ascii-alpha"], 0.0, 1.0);
    ascii.color = pick(&["ascii-color", "ascii-ink"]);
    ascii.font_size = pick_px(&["ascii-size", "ascii-font-size"], 8.0, 28.0);
    if let Some(scale) = pick_float(&["ascii-scale", "ascii-density"], 0.3, 3.0) {
        ascii.scale = scale;
    }
    if let Some(reach) = pick_float(&["ascii-reach", "ascii-fade"], 0.2, 2.0) {
        ascii.reach = reach;
    }
    if let Some(raw_anim) = pick_str(&["ascii-animate", "ascii-animation"]) {
        if let Some(anim) = AsciiAnimate::parse(&raw_anim) {
            ascii.animate = anim;
        }
    }
    if let Some(raw_seed) = pick_str(&["ascii-seed"]) {
        if let Ok(seed) = raw_seed.parse::<u32>() {
            ascii.seed = Some(seed);
        }
    }
    let comment_art = parse_ascii_comment_block(css);
    let var_art = pick_raw_str(&["ascii-art", "ascii-text"]);
    ascii.custom_art = comment_art.or(var_art);
    if let Some(raw_art_mode) = pick_str(&["ascii-art-mode", "ascii-repeat"]) {
        if let Some(mode) = AsciiArtMode::parse(&raw_art_mode) {
            ascii.custom_art_mode = mode;
        }
    }

    let mut layout = LayoutThemeConfig::default();
    layout.radius = pick_px(&["radius", "border-radius"], 0.0, 24.0);
    layout.radius_lg = pick_px(&["radius-lg", "card-radius", "panel-radius"], 0.0, 28.0);
    if let Some(bw) = pick_px(&["border-width", "stroke-width"], 0.0, 3.0) {
        layout.border_width = bw;
    }
    layout.border_opacity = pick_unit(&["border-opacity", "border-alpha"], 0.0, 1.0);
    layout.card_opacity = pick_unit(&["card-opacity", "panel-opacity", "surface-opacity"], 0.0, 1.0);
    layout.sidebar_opacity = pick_unit(&["sidebar-opacity", "sidebar-alpha"], 0.0, 1.0);
    layout.sidebar_width = pick_px(&["sidebar-width"], 200.0, 320.0);
    if let Some(raw_nav) = pick_str(&["nav-style", "sidebar-nav-style"]) {
        if let Some(style) = NavStyle::parse(&raw_nav) {
            layout.nav_style = style;
        }
    }
    if let Some(raw_density) = pick_str(&["density", "ui-density", "spacing"]) {
        if let Some(density) = UiDensity::parse(&raw_density) {
            layout.density = density;
        }
    }
    if let Some(shadow) = pick_bool(&["shadow", "shadows"]) {
        layout.shadow = shadow;
    }

    let mut backdrop = BackdropThemeConfig::default();
    backdrop.gradient_from = pick(&["bg-gradient-from", "gradient-from"]);
    backdrop.gradient_to = pick(&["bg-gradient-to", "gradient-to"]);
    if let Some(angle) = pick_float(&["bg-gradient-angle", "gradient-angle"], 0.0, 360.0) {
        backdrop.gradient_angle = angle;
    }
    if let Some(op) = pick_unit(&["bg-gradient-opacity", "gradient-opacity"], 0.0, 1.0) {
        backdrop.gradient_opacity = op;
    }
    backdrop.image = pick_str(&["bg-image", "background-image", "wallpaper"]);
    if let Some(op) = pick_unit(&["bg-image-opacity", "background-image-opacity"], 0.0, 1.0) {
        backdrop.image_opacity = op;
    }
    if let Some(raw_fit) = pick_str(&["bg-image-fit", "background-size"]) {
        if let Some(fit) = BackdropFit::parse(&raw_fit) {
            backdrop.image_fit = fit;
        }
    }

    let id = sanitize_id(id);
    let name = meta.get("name").cloned().unwrap_or_else(|| title_case_id(&id));
    let author = meta.get("author").cloned().unwrap_or_else(|| "Custom".to_string());
    let version = meta.get("version").cloned().unwrap_or_else(default_version);
    let description = meta.get("description").cloned().unwrap_or_default();

    Ok(CssTheme {
        id,
        name,
        author,
        version,
        description,
        is_light,
        bg,
        sidebar,
        border,
        muted,
        muted_fg,
        fg,
        accent,
        accent_fg,
        danger,
        card,
        titlebar,
        success,
        warning,
        info,
        selection,
        input,
        typography,
        ascii,
        layout,
        backdrop,
        swatches: [bg, sidebar, muted, accent, fg],
    })
}

fn first_font_name(raw: &str) -> String {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut split_at = raw.len();
    for (idx, c) in raw.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == ',' {
            split_at = idx;
            break;
        }
    }
    unquote_css_value(&raw[..split_at])
}

fn parse_css_px(raw: &str) -> Option<f32> {
    let s = unquote_css_value(raw).to_ascii_lowercase();
    if let Some(rem) = s.strip_suffix("rem") {
        let n = rem.trim().parse::<f32>().ok()?;
        return n.is_finite().then_some(n * 16.0);
    }
    let num = s.strip_suffix("px").unwrap_or(&s).trim();
    let n = num.parse::<f32>().ok()?;
    n.is_finite().then_some(n)
}

fn parse_css_unit_or_pct(raw: &str) -> Option<f32> {
    let s = unquote_css_value(raw);
    if let Some(pct) = s.strip_suffix('%') {
        let n = pct.trim().parse::<f32>().ok()?;
        return n.is_finite().then_some(n / 100.0);
    }
    let n = s.trim().parse::<f32>().ok()?;
    if !n.is_finite() {
        return None;
    }
    // Convenience: values > 1.0 (e.g. `80`) are treated as percentages if <= 100.
    if n > 1.0 && n <= 100.0 {
        Some(n / 100.0)
    } else {
        Some(n)
    }
}

fn parse_css_bool(raw: &str) -> Option<bool> {
    match unquote_css_value(raw).to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" | "enabled" => Some(true),
        "false" | "off" | "no" | "0" | "disabled" | "none" => Some(false),
        _ => None,
    }
}

/// Unquotes `"..."` or `'...'` strings (handling `\n`, `\t`, `\"`, `\'`, `\\`) and trims whitespace.
pub(crate) fn unquote_css_value(raw: &str) -> String {
    unquote_css_value_preserve_ws(raw).trim().to_string()
}

/// Unquotes `"..."` or `'...'` strings while preserving interior whitespace (for ASCII ramps/art).
pub(crate) fn unquote_css_value_preserve_ws(raw: &str) -> String {
    let s = raw.trim();
    let quote = match (s.as_bytes().first(), s.as_bytes().last()) {
        (Some(b'"'), Some(b'"')) if s.len() >= 2 => Some('"'),
        (Some(b'\''), Some(b'\'')) if s.len() >= 2 => Some('\''),
        _ => None,
    };
    let Some(_) = quote else {
        return s.to_string();
    };
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Quotes a CSS string value cleanly, escaping backslashes, quotes, and newlines.
pub fn quote_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for c in raw.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn title_case_id(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns slices of every real `/* ... */` CSS comment block (ignoring `/*`
/// inside quoted strings and respecting backslash escapes).
fn iter_css_comments(css: &str) -> Vec<&str> {
    let bytes = css.as_bytes();
    let mut comments = Vec::new();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i + 2;
            let Some(rel_end) = css[start..].find("*/") else {
                break;
            };
            comments.push(&css[start..start + rel_end]);
            i = start + rel_end + 2;
            continue;
        }
        i += 1;
    }
    comments
}

fn is_ascii_comment_marker(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.eq_ignore_ascii_case("@ascii")
        || (trimmed.len() > 6
            && trimmed[..6].eq_ignore_ascii_case("@ascii")
            && trimmed.as_bytes()[6].is_ascii_whitespace())
}

/// Extracts `@key: value` pairs from `/* ... */` block comments (skipping `/* @ascii ... */` art blocks).
pub(crate) fn parse_metadata_comments(css: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for comment in iter_css_comments(css) {
        let first_non_empty = comment.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
        if is_ascii_comment_marker(first_non_empty) {
            continue;
        }
        for line in comment.lines() {
            let trimmed = line.trim().trim_start_matches('*').trim();
            if let Some(after_at) = trimmed.strip_prefix('@') {
                if let Some((k, v)) = after_at.split_once(':') {
                    let key = k.trim().to_ascii_lowercase();
                    let val = v.trim().to_string();
                    if !key.is_empty() && !val.is_empty() {
                        map.entry(key).or_insert(val);
                    }
                }
            }
        }
    }
    map
}

/// Extracts raw multi-line custom ASCII art from a `/* @ascii ... */` comment block.
/// Leading spaces on each art line are preserved so alignment stays intact.
pub(crate) fn parse_ascii_comment_block(css: &str) -> Option<String> {
    for comment in iter_css_comments(css) {
        let mut lines = comment.lines();
        let marker = lines.find(|l| !l.trim().is_empty())?;
        if is_ascii_comment_marker(marker) {
            let body: Vec<&str> = lines.collect();
            let first_non_blank = body.iter().position(|l| !l.trim().is_empty());
            let last_non_blank = body.iter().rposition(|l| !l.trim().is_empty());
            if let (Some(start), Some(end)) = (first_non_blank, last_non_blank) {
                return Some(body[start..=end].join("\n"));
            }
        }
    }
    None
}

/// Strips `/* ... */` comments (outside quoted strings) and extracts `--name: value;` declarations.
/// Quote-aware so tokens like `--ascii-chars: " .:;+=#";` don't split on interior `;` or `{`/`}`.
pub(crate) fn parse_css_variables(css: &str) -> HashMap<String, String> {
    let mut stripped = String::with_capacity(css.len());
    let chars: Vec<char> = css.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            stripped.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() {
            stripped.push(c);
            stripped.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        }
        stripped.push(c);
        i += 1;
    }

    let mut segments = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut schars = stripped.chars();
    while let Some(c) = schars.next() {
        if let Some(q) = quote {
            current.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if c == '\\' {
            current.push(c);
            if let Some(next) = schars.next() {
                current.push(next);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            current.push(c);
        } else if matches!(c, ';' | '{' | '}') {
            if !current.trim().is_empty() {
                segments.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        } else {
            current.push(c);
        }
    }
    if !current.trim().is_empty() {
        segments.push(current);
    }

    let mut vars = HashMap::new();
    for segment in segments {
        let trimmed = segment.trim();
        let Some(after_dashes) = trimmed.strip_prefix("--") else {
            continue;
        };
        let Some((name, val)) = after_dashes.split_once(':') else {
            continue;
        };
        let key = name.trim().to_ascii_lowercase();
        let key = key.strip_prefix("om-").unwrap_or(&key).to_string();
        let value = val.trim().trim_end_matches("!important").trim().to_string();
        if !key.is_empty() && !value.is_empty() {
            vars.insert(key, value);
        }
    }
    vars
}

/// Converts an [`Hsla`] color to a lowercase `#rrggbb` hex string.
pub fn hsla_to_hex(color: Hsla) -> String {
    let rgba: gpui_kit::Rgba = color.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Converts an [`Hsla`] color to `#rrggbb` when opaque or `#rrggbbaa` when translucent.
pub fn hsla_to_css_hex(color: Hsla) -> String {
    let rgba: gpui_kit::Rgba = color.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (rgba.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// Builds a clean, formatted `.css` theme file from structured studio fields.
pub fn build_theme_css(
    name: &str,
    author: &str,
    version: &str,
    description: &str,
    is_light: bool,
    tokens: &[(&str, &str)],
) -> String {
    build_theme_css_with_ascii(name, author, version, description, is_light, tokens, None)
}

/// Builds a formatted `.css` theme file with an optional raw `/* @ascii ... */` art block.
pub fn build_theme_css_with_ascii(
    name: &str,
    author: &str,
    version: &str,
    description: &str,
    is_light: bool,
    tokens: &[(&str, &str)],
    ascii_art_block: Option<&str>,
) -> String {
    let mode = if is_light { "light" } else { "dark" };
    let mut out = format!(
        "/* @name: {}\n * @author: {}\n * @version: {}\n * @description: {}\n * @mode: {}\n */\n:root {{\n",
        name.trim(),
        author.trim(),
        version.trim(),
        description.trim(),
        mode
    );
    for (k, v) in tokens {
        let val = v.trim();
        if !val.is_empty() {
            out.push_str(&format!("  --{k}: {val};\n"));
        }
    }
    let inline_art = ascii_art_block
        .filter(|art| !art.trim().is_empty() && art.contains("*/"));
    if let Some(art) = inline_art {
        out.push_str(&format!("  --ascii-art: {};\n", quote_css_string(art)));
    }
    out.push_str("}\n");
    if let Some(art) = ascii_art_block {
        if !art.trim().is_empty() && inline_art.is_none() {
            out.push_str("\n/* @ascii\n");
            out.push_str(art);
            if !art.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("*/\n");
        }
    }
    out
}

/// Parses `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`, `rgba(...)`, `hsl(...)`, `hsla(...)`.
pub fn parse_css_color(raw: &str) -> Option<Hsla> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        let (r, g, b, a) = match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                (r, g, b, 1.0_f32)
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                (r, g, b, 1.0_f32)
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
                (r, g, b, a)
            }
            _ => return None,
        };
        let mut color = rgb_to_hsla((r, g, b));
        color.a = a.clamp(0.0, 1.0);
        return Some(color);
    }

    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|v| v.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', '/']).flat_map(|p| p.split_whitespace()).filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
        let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
        let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
        let a = parts
            .get(3)
            .and_then(|v| parse_alpha(v))
            .unwrap_or(1.0);
        let mut color = rgb_to_hsla((r, g, b));
        color.a = a;
        return Some(color);
    }

    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|v| v.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', '/']).flat_map(|p| p.split_whitespace()).filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?.rem_euclid(360.0) / 360.0;
        let s = parts[1].trim_end_matches('%').parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
        let l = parts[2].trim_end_matches('%').parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
        let a = parts
            .get(3)
            .and_then(|v| parse_alpha(v))
            .unwrap_or(1.0);
        return Some(Hsla { h, s, l, a });
    }

    None
}

fn parse_alpha(raw: &str) -> Option<f32> {
    if let Some(pct) = raw.strip_suffix('%') {
        Some((pct.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    } else {
        Some(raw.parse::<f32>().ok()?.clamp(0.0, 1.0))
    }
}

/// Lists all valid `.css` themes installed in `<config_dir>/openmouse/themes/`.
pub fn list_installed_themes() -> Vec<InstalledTheme> {
    let Some(dir) = themes_dir() else {
        return Vec::new();
    };
    list_installed_themes_in(&dir)
}

fn list_installed_themes_in(dir: &Path) -> Vec<InstalledTheme> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("css")) {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let Ok(css) = std::fs::read_to_string(&path) else { continue };
            if let Ok(theme) = parse_css_theme(stem, &css) {
                found.push(InstalledTheme { theme, path });
            }
        }
    }
    found.sort_by(|a, b| a.theme.name.to_lowercase().cmp(&b.theme.name.to_lowercase()));
    found
}

/// Loads one installed theme by its sanitized id.
pub fn load_installed_theme(id: &str) -> Option<CssTheme> {
    let dir = themes_dir()?;
    let path = dir.join(format!("{}.css", sanitize_id(id)));
    let css = std::fs::read_to_string(&path).ok()?;
    parse_css_theme(id, &css).ok()
}

/// Validates and saves a `.css` theme into `<config_dir>/openmouse/themes/<id>.css`.
pub fn install_theme_css(id: &str, css: &str) -> Result<InstalledTheme, String> {
    let dir = themes_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    install_theme_css_in(&dir, id, css)
}

fn install_theme_css_in(dir: &Path, id: &str, css: &str) -> Result<InstalledTheme, String> {
    let theme = parse_css_theme(id, css)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create themes folder: {e}"))?;
    let path = dir.join(format!("{}.css", theme.id));
    std::fs::write(&path, css).map_err(|e| format!("Could not write theme file: {e}"))?;
    Ok(InstalledTheme { theme, path })
}

/// Removes an installed theme file from `<config_dir>/openmouse/themes/`.
pub fn remove_theme(id: &str) -> Result<(), String> {
    let dir = themes_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    let path = dir.join(format!("{}.css", sanitize_id(id)));
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove theme: {e}")),
    }
}

/// Ensures the local `themes/` folder exists and opens it in the OS file manager.
pub fn open_themes_folder() {
    let Some(dir) = themes_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(&dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
}

/// Writes a ready-to-edit starter `.css` template into `<config_dir>/openmouse/themes/`
/// (picking a unique filename like `my-theme.css`, `my-theme-2.css`, etc.) and opens
/// the folder so the user can edit, Refresh, and Upload directly from the app.
pub fn create_theme_template() -> Result<InstalledTheme, String> {
    let dir = themes_dir().ok_or_else(|| "Could not locate config directory.".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create themes folder: {e}"))?;
    let mut id = "my-theme".to_string();
    for n in 2..=99 {
        if !dir.join(format!("{id}.css")).exists() {
            break;
        }
        id = format!("my-theme-{n}");
    }
    let template = format!(
        "/* @name: My Custom Theme\n\
         * @author: Community\n\
         * @version: 1.0.0\n\
         * @description: Custom CSS theme for OpenMouse Desktop.\n\
         * @mode: dark\n\
         */\n\
         :root {{\n\
           --bg: #111318;\n\
           --sidebar: #0c0e12;\n\
           --border: #2a2f3a;\n\
           --muted: #1b1f27;\n\
           --muted-fg: #94a3b8;\n\
           --fg: #f1f5f9;\n\
           --accent: #38bdf8;\n\
           --accent-fg: #082f49;\n\
           --danger: #f43f5e;\n\
         }}\n"
    );
    let installed = install_theme_css_in(&dir, &id, &template)?;
    open_themes_folder();
    Ok(installed)
}

/// Required token groups for a complete theme (each entry: `(display_name, accepted_css_vars)`).
const REQUIRED_TOKENS: [(&str, &[&str]); 8] = [
    ("--bg", &["bg", "background", "ink"]),
    ("--sidebar", &["sidebar", "titlebar", "title-bar"]),
    ("--muted", &["muted", "surface", "card"]),
    ("--border", &["border", "line"]),
    ("--fg", &["fg", "foreground", "text"]),
    ("--muted-fg", &["muted-fg", "muted-foreground", "faint", "subtext"]),
    ("--accent", &["accent", "primary"]),
    ("--danger", &["danger", "error", "red"]),
];

/// Validates that a CSS theme has all required metadata (`@name`, `@author`,
/// `@description`) and all 8 required color tokens with valid CSS colors.
/// Returns a list of missing/invalid field names (empty when complete).
pub fn missing_theme_fields(css: &str) -> Vec<String> {
    let meta = parse_metadata_comments(css);
    let vars = parse_css_variables(css);
    let mut missing = Vec::new();
    if meta.get("name").is_none_or(|v| v.trim().is_empty()) {
        missing.push("Name".to_string());
    }
    if meta.get("author").is_none_or(|v| v.trim().is_empty()) {
        missing.push("Author".to_string());
    }
    if meta.get("description").is_none_or(|v| v.trim().is_empty()) {
        missing.push("Description".to_string());
    }
    for &(label, keys) in &REQUIRED_TOKENS {
        let valid = keys
            .iter()
            .any(|k| vars.get(*k).is_some_and(|val| parse_css_color(val).is_some()));
        if !valid {
            missing.push(label.to_string());
        }
    }
    missing
}

/// Runs the local loopback Discord OAuth2 sign-in flow (blocking; call off the
/// UI thread). Opens the user's browser to the Marketplace Worker's Discord
/// OAuth endpoint and waits up to 2 minutes for the localhost callback.
pub fn sign_in_with_discord() -> Result<MarketplaceSession, String> {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not start local login listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let _ = listener.set_nonblocking(true);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let nonce = format!("{:x}{:x}", std::process::id(), nanos);

    let base = std::env::var("OPENMOUSE_MARKETPLACE_AUTH_URL")
        .unwrap_or_else(|_| DEFAULT_AUTH_START_URL.to_string());
    let start_url = format!("{base}?port={port}&nonce={nonce}");
    open_browser_url(&start_url);

    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("");
                let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
                let mut token = None;
                let mut user = None;
                let mut uid = None;
                let mut got_nonce = None;
                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        let decoded = url_decode(v);
                        match k {
                            "token" => token = Some(decoded),
                            "user" => user = Some(decoded),
                            "uid" => uid = Some(decoded),
                            "nonce" => got_nonce = Some(decoded),
                            _ => {}
                        }
                    }
                }
                if got_nonce.as_deref() != Some(nonce.as_str()) {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                let ok_html = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
                    <!doctype html><html><body style=\"font-family:system-ui;background:#0d0d0f;color:#f7f7f7;display:grid;place-items:center;height:100vh;margin:0\">\
                    <div style=\"text-align:center\"><h2>Signed in to OpenMouse Desktop</h2><p style=\"color:#9aa0a6\">You can close this tab and return to the app.</p></div></body></html>";
                let _ = stream.write_all(ok_html.as_bytes());
                let _ = stream.flush();

                if let (Some(token), Some(username), Some(user_id)) = (token, user, uid) {
                    if !token.is_empty() && !username.is_empty() {
                        return Ok(MarketplaceSession { user_id, username, token });
                    }
                }
                return Err("Discord login did not return a valid session.".to_string());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(format!("Login listener failed: {e}")),
        }
    }
    Err("Discord sign-in timed out. Please try again.".to_string())
}

fn open_browser_url(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                    if let Ok(byte) = u8::from_str_radix(hex, 16) {
                        out.push(byte);
                        i += 3;
                        continue;
                    }
                }
                out.push(b'%');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Uploads a local installed `.css` theme directly to the Marketplace Worker.
/// Requires a signed-in Discord [`MarketplaceSession`]. Returns `"published"` or `"pending"`.
pub fn submit_theme(installed: &InstalledTheme, session_token: &str) -> Result<String, String> {
    if session_token.trim().is_empty() {
        return Err("Sign in with Discord first to publish themes.".to_string());
    }
    let css = std::fs::read_to_string(&installed.path)
        .map_err(|e| format!("Could not read theme file: {e}"))?;
    let missing = missing_theme_fields(&css);
    if !missing.is_empty() {
        return Err(format!(
            "Theme is incomplete - missing or invalid: {}",
            missing.join(", ")
        ));
    }
    let payload = serde_json::json!({
        "id": installed.theme.id,
        "name": installed.theme.name,
        "author": installed.theme.author,
        "version": installed.theme.version,
        "description": installed.theme.description,
        "mode": if installed.theme.is_light { "light" } else { "dark" },
        "css": css,
    });
    let body = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let url = std::env::var("OPENMOUSE_MARKETPLACE_API")
        .unwrap_or_else(|_| DEFAULT_SUBMIT_URL.to_string());
    let curl_quote = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    let config = format!(
        "header = {}\ndata-binary = {}\n",
        curl_quote(&format!("Authorization: Bearer {session_token}")),
        curl_quote(&body)
    );

    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .args([
            "-sS",
            "--max-time",
            "15",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-K",
            "-",
            "-w",
            "\n%{http_code}",
            &url,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(config.as_bytes());
            }
            child.wait_with_output()
        })
        .map_err(|e| format!("Upload failed: {e}"))?;

    let text = String::from_utf8_lossy(&output.stdout);
    let (resp_body, status_line) = text.rsplit_once('\n').unwrap_or((&text, "0"));
    let status: u16 = status_line.trim().parse().unwrap_or(0);
    let parsed: serde_json::Value = serde_json::from_str(resp_body).unwrap_or_default();

    if (200..300).contains(&status) {
        let state = parsed
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("published")
            .to_string();
        return Ok(state);
    }
    if let Some(err) = parsed.get("error").and_then(|v| v.as_str()) {
        return Err(err.to_string());
    }
    Err(format!("Marketplace upload failed (HTTP {status})."))
}

/// Downloads a remote `.css` theme (blocking; call off the UI thread) or returns
/// the inline starter CSS when present.
pub fn fetch_theme_css(entry: &MarketplaceTheme) -> Result<String, String> {
    if let Some(inline) = &entry.css {
        return Ok(inline.clone());
    }
    let url = entry
        .css_url
        .as_deref()
        .ok_or_else(|| "Theme has no download URL.".to_string())?;
    curl_get(url, MAX_THEME_BYTES)
}

/// Loads the Marketplace catalog: tries the remote index (`OPENMOUSE_MARKETPLACE_URL`
/// or [`DEFAULT_CATALOG_URL`]) and merges with the built-in starter catalog so the
/// Marketplace always works offline and out-of-the-box.
pub fn fetch_catalog() -> MarketplaceCatalog {
    let mut catalog = bundled_catalog();
    let url = std::env::var("OPENMOUSE_MARKETPLACE_URL").unwrap_or_else(|_| DEFAULT_CATALOG_URL.to_string());
    if let Ok(body) = curl_get(&url, MAX_CATALOG_BYTES) {
        if let Ok(remote) = serde_json::from_str::<MarketplaceCatalog>(&body) {
            // Remote entries win on matching id; append any new community themes.
            for mut item in remote.themes {
                item.id = sanitize_id(&item.id);
                if let Some(existing) = catalog.themes.iter_mut().find(|t| t.id == item.id) {
                    *existing = item;
                } else {
                    catalog.themes.push(item);
                }
            }
            for mut item in remote.plugins {
                item.id = sanitize_id(&item.id);
                if item.id == crate::plugins::PLUGIN_ID_OBS
                    || item.id == crate::plugins::PLUGIN_ID_DISCORD
                {
                    continue;
                }
                item.builtin = false;
                if let Some(existing) = catalog.plugins.iter_mut().find(|p| p.id == item.id) {
                    *existing = item;
                } else {
                    catalog.plugins.push(item);
                }
            }
        }
    }
    catalog
}

fn curl_get(url: &str, max_bytes: usize) -> Result<String, String> {
    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd
        .args(["-fsSL", "--max-time", "10", "--max-filesize", &max_bytes.to_string(), url])
        .output()
        .map_err(|e| format!("Network request failed: {e}"))?;
    if !output.status.success() {
        return Err(format!("Server returned status {}", output.status));
    }
    if output.stdout.len() > max_bytes {
        return Err(format!("Downloaded file exceeded {} KB limit.", max_bytes / 1024));
    }
    String::from_utf8(output.stdout).map_err(|_| "Downloaded file is not valid UTF-8.".to_string())
}

/// Built-in starter catalog so the Marketplace works immediately and offline.
pub fn bundled_catalog() -> MarketplaceCatalog {
    MarketplaceCatalog {
        version: 1,
        themes: vec![
            MarketplaceTheme {
                id: "catppuccin-mocha".into(),
                name: "Catppuccin Mocha".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Soothing pastel dark theme with lavender accents.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#1e1e2e".into(), "#181825".into(), "#313244".into(), "#cba6f7".into(), "#cdd6f4".into()],
                css_url: None,
                css: Some(STARTER_CATPPUCCIN_MOCHA.into()),
            },
            MarketplaceTheme {
                id: "dracula".into(),
                name: "Dracula".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Classic dark violet surfaces with vivid purple accents.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#282a36".into(), "#21222c".into(), "#44475a".into(), "#bd93f9".into(), "#f8f8f2".into()],
                css_url: None,
                css: Some(STARTER_DRACULA.into()),
            },
            MarketplaceTheme {
                id: "tokyo-night".into(),
                name: "Tokyo Night".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Deep midnight indigo with crisp electric blue highlights.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#1a1b26".into(), "#16161e".into(), "#292e42".into(), "#7aa2f7".into(), "#c0caf5".into()],
                css_url: None,
                css: Some(STARTER_TOKYO_NIGHT.into()),
            },
            MarketplaceTheme {
                id: "nord".into(),
                name: "Nord".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Arctic bluish-grey palette with frost cyan accents.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#2e3440".into(), "#272c36".into(), "#3b4252".into(), "#88c0d0".into(), "#eceff4".into()],
                css_url: None,
                css: Some(STARTER_NORD.into()),
            },
            MarketplaceTheme {
                id: "rose-pine".into(),
                name: "Rosé Pine".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Warm Soho vibes with muted rose gold and deep plum.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#191724".into(), "#1f1d2e".into(), "#26233a".into(), "#ebbcba".into(), "#e0def4".into()],
                css_url: None,
                css: Some(STARTER_ROSE_PINE.into()),
            },
            MarketplaceTheme {
                id: "terminal-matrix".into(),
                name: "Terminal Matrix".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Razor-sharp brutalist terminal with phosphor green rain and crisp borders.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#060a07".into(), "#09100b".into(), "#101c13".into(), "#22ff66".into(), "#d8ffe3".into()],
                css_url: None,
                css: Some(STARTER_TERMINAL_MATRIX.into()),
            },
            MarketplaceTheme {
                id: "synthwave-grid".into(),
                name: "Synthwave".into(),
                author: "OpenMouse".into(),
                version: "1.0.0".into(),
                description: "Neon magenta and cyan wash with block-shaded interference waves.".into(),
                mode: "dark".into(),
                verified: true,
                swatches: vec!["#120c1f".into(), "#18102b".into(), "#23173d".into(), "#ff4fd8".into(), "#f3e8ff".into()],
                css_url: None,
                css: Some(STARTER_SYNTHWAVE.into()),
            },
        ],
        plugins: vec![
            MarketplacePlugin {
                id: crate::plugins::PLUGIN_ID_OBS.into(),
                name: "OBS Overlay".into(),
                author: "OpenMouse".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                description: "Show the mouse you're using on stream, with its DPI, polling rate and battery.".into(),
                verified: true,
                builtin: true,
                icon: "obs".into(),
                permissions: vec![
                    crate::plugins::PluginPermission::DeviceRead,
                    crate::plugins::PluginPermission::LocalHttp,
                ],
                homepage: Some("https://openmouse.app".into()),
                bundle_url: None,
                bundle: None,
            },
            MarketplacePlugin {
                id: crate::plugins::PLUGIN_ID_DISCORD.into(),
                name: "Discord Rich Presence".into(),
                author: "OpenMouse".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                description: "Show your mouse and current game in your Discord status.".into(),
                verified: true,
                builtin: true,
                icon: "discord".into(),
                permissions: vec![
                    crate::plugins::PluginPermission::DeviceRead,
                    crate::plugins::PluginPermission::GameRead,
                    crate::plugins::PluginPermission::DiscordIpc,
                ],
                homepage: Some("https://openmouse.app".into()),
                bundle_url: None,
                bundle: None,
            },
        ],
    }
}

const STARTER_CATPPUCCIN_MOCHA: &str = r#"/* @name: Catppuccin Mocha
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Soothing pastel dark theme with lavender accents.
 * @mode: dark
 */
:root {
  --bg: #1e1e2e;
  --sidebar: #181825;
  --border: #45475a;
  --muted: #313244;
  --muted-fg: #a6adc8;
  --fg: #cdd6f4;
  --accent: #cba6f7;
  --accent-fg: #11111b;
  --danger: #f38ba8;
}
"#;

const STARTER_DRACULA: &str = r#"/* @name: Dracula
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Classic dark violet surfaces with vivid purple accents.
 * @mode: dark
 */
:root {
  --bg: #282a36;
  --sidebar: #21222c;
  --border: #44475a;
  --muted: #343746;
  --muted-fg: #6272a4;
  --fg: #f8f8f2;
  --accent: #bd93f9;
  --accent-fg: #191a21;
  --danger: #ff5555;
}
"#;

const STARTER_TOKYO_NIGHT: &str = r#"/* @name: Tokyo Night
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Deep midnight indigo with crisp electric blue highlights.
 * @mode: dark
 */
:root {
  --bg: #1a1b26;
  --sidebar: #16161e;
  --border: #3b4261;
  --muted: #292e42;
  --muted-fg: #787c99;
  --fg: #c0caf5;
  --accent: #7aa2f7;
  --accent-fg: #15161e;
  --danger: #f7768e;
}
"#;

const STARTER_NORD: &str = r#"/* @name: Nord
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Arctic bluish-grey palette with frost cyan accents.
 * @mode: dark
 */
:root {
  --bg: #2e3440;
  --sidebar: #272c36;
  --border: #4c566a;
  --muted: #3b4252;
  --muted-fg: #9aa7bc;
  --fg: #eceff4;
  --accent: #88c0d0;
  --accent-fg: #242933;
  --danger: #bf616a;
}
"#;

const STARTER_ROSE_PINE: &str = r#"/* @name: Rosé Pine
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Warm Soho vibes with muted rose gold and deep plum.
 * @mode: dark
 */
:root {
  --bg: #191724;
  --sidebar: #1f1d2e;
  --border: #403d52;
  --muted: #26233a;
  --muted-fg: #908caa;
  --fg: #e0def4;
  --accent: #ebbcba;
  --accent-fg: #191724;
  --danger: #eb6f92;
}
"#;

const STARTER_TERMINAL_MATRIX: &str = r#"/* @name: Terminal Matrix
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Razor-sharp brutalist terminal with phosphor green rain and crisp borders.
 * @mode: dark
 */
:root {
  --bg: #060a07;
  --sidebar: #09100b;
  --card: #0c160f;
  --border: #1e4228;
  --muted: #101c13;
  --muted-fg: #6ba87c;
  --fg: #d8ffe3;
  --accent: #22ff66;
  --accent-fg: #041208;
  --danger: #ff4757;
  --success: #22ff66;
  --warning: #ffd43b;
  --info: #38d9a9;
  --ascii-pattern: matrix;
  --ascii-chars: " 01.:+*#@";
  --ascii-origin: full;
  --ascii-opacity: 0.14;
  --radius: 0px;
  --radius-lg: 2px;
  --border-width: 1px;
  --border-opacity: 0.85;
  --card-opacity: 0.88;
  --nav-style: outline;
  --density: compact;
  --shadow: false;
}
"#;

const STARTER_SYNTHWAVE: &str = r#"/* @name: Synthwave
 * @author: OpenMouse
 * @version: 1.0.0
 * @description: Neon magenta and cyan wash with block-shaded interference waves.
 * @mode: dark
 */
:root {
  --bg: #120c1f;
  --sidebar: #18102b;
  --card: #1e1436;
  --border: #3c2963;
  --muted: #23173d;
  --muted-fg: #a48ec9;
  --fg: #f3e8ff;
  --accent: #ff4fd8;
  --accent-fg: #1a0616;
  --danger: #ff477e;
  --success: #38f2c2;
  --warning: #ffbe3b;
  --info: #38d9ff;
  --ascii-pattern: waves;
  --ascii-chars: " ░▒▓█";
  --ascii-origin: bottom-right;
  --ascii-opacity: 0.13;
  --ascii-color: #38d9ff;
  --radius: 12px;
  --card-opacity: 0.78;
  --nav-style: pill;
  --bg-gradient-from: #ff4fd8;
  --bg-gradient-to: #38d9ff;
  --bg-gradient-angle: 135;
  --bg-gradient-opacity: 0.14;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata_and_css_colors() {
        let theme = parse_css_theme("catppuccin-mocha", STARTER_CATPPUCCIN_MOCHA).unwrap();
        assert_eq!(theme.id, "catppuccin-mocha");
        assert_eq!(theme.name, "Catppuccin Mocha");
        assert_eq!(theme.author, "OpenMouse");
        assert_eq!(theme.version, "1.0.0");
        assert!(!theme.is_light);
        assert!(theme.danger.is_some());
    }

    #[test]
    fn parses_hex_rgb_and_hsl_formats() {
        assert!(parse_css_color("#fff").is_some());
        assert!(parse_css_color("#5dde89").is_some());
        assert!(parse_css_color("#5dde8980").is_some_and(|c| (c.a - 0.5).abs() < 0.02));
        assert!(parse_css_color("rgb(93, 222, 137)").is_some());
        assert!(parse_css_color("rgba(93, 222, 137, 0.5)").is_some_and(|c| (c.a - 0.5).abs() < 0.01));
        assert!(parse_css_color("hsl(140, 66%, 62%)").is_some());
        assert!(parse_css_color("not-a-color").is_none());
    }

    #[test]
    fn bundled_starter_themes_all_parse() {
        let catalog = bundled_catalog();
        assert!(catalog.themes.len() >= 5);
        for item in &catalog.themes {
            let css = item.css.as_deref().expect("starter theme has inline css");
            let parsed = parse_css_theme(&item.id, css).expect("starter css parses");
            assert_eq!(parsed.name, item.name);
        }
    }

    #[test]
    fn validates_complete_vs_incomplete_themes() {
        assert!(missing_theme_fields(STARTER_CATPPUCCIN_MOCHA).is_empty());
        let incomplete = "/* @name: Partial */\n:root { --bg: #000; --accent: not-a-color; }";
        let missing = missing_theme_fields(incomplete);
        assert!(missing.contains(&"Author".to_string()));
        assert!(missing.contains(&"Description".to_string()));
        assert!(missing.contains(&"--accent".to_string()));
        assert!(missing.contains(&"--danger".to_string()));
    }

    #[test]
    fn install_and_list_round_trip() {
        let dir = std::env::temp_dir().join(format!("openmouse-themes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let installed = install_theme_css_in(&dir, "dracula", STARTER_DRACULA).unwrap();
        assert!(installed.path.is_file());
        let listed = list_installed_themes_in(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].theme.id, "dracula");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_extended_typography_ascii_layout_and_backdrop_tokens() {
        let css = r#"/* @name: Cyber Grid
 * @author: Tester
 * @version: 2.0.0
 * @description: Full token coverage test.
 * @mode: dark
 */
:root {
  --bg: #0b0d12;
  --sidebar: #090b10;
  --card: #121620;
  --titlebar: #07090d;
  --border: #283044;
  --muted: #181d2b;
  --muted-fg: #8c96b0;
  --fg: #edf2ff;
  --accent: #00f5d4;
  --danger: #ff3366;
  --success: #22c55e;
  --warning: #f59e0b;
  --info: #38bdf8;
  --font-family: "Space Grotesk", sans-serif;
  --mono-font-family: "JetBrains Mono";
  --font-size: 15px;
  --mono-font-size: 12px;
  --ascii-enabled: true;
  --ascii-pattern: custom;
  --ascii-chars: " .:;+=xX$&";
  --ascii-origin: center;
  --ascii-opacity: 0.18;
  --ascii-color: #ff00aa;
  --ascii-size: 14px;
  --ascii-scale: 1.4;
  --ascii-reach: 1.2;
  --ascii-animate: none;
  --ascii-seed: 42;
  --ascii-art-mode: tile;
  --radius: 4px;
  --radius-lg: 8px;
  --border-width: 2px;
  --border-opacity: 0.9;
  --card-opacity: 0.75;
  --sidebar-opacity: 0.5;
  --sidebar-width: 240px;
  --nav-style: solid;
  --density: compact;
  --shadow: false;
  --bg-gradient-from: #00f5d4;
  --bg-gradient-to: #ff00aa;
  --bg-gradient-angle: 90;
  --bg-gradient-opacity: 0.2;
}
/* @ascii
  /\_/\
 ( o.o )
  > ^ <
*/
"#;
        assert!(missing_theme_fields(css).is_empty());
        let theme = parse_css_theme("cyber-grid", css).unwrap();
        assert!(theme.card.is_some());
        assert!(theme.titlebar.is_some());
        assert!(theme.success.is_some());
        assert!(theme.warning.is_some());
        assert!(theme.info.is_some());
        assert_eq!(theme.typography.font_family.as_deref(), Some("Space Grotesk"));
        assert_eq!(theme.typography.mono_font_family.as_deref(), Some("JetBrains Mono"));
        assert_eq!(theme.typography.font_size, Some(15.0));
        assert_eq!(theme.typography.mono_font_size, Some(12.0));
        assert!(theme.ascii.enabled);
        assert_eq!(theme.ascii.pattern, AsciiPattern::Custom);
        assert_eq!(theme.ascii.chars.as_deref(), Some(" .:;+=xX$&"));
        assert_eq!(theme.ascii.origin, AsciiOrigin::Center);
        assert_eq!(theme.ascii.opacity, Some(0.18));
        assert!(theme.ascii.color.is_some());
        assert_eq!(theme.ascii.font_size, Some(14.0));
        assert_eq!(theme.ascii.animate, AsciiAnimate::None);
        assert_eq!(theme.ascii.seed, Some(42));
        assert_eq!(theme.ascii.custom_art_mode, AsciiArtMode::Tile);
        assert!(theme.ascii.custom_art.as_deref().is_some_and(|a| a.contains("( o.o )")));
        assert_eq!(theme.layout.radius, Some(4.0));
        assert_eq!(theme.layout.radius_lg, Some(8.0));
        assert_eq!(theme.layout.border_width, 2.0);
        assert_eq!(theme.layout.sidebar_width, Some(240.0));
        assert_eq!(theme.layout.nav_style, NavStyle::Solid);
        assert_eq!(theme.layout.density, UiDensity::Compact);
        assert!(!theme.layout.shadow);
        assert!(theme.backdrop.gradient_from.is_some());
        assert!(theme.backdrop.gradient_to.is_some());
        assert_eq!(theme.backdrop.gradient_angle, 90.0);
    }
}
