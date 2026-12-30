//! Persisted app settings, mirroring the `localStorage` keys in
//! `src/lib/themes.ts` (`openmouse.theme*`) and `src/lib/window-opacity.ts`
//! (`openmouse.window-*`).
//!
//! Native home: `<config_dir>/openmouse/settings.json` (e.g.
//! `~/Library/Application Support/openmouse/settings.json` on macOS).
//! Load is best-effort - corrupt/missing files yield defaults, never an error
//! surface. Saves are synchronous small-file writes on explicit user action
//! (release/apply), matching the Tauri `save*` call sites.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::channel::Channel;
use crate::i18n::Language;
use crate::native_window::OverlayCorner;
use crate::theme::ThemeChoice;
use crate::tray::TrayBatteryTheme;

const SETTINGS_FILE: &str = "settings.json";

/// Transparency floor: below 40% text stops reading as a window (same rule as
/// `MIN_OPACITY` in `window-opacity.ts`).
pub const MIN_OPACITY: f32 = 40.0;
/// Blur ceiling in px (same as `MAX_BLUR`).
pub const MAX_BLUR: f32 = 80.0;
/// Vibrancy ceiling in percent (same as the Settings slider max).
pub const MAX_VIBRANCY: f32 = 200.0;

/// What a device called itself the last time it answered. A receiver only
/// reports its own name until the mouse behind it has been read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownDevice {
    pub name: String,
    pub brand: String,
    #[serde(default)]
    pub driver: String,
}

