//! OpenMouse Native Plugin System.
//!
//! Official built-in plugins ([`obs::ObsPlugin`], [`discord::DiscordPlugin`])
//! run in-process in Rust, while downloadable Marketplace plugins run as
//! native out-of-process sidecar executables ([`sidecar::SidecarPlugin`]) so
//! they can be installed and updated without a new Desktop release.

pub mod discord;
pub mod goxlr;
pub mod manifest;
pub mod obs;
pub mod registry;
pub mod sidecar;
pub mod ui_schema;

pub use manifest::{
    AppSnapshot, DeviceSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission,
    PluginSelectOption, PluginSettingDef, PluginStatus, PLUGIN_ID_DISCORD, PLUGIN_ID_GOXLR,
    PLUGIN_ID_OBS,
};
pub use registry::PluginManager;
pub use ui_schema::{
    MeterMap, PluginDevice, PluginUiNode, PluginUiPage, PluginUiSection, PluginUiTab,
    SectionLayout, UiOption,
};
