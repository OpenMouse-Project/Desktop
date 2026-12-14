//! OpenMouse Native Plugin System.
//!
//! Plugins run natively in Rust for maximum performance (direct USB/HID, audio,
//! local HTTP, Discord IPC, and 60fps GPUI device panels) and share a unified
//! [`Plugin`] trait, manifest, settings persistence, and Marketplace UI.

pub mod discord;
pub mod manifest;
pub mod obs;
pub mod registry;

pub use manifest::{
    AppSnapshot, DeviceSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission,
    PluginSelectOption, PluginSettingDef, PluginStatus, PLUGIN_ID_DISCORD, PLUGIN_ID_OBS,
};
pub use registry::PluginManager;