/// User-selected presentation for one HID device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceOverride {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub image_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSettings {
    /// Last sampled Dynamic accent as [r, g, b] (mirrors DYNAMIC_HEX_KEY):
    /// lets a relaunch repaint the real color instantly instead of flashing
    /// the fallback green before the background sample lands.
    #[serde(default)]
    dynamic_hex: Option<[u8; 3]>,

    #[serde(default)]
    launch_on_startup: bool,
    /// Show the app icon in the macOS Dock (off = menu bar / tray only).
    #[serde(default = "default_true")]
    show_in_dock: bool,
    #[serde(default)]
    discord_presence: bool,
    /// What Rich Presence shows: the connected mouse's name, the game being
    /// played, and live stats (DPI and polling rate).
    #[serde(default = "default_true")]
    discord_show_device: bool,
    #[serde(default = "default_true")]
    discord_show_game: bool,
    #[serde(default)]
    discord_show_stats: bool,
    /// Write device changes as they are made, instead of staging them behind
    /// the Apply bar.
    #[serde(default)]
    instant_apply: bool,
    /// Show the on-screen game toast at all.
    #[serde(default = "default_true")]
    overlay_enabled: bool,
    #[serde(default)]
    dpi_notifications: Option<bool>,
    /// A short chime with each game notification.
    #[serde(default = "default_true")]
    overlay_sound: bool,
    /// A short chime when a change reaches the device.
    #[serde(default = "default_true")]
    save_sound: bool,
    /// Corner of the screen the game overlay toast uses.
    #[serde(default = "default_corner")]
    overlay_corner: String,
    #[serde(default = "default_theme")]
    theme: String,
    /// Optional installed CSS theme id (`<config_dir>/openmouse/themes/<id>.css`).
    #[serde(default)]
    custom_theme: Option<String>,
    /// Signed-in Discord Marketplace session for publishing themes/plugins.
    #[serde(default)]
    marketplace_session: Option<crate::marketplace::MarketplaceSession>,
    /// User-picked accent as [r, g, b]; `None` follows the theme's own accent.
    #[serde(default)]
    accent: Option<[u8; 3]>,
    #[serde(default = "default_opacity")]
    window_opacity: f32,
    #[serde(default)]
    panel_blur: f32,
    #[serde(default = "default_vibrancy")]
    dynamic_vibrancy: f32,
    /// Last update version a toast already nagged about, so the 6-hour
    /// background poll doesn't re-toast the same "an update is available"
    /// notice forever while it sits uninstalled (mirrors `notifiedVersion`
    /// in `src/lib/update-check.ts`).
    #[serde(default)]
    last_notified_update_version: Option<String>,
    /// User dismissed the one-time prompt to update an older mouse-only Linux
    /// udev rule when no device is currently blocked.
    #[serde(default)]
    udev_update_dismissed: bool,
    /// The "Link left & right" toggle, shared by every device that has one;
    /// `None` until it is first touched (devices then start linked when their
    /// two sides already match).
    #[serde(default)]
    link_left_right: Option<bool>,
    /// Key of the mouse last opened, to come back to.
    #[serde(default)]
    last_device: Option<String>,
    /// Serve the mouse in use to OBS as a Browser Source (Plugins page).
    #[serde(default)]
    obs_overlay: bool,
    /// What the overlay's card shows, and whether it is the light one.
    #[serde(default = "default_true")]
    obs_show_art: bool,
    #[serde(default = "default_true")]
    obs_show_brand: bool,
    #[serde(default = "default_true")]
    obs_show_dpi: bool,
    #[serde(default = "default_true")]
    obs_show_polling: bool,
    #[serde(default = "default_true")]
    obs_show_battery: bool,
    #[serde(default = "default_obs_theme")]
    obs_theme: String,
    /// By device key.
    #[serde(default)]
    known_devices: BTreeMap<String, KnownDevice>,
    #[serde(default)]
    device_overrides: BTreeMap<String, DeviceOverride>,
    /// Show the active wireless mouse's battery in the system tray.
    #[serde(default = "default_true")]
    tray_battery_enabled: bool,
    #[serde(default = "default_true")]
    tray_battery_estimate: bool,
    /// Visual style of the tray battery icon.
    #[serde(default = "default_tray_battery_theme")]
    tray_battery_theme: String,
    #[serde(default)]
    tray_pinned: bool,
    /// Show an on-screen warning when a wireless mouse drops below the threshold.
    #[serde(default = "default_true")]
    low_battery_alert: bool,
    #[serde(default = "default_true")]
    full_charge_alert: bool,
    /// Percentage at or below which a low-battery alert fires.
    #[serde(default = "default_low_battery_threshold")]
    low_battery_threshold: u8,
    #[serde(default = "default_full_charge_threshold")]
    full_charge_threshold: u8,
    #[serde(default)]
    light_colors: Vec<String>,
    #[serde(default)]
    battery_autopilot_enabled: bool,
    #[serde(default = "default_autopilot_threshold")]
    autopilot_low_battery_threshold: u8,
    #[serde(default = "default_autopilot_saver_hz")]
    autopilot_saver_polling_hz: u32,
    #[serde(default = "default_true")]
    autopilot_notifications: bool,
    /// Check for new releases automatically at startup and every 6 hours.
    #[serde(default = "default_true")]
    auto_check_updates: bool,
    /// Per-plugin enabled state and settings, keyed by plugin id.
    #[serde(default)]
    plugins: BTreeMap<String, crate::plugins::PluginConfig>,
    /// Register the global Ctrl+Alt+Shift+L (Ctrl+Option+Shift+L on macOS)
    /// shortcut that restores a remapped left mouse button.
    #[serde(default = "default_true")]
    rescue_hotkey: bool,
    /// Interface language id (`system`, `en`, `zh-CN`); see `crate::i18n`.
    #[serde(default = "default_language")]
    language: String,
    /// Preferred update channel (`"stable"` or `"nightly"`). `None` adopts the
    /// running binary's compile-time channel.
    #[serde(default)]
    update_channel: Option<String>,
    /// Set right before launching an installer for a channel switch so the next
    /// boot can detect whether the switch succeeded or failed.
    #[serde(default)]
    channel_switch_pending: Option<String>,
}

fn default_tray_battery_theme() -> String {
    TrayBatteryTheme::default().as_str().to_string()
}
fn default_low_battery_threshold() -> u8 {
    20
}

fn default_full_charge_threshold() -> u8 {
    100
}

fn default_autopilot_threshold() -> u8 {
    20
}

fn default_autopilot_saver_hz() -> u32 {
    500
}
fn default_obs_theme() -> String {
    "card".to_string()
}
fn default_language() -> String {
    Language::default().as_str().to_string()
}
fn default_true() -> bool {
    true
}
fn default_corner() -> String {
    OverlayCorner::default().as_str().to_string()
}
fn default_theme() -> String {
    "dark".to_string()
}
fn default_opacity() -> f32 {
    100.0
}
fn default_vibrancy() -> f32 {
    100.0
}

