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
//!   --bg: #1e1e2e;
//!   --sidebar: #181825;
//!   --border: #45475a;
//!   --muted: #313244;
//!   --muted-fg: #a6adc8;
//!   --fg: #cdd6f4;
//!   --accent: #cba6f7;
//!   --accent-fg: #11111b;
//!   --danger: #f38ba8;
//! }
//! ```
//!
//! Pure data tokens only - no arbitrary selectors or executable code.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::Hsla;
use serde::{Deserialize, Serialize};

use crate::theme::{best_contrast_ink, rgb_to_hsla};

/// Default remote Marketplace index (can be overridden via `OPENMOUSE_MARKETPLACE_URL`).
pub const DEFAULT_CATALOG_URL: &str = "https://marketplace.openmouse.app/index.json";

/// Default Marketplace submission endpoint (can be overridden via `OPENMOUSE_MARKETPLACE_API`).
pub const DEFAULT_SUBMIT_URL: &str = "https://marketplace.openmouse.app/api/themes/submit";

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

/// Reserved for future community plugins in the same Marketplace catalog.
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

    // If `--sidebar` wasn't explicitly set and `--bg` wasn't either, keep `def_sidebar`.
    let sidebar = if pick(&["sidebar", "titlebar", "title-bar"]).is_none()
        && pick(&["bg", "background", "ink"]).is_none()
    {
        def_sidebar
    } else {
        sidebar
    };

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
        swatches: [bg, sidebar, muted, accent, fg],
    })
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

/// Extracts `@key: value` pairs from `/* ... */` block comments.
pub(crate) fn parse_metadata_comments(css: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("*/") else { break };
        let comment = &rest[..end];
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
        rest = &rest[end + 2..];
    }
    map
}

/// Strips `/* ... */` comments and extracts `--name: value;` declarations.
pub(crate) fn parse_css_variables(css: &str) -> HashMap<String, String> {
    let mut stripped = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        stripped.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        match rest.find("*/") {
            Some(end) => rest = &rest[end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    stripped.push_str(rest);

    let mut vars = HashMap::new();
    for segment in stripped.split([';', '{', '}']) {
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

/// Builds a clean, formatted `.css` theme file from structured studio fields.
pub fn build_theme_css(
    name: &str,
    author: &str,
    version: &str,
    description: &str,
    is_light: bool,
    tokens: &[(&str, &str)],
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
    out.push_str("}\n");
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
            catalog.plugins = remote.plugins;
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
        ],
        plugins: Vec::new(),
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
}
