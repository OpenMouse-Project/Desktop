//! Official built-in OBS Overlay plugin (`obs-overlay`).
//!
//! Runs natively in Rust with zero serialization or JS overhead. Wraps
//! [`crate::obs::ObsServer`] and declares its settings via [`PluginManifest`]
//! so the Marketplace Plugins page renders its configuration cleanly.

use std::any::Any;

use crate::obs::{ObsServer, Show, Snapshot};

use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission, PluginSelectOption,
    PluginSettingDef, PluginStatus, PLUGIN_ID_OBS,
};

pub const SETTING_THEME: &str = "theme";
pub const SETTING_SHOW_DPI: &str = "show_dpi";
pub const SETTING_SHOW_POLLING: &str = "show_polling";
pub const SETTING_SHOW_BATTERY: &str = "show_battery";
pub const SETTING_SHOW_ART: &str = "show_art";
pub const SETTING_SHOW_BRAND: &str = "show_brand";

/// The page's themes: id, name, and the size each is drawn for (the page's
/// `SIZES`). The page scales to whatever size the source is.
pub const THEMES: [(&str, &str, u32, u32); 5] = [
    ("card", "Card", 600, 180),
    ("light", "Light", 600, 180),
    ("minimal", "Minimal", 600, 110),
    ("compact", "Compact", 800, 80),
    ("stacked", "Stacked", 320, 410),
];

/// A saved theme, or the first if it is no longer offered.
pub fn theme_spec(saved: &str) -> (&'static str, &'static str, u32, u32) {
    *THEMES.iter().find(|t| t.0 == saved).unwrap_or(&THEMES[0])
}

/// The tile the overlay shows, from each tile's key and whether it is a mouse
/// that has been read. Where the app can tell which mouse is in use, only that
/// one is shown, never a stand-in; elsewhere, the open one or else the first.
pub fn choose_obs_device(
    tiles: &[(&str, bool)],
    active: Option<&str>,
    open: Option<&str>,
    follows: bool,
) -> Option<usize> {
    let ready = |wanted: Option<&str>| tiles.iter().position(|(key, ready)| *ready && Some(*key) == wanted);
    if follows {
        match active {
            Some(active_key) => tiles
                .iter()
                .position(|(key, ready)| *ready && crate::active_mouse::key_matches_active(key, active_key)),
            None => None,
        }
    } else {
        ready(open).or_else(|| tiles.iter().position(|(_, ready)| *ready))
    }
}

pub fn build_obs_snapshot(config: &PluginConfig, snapshot: &AppSnapshot) -> Snapshot {
    let show = Show {
        art: config.get_bool(SETTING_SHOW_ART, true),
        brand: config.get_bool(SETTING_SHOW_BRAND, true),
        dpi: config.get_bool(SETTING_SHOW_DPI, true),
        polling: config.get_bool(SETTING_SHOW_POLLING, true),
        battery: config.get_bool(SETTING_SHOW_BATTERY, true),
        theme: theme_spec(config.get_str(SETTING_THEME, "card")).0.to_string(),
    };
    let tiles: Vec<(&str, bool)> = snapshot
        .devices
        .iter()
        .map(|d| (d.key.as_str(), !d.keyboard && d.dpi.is_some_and(|v| v > 0.0)))
        .collect();
    let chosen = choose_obs_device(
        &tiles,
        snapshot.active_mouse_key.as_deref(),
        snapshot.open_device_key.as_deref(),
        snapshot.active_mouse_supported,
    );
    let Some(device) = chosen.map(|i| &snapshot.devices[i]) else {
        return Snapshot { show, ..Default::default() };
    };
    let art_version = device.art_path.as_ref().map(|path| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut hasher);
        // 53 bits, so the page's JavaScript number holds it exactly.
        hasher.finish() >> 11
    });
    Snapshot {
        name: Some(device.name.clone()),
        brand: (!device.brand.is_empty()).then(|| device.brand.clone()),
        dpi: device.dpi,
        polling_hz: device.polling_hz,
        battery: device.battery,
        charging: device.charging,
        connection: device.connection.clone(),
        art_version,
        art_path: device.art_path.clone(),
        show,
    }
}