impl StoredSettings {
    fn dpi_notifications(&self) -> bool {
        self.dpi_notifications.unwrap_or(self.overlay_enabled)
    }
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            launch_on_startup: false,
            show_in_dock: true,
            discord_presence: false,
            discord_show_device: true,
            discord_show_game: true,
            discord_show_stats: false,
            instant_apply: false,
            overlay_enabled: true,
            dpi_notifications: None,
            overlay_sound: true,
            save_sound: true,
            overlay_corner: default_corner(),
            dynamic_hex: None,
            theme: default_theme(),
            custom_theme: None,
            marketplace_session: None,
            accent: None,
            window_opacity: default_opacity(),
            panel_blur: 0.0,
            dynamic_vibrancy: default_vibrancy(),
            last_notified_update_version: None,
            udev_update_dismissed: false,
            link_left_right: None,
            last_device: None,
            known_devices: BTreeMap::new(),
            device_overrides: BTreeMap::new(),
            obs_overlay: false,
            obs_show_art: true,
            obs_show_brand: true,
            obs_show_dpi: true,
            obs_show_polling: true,
            obs_show_battery: true,
            obs_theme: default_obs_theme(),
            tray_battery_enabled: true,
            tray_battery_estimate: true,
            tray_battery_theme: default_tray_battery_theme(),
            tray_pinned: false,
            low_battery_alert: true,
            full_charge_alert: true,
            low_battery_threshold: default_low_battery_threshold(),
            full_charge_threshold: default_full_charge_threshold(),
            light_colors: Vec::new(),
            battery_autopilot_enabled: false,
            autopilot_low_battery_threshold: default_autopilot_threshold(),
            autopilot_saver_polling_hz: default_autopilot_saver_hz(),
            autopilot_notifications: true,
            auto_check_updates: true,
            plugins: BTreeMap::new(),
            rescue_hotkey: true,
            language: default_language(),
            update_channel: None,
            channel_switch_pending: None,
        }
    }
}

/// Live settings owned by [`crate::app::AppView`].
#[derive(Debug, Clone)]
pub struct Settings {
    pub dynamic_hex: Option<(u8, u8, u8)>,

    /// Placeholder: LaunchAgent/plist wiring lands with autostart support.
    pub launch_on_startup: bool,
    /// Show the app icon in the macOS Dock (off = menu bar / tray only).
    pub show_in_dock: bool,
    /// Placeholder: Discord IPC wiring lands with rich-presence support.
    pub discord_presence: bool,
    pub discord_show_device: bool,
    pub discord_show_game: bool,
    pub discord_show_stats: bool,
    /// See `StoredSettings::instant_apply`.
    pub instant_apply: bool,
    pub overlay_enabled: bool,
    pub dpi_notifications: bool,
    pub overlay_sound: bool,
    pub save_sound: bool,
    pub overlay_corner: OverlayCorner,
    pub theme: ThemeChoice,
    /// Active installed CSS theme id, if any (`None` uses `theme`).
    pub custom_theme: Option<String>,
    /// Signed-in Discord Marketplace session.
    pub marketplace_session: Option<crate::marketplace::MarketplaceSession>,
    /// User-picked accent; `None` follows the active theme's own accent.
    pub accent: Option<(u8, u8, u8)>,
    pub window_opacity: f32,
    pub panel_blur: f32,
    pub dynamic_vibrancy: f32,
    pub last_notified_update_version: Option<String>,
    pub udev_update_dismissed: bool,
    pub link_left_right: Option<bool>,
    pub last_device: Option<String>,
    pub known_devices: BTreeMap<String, KnownDevice>,
    pub device_overrides: BTreeMap<String, DeviceOverride>,
    pub obs_overlay: bool,
    pub obs_show_art: bool,
    pub obs_show_brand: bool,
    pub obs_show_dpi: bool,
    pub obs_show_polling: bool,
    pub obs_show_battery: bool,
    pub obs_theme: String,
    pub tray_battery_enabled: bool,
    pub tray_battery_estimate: bool,
    pub tray_battery_theme: TrayBatteryTheme,
    pub tray_pinned: bool,
    pub low_battery_alert: bool,
    pub full_charge_alert: bool,
    pub low_battery_threshold: u8,
    pub full_charge_threshold: u8,
    pub light_colors: Vec<String>,
    pub battery_autopilot_enabled: bool,
    pub autopilot_low_battery_threshold: u8,
    pub autopilot_saver_polling_hz: u32,
    pub autopilot_notifications: bool,
    pub auto_check_updates: bool,
    pub plugins: BTreeMap<String, crate::plugins::PluginConfig>,
    pub rescue_hotkey: bool,
    pub language: Language,
    pub update_channel: Channel,
    pub channel_switch_pending: Option<Channel>,
}

