//! Plugin manifest, configuration, status, and host snapshot types shared by
//! both native built-in plugins and community QuickJS Marketplace plugins.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Stable plugin identifiers for official always-installed plugins.
pub const PLUGIN_ID_OBS: &str = "obs-overlay";
pub const PLUGIN_ID_DISCORD: &str = "discord-rpc";
pub const PLUGIN_ID_GOXLR: &str = "goxlr";

/// Capabilities a plugin may request in its manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginPermission {
    /// Read connected mouse/keyboard state (name, brand, DPI, polling rate, battery).
    DeviceRead,
    /// Read currently running game name from the Games library.
    GameRead,
    /// Bind a loopback HTTP server on `127.0.0.1` (e.g. OBS Browser Source).
    LocalHttp,
    /// Connect to local Discord IPC for Rich Presence.
    DiscordIpc,
    /// Post non-intrusive status/log messages.
    Notifications,
}

impl PluginPermission {
    pub fn label(&self) -> &'static str {
        match self {
            PluginPermission::DeviceRead => "Device state",
            PluginPermission::GameRead => "Running game",
            PluginPermission::LocalHttp => "Local HTTP",
            PluginPermission::DiscordIpc => "Discord IPC",
            PluginPermission::Notifications => "Notifications",
        }
    }
}

/// Declarative setting definition rendered automatically on any plugin's
/// configuration page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PluginSettingDef {
    Toggle {
        key: String,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        default: bool,
        /// Optional icon hint (`"mouse"`, `"gamepad"`, `"gauge"`, `"zap"`, `"battery"`, `"tag"`, `"plug"`).
        #[serde(default)]
        icon: Option<String>,
    },
    Select {
        key: String,
        title: String,
        #[serde(default)]
        description: String,
        options: Vec<PluginSelectOption>,
        default: String,
    },
    Text {
        key: String,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        default: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSelectOption {
    pub id: String,
    pub label: String,
}

/// Metadata describing a plugin (loaded from `plugin.json` for community plugins
/// or constructed statically for built-in official plugins).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub verified: bool,
    /// Always-installed official plugin compiled into the app (cannot be uninstalled).
    #[serde(default)]
    pub builtin: bool,
    /// Icon key (`"obs"`, `"discord"`, `"plug"`, `"gauge"`, `"gamepad"`, `"globe"`, `"zap"`).
    #[serde(default = "default_icon")]
    pub icon: String,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub settings: Vec<PluginSettingDef>,
    /// JS entry file inside the plugin directory (community plugins only).
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
}

fn default_version() -> String {
    "1.0.0".to_string()
}

fn default_icon() -> String {
    "plug".to_string()
}

/// Per-plugin persisted configuration stored in `settings.json` under `plugins.<id>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub settings: BTreeMap<String, serde_json::Value>,
}

impl PluginConfig {
    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.settings
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(default)
    }

    pub fn set_bool(&mut self, key: impl Into<String>, value: bool) {
        self.settings.insert(key.into(), serde_json::Value::Bool(value));
    }

    pub fn get_str<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.settings
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or(default)
    }

    pub fn set_str(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.settings.insert(key.into(), serde_json::Value::String(value.into()));
    }
}

/// Live runtime status of a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    Off,
    Running(String),
    Waiting(String),
    Error(String),
}

impl PluginStatus {
    pub fn label(&self) -> &str {
        match self {
            PluginStatus::Off => "Off",
            PluginStatus::Running(s) | PluginStatus::Waiting(s) | PluginStatus::Error(s) => s,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, PluginStatus::Running(_))
    }

    pub fn is_error(&self) -> bool {
        matches!(self, PluginStatus::Error(_))
    }
}

/// One connected device's read-only telemetry exposed to plugins.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceSnapshot {
    pub key: String,
    pub name: String,
    pub brand: String,
    pub keyboard: bool,
    pub dpi: Option<f64>,
    pub polling_hz: Option<f64>,
    pub battery: Option<f64>,
    pub charging: bool,
    pub connection: Option<String>,
    #[serde(skip)]
    pub art_path: Option<PathBuf>,
}

/// Read-only snapshot of live desktop state handed to enabled plugins on change.
/// Never constructed when no plugins are enabled.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AppSnapshot {
    pub devices: Vec<DeviceSnapshot>,
    /// Key of the mouse currently being moved/clicked (when OS raw-input tracking is available).
    pub active_mouse_key: Option<String>,
    /// Whether `active_mouse_key` tracking is supported on this OS.
    pub active_mouse_supported: bool,
    /// Key of the device page currently open in the UI, if any.
    pub open_device_key: Option<String>,
    pub open_goxlr: Option<String>,
    /// Name of the currently running game from the library, if any.
    pub running_game: Option<String>,
}

/// Unified runtime trait implemented by both native built-in plugins (zero
/// overhead) and community QuickJS Marketplace plugins.
pub trait Plugin: Send {
    fn manifest(&self) -> &PluginManifest;
    fn status(&self) -> PluginStatus;
    fn last_error(&self) -> Option<String> {
        None
    }
    fn enable(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) -> Result<(), String>;
    fn disable(&mut self);
    fn on_config_changed(&mut self, config: &PluginConfig, snapshot: &AppSnapshot);
    fn on_state_changed(&mut self, snapshot: &AppSnapshot);
    /// Optional status summary shown in the plugin's detail page.
    fn detail_note(&self) -> Option<String> {
        None
    }
    /// Virtual devices registered by this plugin to appear on Overview.
    fn devices(&self) -> Vec<super::ui_schema::PluginDevice> {
        Vec::new()
    }
    /// Declarative rich UI page for either the plugin's Configure view (`None`)
    /// or one of its registered devices (`Some(device_id)`).
    fn ui_page(&self, _device_id: Option<&str>) -> Option<super::ui_schema::PluginUiPage> {
        None
    }
    /// Latest high-frequency meter values (`meter_id -> 0.0..=1.0`).
    fn meters(&self) -> super::ui_schema::MeterMap {
        super::ui_schema::MeterMap::new()
    }
    /// Dispatches a user interaction from a declarative UI control back to the plugin.
    fn on_action(&mut self, _device_id: Option<&str>, _action_id: &str, _value: serde_json::Value) {}
    /// Tells the plugin which device page is currently visible (so it can stream
    /// 60fps meters only while open and stay idle otherwise).
    fn on_device_visibility(&mut self, _device_id: Option<&str>) {}
    /// Drains any pending toast notifications `(message, is_error)` emitted by the plugin.
    fn drain_toasts(&mut self) -> Vec<(String, bool)> {
        Vec::new()
    }
    /// Monotonic revision counter bumped whenever devices, UI tree, meters, or status change.
    fn ui_revision(&self) -> u64 {
        0
    }
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
