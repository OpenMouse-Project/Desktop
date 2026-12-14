//! OpenMouse Plugin System.
//!
//! Official first-party plugins ([`obs::ObsPlugin`] and [`discord::DiscordPlugin`])
//! run natively in Rust for maximum performance and are always installed.
//! Community Marketplace plugins run in a sandboxed, event-driven QuickJS
//! runtime ([`js_runtime::JsPlugin`]) implementing the same [`Plugin`] trait.

pub mod discord;
pub mod js_runtime;
pub mod manifest;
pub mod obs;
pub mod registry;

pub use manifest::{
    AppSnapshot, DeviceSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission,
    PluginSelectOption, PluginSettingDef, PluginStatus, PLUGIN_ID_DISCORD, PLUGIN_ID_OBS,
};
pub use registry::PluginManager;