/// Outcome of reconciling the saved channel preference against the running
/// binary's compile-time channel on startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelReconcile {
    /// No user-visible notification needed.
    None,
    /// A pending channel switch landed on the expected channel.
    Completed(Channel),
    /// A pending channel switch did not take effect (running build is still the old channel).
    Failed(Channel),
}

impl Default for Settings {
    fn default() -> Self {
        Self::load()
    }
}

fn theme_from_str(s: &str) -> ThemeChoice {
    match s {
        "system" => ThemeChoice::System,
        "oled" => ThemeChoice::Oled,
        "light" => ThemeChoice::Light,
        "dynamic" => ThemeChoice::Dynamic,
        _ => ThemeChoice::Dark,
    }
}

fn theme_to_str(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "system",
        ThemeChoice::Dark => "dark",
        ThemeChoice::Oled => "oled",
        ThemeChoice::Light => "light",
        ThemeChoice::Dynamic => "dynamic",
    }
}

pub(crate) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let part = path.with_extension("json.part");
    std::fs::write(&part, text)?;
    std::fs::rename(part, path)
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            crate::logging::log(&format!("[settings] {} unreadable, moved to .bad: {error}", path.display()));
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            None
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join(SETTINGS_FILE))
}

impl Settings {
    pub fn load() -> Self {
        let mut stored: StoredSettings = settings_path()
            .and_then(|path| read_json(&path))
            .unwrap_or_default();
        crate::i18n::set_language(Language::parse(&stored.language));
        let mut plugins = std::mem::take(&mut stored.plugins);
        migrate_legacy_plugins(&mut plugins, &stored);
        Self {
            dynamic_hex: stored.dynamic_hex.map(|[r, g, b]| (r, g, b)),
            launch_on_startup: stored.launch_on_startup,
            show_in_dock: stored.show_in_dock,
            discord_presence: stored.discord_presence,
            discord_show_device: stored.discord_show_device,
            discord_show_game: stored.discord_show_game,
            discord_show_stats: stored.discord_show_stats,
            instant_apply: stored.instant_apply,
            overlay_enabled: stored.overlay_enabled,
            dpi_notifications: stored.dpi_notifications(),
            overlay_sound: stored.overlay_sound,
            save_sound: stored.save_sound,
            overlay_corner: OverlayCorner::parse(&stored.overlay_corner),
            theme: theme_from_str(&stored.theme),
            custom_theme: stored.custom_theme,
            marketplace_session: stored.marketplace_session,
            accent: stored.accent.map(|[r, g, b]| (r, g, b)),
            window_opacity: stored.window_opacity.clamp(MIN_OPACITY, 100.0),
            panel_blur: stored.panel_blur.clamp(0.0, MAX_BLUR),
            dynamic_vibrancy: stored.dynamic_vibrancy.clamp(0.0, MAX_VIBRANCY),
            last_notified_update_version: stored.last_notified_update_version,
            udev_update_dismissed: stored.udev_update_dismissed,
            link_left_right: stored.link_left_right,
            last_device: stored.last_device,
            known_devices: stored.known_devices,
            device_overrides: stored.device_overrides,
            obs_overlay: stored.obs_overlay,
            obs_show_art: stored.obs_show_art,
            obs_show_brand: stored.obs_show_brand,
            obs_show_dpi: stored.obs_show_dpi,
            obs_show_polling: stored.obs_show_polling,
            obs_show_battery: stored.obs_show_battery,
            obs_theme: stored.obs_theme,
            tray_battery_enabled: stored.tray_battery_enabled,
            tray_battery_estimate: stored.tray_battery_estimate,
            tray_battery_theme: TrayBatteryTheme::parse(&stored.tray_battery_theme),
            tray_pinned: stored.tray_pinned,
            low_battery_alert: stored.low_battery_alert,
            full_charge_alert: stored.full_charge_alert,
            low_battery_threshold: stored.low_battery_threshold.clamp(5, 50),
            full_charge_threshold: stored.full_charge_threshold.clamp(50, 100),
            light_colors: stored.light_colors.iter().filter_map(|color| crate::lights::parse_hex(color)).map(crate::lights::hex).collect(),
            battery_autopilot_enabled: stored.battery_autopilot_enabled,
            autopilot_low_battery_threshold: stored.autopilot_low_battery_threshold.clamp(10, 40),
            autopilot_saver_polling_hz: stored.autopilot_saver_polling_hz.clamp(125, 1000),
            autopilot_notifications: stored.autopilot_notifications,
            auto_check_updates: stored.auto_check_updates,
            plugins,
            rescue_hotkey: stored.rescue_hotkey,
            language: Language::parse(&stored.language),
            update_channel: stored
                .update_channel
                .as_deref()
                .and_then(Channel::from_str_opt)
                .unwrap_or(crate::channel::BUILD_CHANNEL),
            channel_switch_pending: stored
                .channel_switch_pending
                .as_deref()
                .and_then(Channel::from_str_opt),
        }
    }

