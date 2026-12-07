use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    /// v1 wrote `window_opacity` as f32 percent; accept it (see de_u8_lenient).
    #[serde(default = "default_opacity", alias = "window_opacity", deserialize_with = "de_u8_lenient")]
    pub opacity: u8,
    #[serde(default = "default_blur", alias = "panel_blur", deserialize_with = "de_u8_lenient")]
    pub blur: u8,
    #[serde(default = "default_20")]
    pub low_battery_threshold: u8,
    #[serde(default, alias = "launch_on_startup")]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub always_alert_conflicts: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marketplace_session: Option<String>,
    /// Last-used device key (persisted on Select; preferred on startup/reconnect).
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "last_device")]
    pub last_device_id: Option<String>,
    #[serde(default = "default_true")]
    pub sync_omarchy_theme: bool,
    /// Theme source override: `Some(true)` forces dark, `Some(false)` forces light,
    /// `None` follows the system. Only consulted when no Omarchy seed is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_force_dark: Option<bool>,
    /// Text rasterisation mode (`windfoil` / `windfoil-chromium` / `windfoil-rgb`),
    /// applied at launch and live via `Tx::set_font_smoothing`.
    #[serde(default = "default_font_smoothing")]
    pub font_smoothing: String,
    #[serde(default = "default_true")]
    pub compact_density: bool,
    #[serde(default, alias = "instant_apply")]
    pub apply_instantly: bool,
    #[serde(default = "default_true")]
    pub focus_switching: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default = "default_true")]
    pub battery_saver_polling: bool,
    #[serde(default = "default_25")]
    pub battery_saver_threshold: u8,
    /// Manual theme preset from Doc 10 ("default", "emerald", "matt", "violet",
    /// "ice", "ember", "mono", "oled", "miku", "catppuccin-mocha",
    /// "catppuccin-macchiato", "catppuccin-frappe", "nier", "light").
    #[serde(default = "default_theme_preset", alias = "theme")]
    pub theme_preset: String,
    /// UI locale code from Doc 10 (en, pt, es, fr, de, zh, ja, ko, ru, vi, ar, tr).
    #[serde(default = "default_locale")]
    pub locale: String,
    /// Optional subtle UI feedback sound toggle (Doc 10 Behaviour).
    #[serde(default)]
    pub sound_effects: bool,
    /// Expand advanced brand editors by default (Doc 05/10 Behaviour).
    #[serde(default)]
    pub expand_advanced_editors: bool,
    /// Show experimental hardware controls such as EGG 8K raw divider (Doc 05/10).
    #[serde(default)]
    pub show_experimental: bool,
    /// Persisted sidebar collapse state (Doc 00 `openmouse-sidebar-collapsed-v1`).
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// Last seen What's New dialog version (Doc 00 `openmouse-whats-new-seen-v1`).
    #[serde(default)]
    pub whats_new_seen_version: String,
    /// Dismissed NewsBanner version (Doc 00 `openmouse-news-dismissed-v1`).
    #[serde(default)]
    pub news_dismissed_version: String,
    /// Custom rescue hotkey string (Doc 10).
    #[serde(default = "default_rescue_hotkey")]
    pub rescue_hotkey: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { opacity: 100, blur: 20, low_battery_threshold: 20,
               autostart: false, always_alert_conflicts: true, marketplace_session: None, last_device_id: None,
               sync_omarchy_theme: true, theme_force_dark: None, font_smoothing: default_font_smoothing(), compact_density: true,
               apply_instantly: false, focus_switching: true,
               reduce_motion: false,
               battery_saver_polling: true, battery_saver_threshold: 25,
               theme_preset: default_theme_preset(),
               locale: default_locale(),
               sound_effects: false,
               expand_advanced_editors: false,
               show_experimental: false,
               sidebar_collapsed: false,
               whats_new_seen_version: String::new(),
               news_dismissed_version: String::new(),
               rescue_hotkey: default_rescue_hotkey() }
    }
}

impl AppSettings {
    pub fn clamp_on_load(&mut self) {
        self.opacity = self.opacity.clamp(40, 100);
        self.blur = self.blur.clamp(0, 80);
        self.low_battery_threshold = self.low_battery_threshold.clamp(5, 50);
        self.battery_saver_threshold = self.battery_saver_threshold.clamp(10, 50);
    }
}