pub fn obs_manifest() -> PluginManifest {
    PluginManifest {
        id: PLUGIN_ID_OBS.to_string(),
        name: "OBS Overlay".to_string(),
        author: "OpenMouse".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        description: "Show the mouse you're using on stream, with its DPI, polling rate and battery."
            .to_string(),
        verified: true,
        builtin: true,
        icon: "obs".to_string(),
        permissions: vec![PluginPermission::DeviceRead, PluginPermission::LocalHttp],
        settings: vec![
            PluginSettingDef::Select {
                key: SETTING_THEME.to_string(),
                title: "Theme".to_string(),
                description: "The overlay changes within a second. A source can have its own with ?theme=minimal on its address.".to_string(),
                options: THEMES
                    .iter()
                    .map(|(id, name, ..)| PluginSelectOption {
                        id: (*id).to_string(),
                        label: (*name).to_string(),
                    })
                    .collect(),
                default: "card".to_string(),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_DPI.to_string(),
                title: "DPI".to_string(),
                description: "The current sensitivity.".to_string(),
                default: true,
                icon: Some("gauge".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_POLLING.to_string(),
                title: "Polling rate".to_string(),
                description: "How often the mouse reports.".to_string(),
                default: true,
                icon: Some("zap".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_BATTERY.to_string(),
                title: "Battery".to_string(),
                description: "Charge level, on wireless mice.".to_string(),
                default: true,
                icon: Some("battery".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_ART.to_string(),
                title: "Mouse picture".to_string(),
                description: "The product image beside the name.".to_string(),
                default: true,
                icon: Some("mouse".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_BRAND.to_string(),
                title: "Brand".to_string(),
                description: "The maker's name above the mouse's. Minimal and Compact leave it out.".to_string(),
                default: true,
                icon: Some("tag".to_string()),
            },
        ],
        entry: None,
        homepage: Some("https://openmouse.app".to_string()),
    }
}

pub struct ObsPlugin {
    manifest: PluginManifest,
    server: ObsServer,
    wanted: bool,
    last_error: Option<String>,
    config: PluginConfig,
}

impl Default for ObsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ObsPlugin {
    pub fn new() -> Self {
        Self {
            manifest: obs_manifest(),
            server: ObsServer::default(),
            wanted: false,
            last_error: None,
            config: PluginConfig::default(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.server.is_running()
    }

    pub fn url(&self) -> String {
        crate::obs::url()
    }

    pub fn recommended_dimensions(&self, config: &PluginConfig) -> (u32, u32) {
        let (_, _, w, h) = theme_spec(config.get_str(SETTING_THEME, "card"));
        // Half again as large as drawn reads well on a 1080p canvas.
        (w * 3 / 2, h * 3 / 2)
    }

    pub fn snapshot(&self, config: &PluginConfig, app: &AppSnapshot) -> Snapshot {
        build_obs_snapshot(config, app)
    }
}

impl Plugin for ObsPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    fn status(&self) -> PluginStatus {
        if !self.wanted {
            return PluginStatus::Off;
        }
        if self.server.is_running() {
            PluginStatus::Running("Running".to_string())
        } else {
            PluginStatus::Error("Couldn't start".to_string())
        }
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }

    fn enable(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) -> Result<(), String> {
        self.wanted = true;
        self.config = config.clone();
        self.last_error = None;
        match self.server.start() {
            Ok(()) => {
                self.server.publish(build_obs_snapshot(&self.config, snapshot));
                Ok(())
            }
            Err(error) => {
                let msg = format!(
                    "Could not start the overlay on port {}: {error}. Is another OpenMouse already running?",
                    crate::obs::PORT
                );
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    fn disable(&mut self) {
        self.wanted = false;
        self.last_error = None;
        self.server.stop();
    }

    fn on_config_changed(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) {
        self.config = config.clone();
        if self.server.is_running() {
            self.server.publish(build_obs_snapshot(&self.config, snapshot));
        }
    }

    fn on_state_changed(&mut self, snapshot: &AppSnapshot) {
        if self.server.is_running() {
            self.server.publish(build_obs_snapshot(&self.config, snapshot));
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_obs_device, THEMES};

    #[test]
    fn the_page_draws_every_theme_at_the_size_listed_here() {
        let page = include_str!("../../assets/obs-overlay.html");
        for (id, _, width, height) in THEMES {
            assert!(page.contains(&format!("{id}: [{width}, {height}]")), "{id}");
        }
    }

    #[test]
    fn the_page_styles_every_theme() {
        let page = include_str!("../../assets/obs-overlay.html");
        for (id, ..) in &THEMES[1..] {
            assert!(page.contains(&format!("[data-theme=\"{id}\"]")), "{id} has no style");
        }
    }

    const TILES: [(&str, bool); 3] = [("wired", true), ("wireless", true), ("asleep", false)];

    #[test]
    fn follows_the_mouse_in_use_and_never_a_stand_in() {
        assert_eq!(choose_obs_device(&TILES, Some("wireless"), Some("wired"), true), Some(1));
        assert_eq!(choose_obs_device(&TILES, Some("asleep"), Some("wired"), true), None);
        assert_eq!(choose_obs_device(&TILES, None, Some("wired"), true), None);
    }

    #[test]
    fn without_activity_the_open_mouse_or_the_first_is_shown() {
        assert_eq!(choose_obs_device(&TILES, None, Some("wireless"), false), Some(1));
        assert_eq!(choose_obs_device(&TILES, None, Some("asleep"), false), Some(0));
        assert_eq!(choose_obs_device(&TILES[2..], None, None, false), None);
    }
}