    pub fn save(&self) {
        let Some(path) = settings_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let discord_cfg = self.plugin_config(crate::plugins::PLUGIN_ID_DISCORD);
        let obs_cfg = self.plugin_config(crate::plugins::PLUGIN_ID_OBS);
        let stored = StoredSettings {
            dynamic_hex: self.dynamic_hex.map(|(r, g, b)| [r, g, b]),
            launch_on_startup: self.launch_on_startup,
            show_in_dock: self.show_in_dock,
            discord_presence: discord_cfg.enabled,
            discord_show_device: discord_cfg.get_bool(crate::plugins::discord::SETTING_SHOW_DEVICE, true),
            discord_show_game: discord_cfg.get_bool(crate::plugins::discord::SETTING_SHOW_GAME, true),
            discord_show_stats: discord_cfg.get_bool(crate::plugins::discord::SETTING_SHOW_STATS, false),
            instant_apply: self.instant_apply,
            overlay_enabled: self.overlay_enabled,
            dpi_notifications: Some(self.dpi_notifications),
            overlay_sound: self.overlay_sound,
            save_sound: self.save_sound,
            overlay_corner: self.overlay_corner.as_str().to_string(),
            theme: theme_to_str(self.theme).to_string(),
            custom_theme: self.custom_theme.clone(),
            marketplace_session: self.marketplace_session.clone(),
            accent: self.accent.map(|(r, g, b)| [r, g, b]),
            window_opacity: self.window_opacity,
            panel_blur: self.panel_blur,
            dynamic_vibrancy: self.dynamic_vibrancy,
            last_notified_update_version: self.last_notified_update_version.clone(),
            udev_update_dismissed: self.udev_update_dismissed,
            link_left_right: self.link_left_right,
            last_device: self.last_device.clone(),
            known_devices: self.known_devices.clone(),
            device_overrides: self.device_overrides.clone(),
            obs_overlay: obs_cfg.enabled,
            obs_show_art: obs_cfg.get_bool(crate::plugins::obs::SETTING_SHOW_ART, true),
            obs_show_brand: obs_cfg.get_bool(crate::plugins::obs::SETTING_SHOW_BRAND, true),
            obs_show_dpi: obs_cfg.get_bool(crate::plugins::obs::SETTING_SHOW_DPI, true),
            obs_show_polling: obs_cfg.get_bool(crate::plugins::obs::SETTING_SHOW_POLLING, true),
            obs_show_battery: obs_cfg.get_bool(crate::plugins::obs::SETTING_SHOW_BATTERY, true),
            obs_theme: obs_cfg.get_str(crate::plugins::obs::SETTING_THEME, "card").to_string(),
            tray_battery_enabled: self.tray_battery_enabled,
            tray_battery_estimate: self.tray_battery_estimate,
            tray_battery_theme: self.tray_battery_theme.as_str().to_string(),
            tray_pinned: self.tray_pinned,
            low_battery_alert: self.low_battery_alert,
            full_charge_alert: self.full_charge_alert,
            low_battery_threshold: self.low_battery_threshold,
            full_charge_threshold: self.full_charge_threshold,
            light_colors: self.light_colors.clone(),
            battery_autopilot_enabled: self.battery_autopilot_enabled,
            autopilot_low_battery_threshold: self.autopilot_low_battery_threshold,
            autopilot_saver_polling_hz: self.autopilot_saver_polling_hz,
            autopilot_notifications: self.autopilot_notifications,
            auto_check_updates: self.auto_check_updates,
            plugins: self.plugins.clone(),
            rescue_hotkey: self.rescue_hotkey,
            language: self.language.as_str().to_string(),
            update_channel: Some(self.update_channel.as_str().to_string()),
            channel_switch_pending: self.channel_switch_pending.map(|c| c.as_str().to_string()),
        };
        if let Ok(text) = serde_json::to_string_pretty(&stored) {
            let _ = write_atomic(&path, &text);
        }
    }