fn default_true() -> bool { true }
fn default_font_smoothing() -> String { "windfoil".into() }
fn default_theme_preset() -> String { "default".into() }
fn default_locale() -> String { "en".into() }
fn default_rescue_hotkey() -> String { "Ctrl+Alt+Shift+L".into() }
fn default_opacity() -> u8 { 100 }
fn default_blur() -> u8 { 20 }
fn default_20() -> u8 { 20 }

/// v1 stored these settings as f32 percent (e.g. `100.0`); accept float,
/// int, or numeric string and clamp into u8.
fn de_u8_lenient<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    let n = v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
        .unwrap_or(0.0);
    Ok(n.round().clamp(0.0, 255.0) as u8)
}

fn default_25() -> u8 { 25 }
pub fn settings_path_with(config_base: &std::path::Path) -> PathBuf {
    config_base.join("openmouse/settings.json")
}

pub fn config_base_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.is_empty() { return PathBuf::from(x); }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config")
}

pub fn settings_path() -> PathBuf {
    if let Ok(p) = std::env::var("OPENMOUSE_SETTINGS_FILE") {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    settings_path_with(&config_base_dir())
}

pub fn load_settings() -> AppSettings {
    let mut s: AppSettings = crate::persistence::read_json_quarantine(&settings_path());
    s.clamp_on_load();
    s
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    let mut clamped = settings.clone();
    clamped.clamp_on_load();
    crate::persistence::write_json_atomic(&settings_path(), &clamped)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_clamp_ranges() {
        let mut s = AppSettings { opacity: 10, blur: 200, low_battery_threshold: 99, ..Default::default() };
        s.clamp_on_load();
        assert_eq!(s.opacity, 40);
        assert_eq!(s.blur, 80);
        assert_eq!(s.low_battery_threshold, 50);
        let mut s2 = AppSettings { opacity: 101, ..Default::default() };
        s2.clamp_on_load();
        assert_eq!(s2.opacity, 100);
    }
    #[test]
    fn settings_default_in_range() {
        let mut s = AppSettings::default();
        let before = s.clone();
        s.clamp_on_load();
        assert_eq!(s, before);
    }
    #[test]
    fn settings_parse_v1_shape() {
        // v1 StoredSettings: f32 percents + v1 key names, no v2-only fields.
        let s: AppSettings = serde_json::from_value(serde_json::json!({
            "window_opacity": 87.0, "panel_blur": 12.0, "dynamic_vibrancy": 150.0,
            "low_battery_threshold": 15, "launch_on_startup": true, "instant_apply": true,
            "last_device": "046d:c547", "theme": "oled", "unknown_v1_field": 42
        })).expect("v1 settings parse");
        assert_eq!(s.opacity, 87);
        assert_eq!(s.blur, 12);
        assert!(s.always_alert_conflicts, "conflict alerts default on when absent");
        assert_eq!(s.low_battery_threshold, 15);
        assert!(s.autostart && s.apply_instantly);
        assert_eq!(s.last_device_id.as_deref(), Some("046d:c547"));
        assert!(s.sync_omarchy_theme, "v2-only fields default");
    }
    #[test]
    fn settings_path_resolution() {
        let p = settings_path_with(std::path::Path::new("/tmp/cfg"));
        assert!(p.ends_with("openmouse/settings.json"), "{p:?}");
    }
    #[test]
    fn settings_defaults_omarchy_and_density() {
        let s: AppSettings = serde_json::from_value(serde_json::json!({
            "opacity": 100, "blur": 20, "vibrancy": 80, "low_battery_threshold": 20,
            "autostart": false, "always_alert_conflicts": false
        })).expect("defaults parse");
        assert!(s.sync_omarchy_theme);
        assert!(s.compact_density);
        let s2: AppSettings = serde_json::from_value(serde_json::json!({
            "opacity": 100, "blur": 20, "vibrancy": 80, "low_battery_threshold": 20,
            "autostart": false, "always_alert_conflicts": false, "sync_omarchy_theme": false
        })).expect("partial parse");
        assert!(!s2.sync_omarchy_theme);
        assert!(s2.compact_density);
    }
}