    pub fn plugin_config(&self, id: &str) -> crate::plugins::PluginConfig {
        self.plugins.get(id).cloned().unwrap_or_default()
    }

    pub fn plugin_config_mut(&mut self, id: &str) -> &mut crate::plugins::PluginConfig {
        self.plugins.entry(id.to_string()).or_default()
    }

    pub fn is_plugin_enabled(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|c| c.enabled)
    }

    /// Reconciles `update_channel` and `channel_switch_pending` against the
    /// running binary's compile-time channel. Returns whether a pending switch
    /// completed or failed so startup can toast the user.
    pub fn reconcile_channel(&mut self, running: Channel) -> ChannelReconcile {
        let mut changed = false;
        let outcome = match self.channel_switch_pending.take() {
            Some(target) if target == running => {
                changed = true;
                self.update_channel = running;
                ChannelReconcile::Completed(running)
            }
            Some(target) => {
                changed = true;
                self.update_channel = running;
                ChannelReconcile::Failed(target)
            }
            None => {
                if self.update_channel != running {
                    self.update_channel = running;
                    changed = true;
                }
                ChannelReconcile::None
            }
        };
        if changed {
            self.save();
        }
        outcome
    }
}

fn migrate_legacy_plugins(
    plugins: &mut BTreeMap<String, crate::plugins::PluginConfig>,
    stored: &StoredSettings,
) {
    plugins
        .entry(crate::plugins::PLUGIN_ID_DISCORD.to_string())
        .or_insert_with(|| {
            let mut cfg = crate::plugins::PluginConfig {
                enabled: stored.discord_presence,
                settings: BTreeMap::new(),
            };
            cfg.set_bool(crate::plugins::discord::SETTING_SHOW_DEVICE, stored.discord_show_device);
            cfg.set_bool(crate::plugins::discord::SETTING_SHOW_GAME, stored.discord_show_game);
            cfg.set_bool(crate::plugins::discord::SETTING_SHOW_STATS, stored.discord_show_stats);
            cfg
        });

    plugins
        .entry(crate::plugins::PLUGIN_ID_OBS.to_string())
        .or_insert_with(|| {
            let mut cfg = crate::plugins::PluginConfig {
                enabled: stored.obs_overlay,
                settings: BTreeMap::new(),
            };
            cfg.set_bool(crate::plugins::obs::SETTING_SHOW_ART, stored.obs_show_art);
            cfg.set_bool(crate::plugins::obs::SETTING_SHOW_BRAND, stored.obs_show_brand);
            cfg.set_bool(crate::plugins::obs::SETTING_SHOW_DPI, stored.obs_show_dpi);
            cfg.set_bool(crate::plugins::obs::SETTING_SHOW_POLLING, stored.obs_show_polling);
            cfg.set_bool(crate::plugins::obs::SETTING_SHOW_BATTERY, stored.obs_show_battery);
            cfg.set_str(crate::plugins::obs::SETTING_THEME, stored.obs_theme.clone());
            cfg
        });
}

#[cfg(test)]
mod device_override_tests {
    use super::{DeviceOverride, StoredSettings};

    #[test]
    fn custom_name_round_trips_and_reset_falls_back_to_device_name() {
        let old: StoredSettings = serde_json::from_str("{}").expect("old settings load");
        assert!(old.device_overrides.is_empty());
        let mut settings = old;
        settings.device_overrides.insert(
            "046d:c09d".into(),
            DeviceOverride {
                name: Some("Desk mouse".into()),
                image_path: None,
            },
        );
        let encoded = serde_json::to_string(&settings).expect("serialize settings");
        let mut decoded: StoredSettings = serde_json::from_str(&encoded).expect("deserialize settings");
        let mut override_ = decoded.device_overrides.remove("046d:c09d").expect("saved device override");
        assert_eq!(override_.name.as_deref(), Some("Desk mouse"));
        override_.name = None;
        assert_eq!(
            override_.name.as_deref().unwrap_or("Wireless Mouse"),
            "Wireless Mouse"
        );
    }

    #[test]
    fn rescue_hotkey_defaults_on_and_round_trips_off() {
        let old: StoredSettings = serde_json::from_str("{}").expect("old settings load");
        assert!(old.rescue_hotkey);
        let mut settings = old;
        settings.rescue_hotkey = false;
        let encoded = serde_json::to_string(&settings).expect("serialize settings");
        let decoded: StoredSettings = serde_json::from_str(&encoded).expect("deserialize settings");
        assert!(!decoded.rescue_hotkey);
    }

    #[test]
    fn the_charge_alert_level_starts_at_full_and_is_remembered() {
        let mut settings: StoredSettings = serde_json::from_str("{}").expect("old settings load");
        assert_eq!((settings.full_charge_threshold, StoredSettings::default().full_charge_threshold), (100, 100));
        settings.full_charge_threshold = 80;
        let encoded = serde_json::to_string(&settings).expect("serialize settings");
        assert_eq!(serde_json::from_str::<StoredSettings>(&encoded).expect("deserialize settings").full_charge_threshold, 80);
    }

    #[test]
    fn dpi_notifications_follow_the_game_switch_until_they_are_set() {
        let shown = |json: &str| serde_json::from_str::<StoredSettings>(json).expect("settings load").dpi_notifications();
        assert!(StoredSettings::default().dpi_notifications());
        assert!(shown("{}"));
        assert!(shown(r#"{"overlay_enabled": true}"#));
        assert!(!shown(r#"{"overlay_enabled": false}"#));
        let mut settings: StoredSettings = serde_json::from_str(r#"{"overlay_enabled": false}"#).expect("old settings load");
        settings.dpi_notifications = Some(true);
        assert!(shown(&serde_json::to_string(&settings).expect("serialize settings")));
        settings.overlay_enabled = true;
        settings.dpi_notifications = Some(false);
        assert!(!shown(&serde_json::to_string(&settings).expect("serialize settings")));
    }

    #[test]
    fn legacy_discord_and_obs_settings_migrate_to_plugin_configs() {
        let json = r#"{
            "discord_presence": true,
            "discord_show_device": false,
            "discord_show_stats": true,
            "obs_overlay": true,
            "obs_theme": "minimal",
            "obs_show_battery": false
        }"#;
        let stored: StoredSettings = serde_json::from_str(json).expect("parse legacy settings");
        let mut plugins = stored.plugins.clone();
        super::migrate_legacy_plugins(&mut plugins, &stored);

        let discord = plugins.get(crate::plugins::PLUGIN_ID_DISCORD).expect("discord migrated");
        assert!(discord.enabled);
        assert!(!discord.get_bool(crate::plugins::discord::SETTING_SHOW_DEVICE, true));
        assert!(discord.get_bool(crate::plugins::discord::SETTING_SHOW_GAME, false));
        assert!(discord.get_bool(crate::plugins::discord::SETTING_SHOW_STATS, false));

        let obs = plugins.get(crate::plugins::PLUGIN_ID_OBS).expect("obs migrated");
        assert!(obs.enabled);
        assert_eq!(obs.get_str(crate::plugins::obs::SETTING_THEME, "card"), "minimal");
        assert!(!obs.get_bool(crate::plugins::obs::SETTING_SHOW_BATTERY, true));
    }
}
