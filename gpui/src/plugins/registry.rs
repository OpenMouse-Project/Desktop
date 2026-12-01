//! Central registry and lifecycle manager for all native OpenMouse plugins
//! (always-installed built-ins + downloadable release-free native sidecars).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::discord::DiscordPlugin;
use super::goxlr::GoxlrPlugin;
use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginStatus, PLUGIN_ID_DISCORD,
    PLUGIN_ID_OBS,
};
use super::obs::ObsPlugin;
use super::sidecar::SidecarPlugin;

const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// Manages every registered native plugin (built-in + downloaded sidecars).
pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    enabled_ids: BTreeMap<String, bool>,
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginManager {
    /// Creates the manager with all official built-in plugins and loads any
    /// downloaded native sidecar plugins from `<config_dir>/openmouse/plugins/`.
    pub fn new() -> Self {
        let mut mgr = Self {
            plugins: vec![
                Box::new(ObsPlugin::new()),
                Box::new(DiscordPlugin::new()),
                Box::new(GoxlrPlugin::new()),
            ],
            enabled_ids: BTreeMap::new(),
        };
        if let Some(dir) = crate::marketplace::plugins_dir() {
            mgr.load_sidecars_from(&dir);
        }
        mgr
    }

    pub fn load_sidecars_from(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();

        for plugin_dir in dirs {
            let Some(plugin) = load_sidecar_from_dir(&plugin_dir) else {
                continue;
            };
            let id = plugin.manifest().id.clone();
            if self.plugins.iter().any(|p| p.manifest().id == id) {
                continue;
            }
            self.plugins.push(Box::new(plugin));
        }
    }

    /// Applies saved `enabled` flags at startup.
    pub fn start_enabled(
        &mut self,
        configs: &BTreeMap<String, PluginConfig>,
        snapshot: &AppSnapshot,
    ) {
        for plugin in &mut self.plugins {
            let id = plugin.manifest().id.clone();
            if let Some(cfg) = configs.get(&id) {
                if cfg.enabled {
                    let _ = plugin.enable(cfg, snapshot);
                    self.enabled_ids.insert(id, true);
                }
            }
        }
    }

    /// Fast O(1) check so the app skips building an `AppSnapshot` when no
    /// plugins are enabled.
    pub fn any_enabled(&self) -> bool {
        self.enabled_ids.values().any(|&on| on)
    }

    pub fn list(&self) -> &[Box<dyn Plugin>] {
        &self.plugins
    }

    pub fn get(&self, id: &str) -> Option<&dyn Plugin> {
        self.plugins
            .iter()
            .find(|p| p.manifest().id == id)
            .map(|p| p.as_ref())
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut (dyn Plugin + 'static)> {
        for p in &mut self.plugins {
            if p.manifest().id == id {
                return Some(p.as_mut());
            }
        }
        None
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.plugins.iter().any(|p| p.manifest().id == id)
    }

    pub fn is_builtin(&self, id: &str) -> bool {
        self.get(id).is_some_and(|p| p.manifest().builtin)
    }

    pub fn status(&self, id: &str) -> PluginStatus {
        self.get(id)
            .map(|p| p.status())
            .unwrap_or(PluginStatus::Off)
    }

    pub fn obs(&self) -> Option<&ObsPlugin> {
        self.get(PLUGIN_ID_OBS)?.as_any().downcast_ref::<ObsPlugin>()
    }

    pub fn discord(&self) -> Option<&DiscordPlugin> {
        self.get(PLUGIN_ID_DISCORD)?
            .as_any()
            .downcast_ref::<DiscordPlugin>()
    }

    pub fn set_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        config: &PluginConfig,
        snapshot: &AppSnapshot,
    ) -> Result<(), String> {
        let Some(plugin) = self.plugins.iter_mut().find(|p| p.manifest().id == id) else {
            return Err(format!("Plugin \"{id}\" is not installed."));
        };
        if enabled {
            self.enabled_ids.insert(id.to_string(), true);
            plugin.enable(config, snapshot)
        } else {
            self.enabled_ids.insert(id.to_string(), false);
            plugin.disable();
            Ok(())
        }
    }

    pub fn notify_config_changed(
        &mut self,
        id: &str,
        config: &PluginConfig,
        snapshot: &AppSnapshot,
    ) {
        if let Some(plugin) = self.get_mut(id) {
            plugin.on_config_changed(config, snapshot);
        }
    }

    pub fn notify_state_changed(&mut self, snapshot: &AppSnapshot) {
        for plugin in &mut self.plugins {
            let id = plugin.manifest().id.as_str();
            if self.enabled_ids.get(id).copied().unwrap_or(false) {
                plugin.on_state_changed(snapshot);
            }
        }
    }

    /// Every virtual device currently registered by enabled plugins, paired
    /// with its owning `(plugin_id, device)`.
    pub fn all_plugin_devices(&self) -> Vec<(String, super::ui_schema::PluginDevice)> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            let pid = plugin.manifest().id.clone();
            if self.enabled_ids.get(&pid).copied().unwrap_or(false) {
                for dev in plugin.devices() {
                    out.push((pid.clone(), dev));
                }
            }
        }
        out
    }

    /// Dispatches a declarative UI control interaction back to its owning plugin.
    pub fn dispatch_action(
        &mut self,
        plugin_id: &str,
        device_id: Option<&str>,
        action_id: &str,
        value: serde_json::Value,
    ) {
        if let Some(plugin) = self.get_mut(plugin_id) {
            plugin.on_action(device_id, action_id, value);
        }
    }

    /// Notifies a plugin when one of its virtual device pages opens or closes.
    pub fn set_device_visibility(&mut self, plugin_id: &str, device_id: Option<&str>) {
        if let Some(plugin) = self.get_mut(plugin_id) {
            plugin.on_device_visibility(device_id);
        }
    }

    /// Combined revision counter across all enabled plugins (used to trigger UI
    /// repaints only when a sidecar actually emits an update).
    pub fn combined_ui_revision(&self) -> u64 {
        let mut sum = 0u64;
        for plugin in &self.plugins {
            let id = plugin.manifest().id.as_str();
            if self.enabled_ids.get(id).copied().unwrap_or(false) {
                sum = sum.wrapping_add(plugin.ui_revision());
            }
        }
        sum
    }

    /// True if at least one non-builtin sidecar plugin is currently enabled.
    pub fn any_sidecar_enabled(&self) -> bool {
        self.plugins.iter().any(|p| {
            !p.manifest().builtin
                && self
                    .enabled_ids
                    .get(p.manifest().id.as_str())
                    .copied()
                    .unwrap_or(false)
        })
    }

    /// Drains any pending toast messages from all enabled plugins.
    pub fn drain_toasts(&mut self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        for plugin in &mut self.plugins {
            let id = plugin.manifest().id.as_str();
            if self.enabled_ids.get(id).copied().unwrap_or(false) {
                out.extend(plugin.drain_toasts());
            }
        }
        out
    }

    /// Registers (or hot-replaces on update) a downloaded native sidecar plugin.
    pub fn register_sidecar_dir(&mut self, dir: &Path) -> Result<PluginManifest, String> {
        let plugin = load_sidecar_from_dir(dir).ok_or_else(|| {
            "Downloaded plugin is missing a valid plugin.json or native executable.".to_string()
        })?;
        let manifest = plugin.manifest().clone();
        if self.is_builtin(&manifest.id) {
            return Err(format!("Cannot override built-in plugin \"{}\".", manifest.id));
        }
        if let Some(pos) = self
            .plugins
            .iter()
            .position(|p| p.manifest().id == manifest.id)
        {
            let mut old = self.plugins.remove(pos);
            old.disable();
        }
        self.plugins.push(Box::new(plugin));
        Ok(manifest)
    }

    /// Stops and uninstalls a downloaded sidecar plugin. Built-ins cannot be removed.
    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        if self.is_builtin(id) {
            return Err("Built-in official plugins cannot be uninstalled.".to_string());
        }
        if let Some(pos) = self.plugins.iter().position(|p| p.manifest().id == id) {
            let mut plugin = self.plugins.remove(pos);
            plugin.disable();
            self.enabled_ids.remove(id);
        }
        crate::marketplace::remove_plugin(id)
    }
}

pub fn load_sidecar_from_dir(dir: &Path) -> Option<SidecarPlugin> {
    let manifest_path = dir.join("plugin.json");
    let meta = std::fs::metadata(&manifest_path).ok()?;
    if meta.len() as usize > MAX_MANIFEST_BYTES {
        return None;
    }
    let raw = std::fs::read_to_string(&manifest_path).ok()?;
    let mut manifest: PluginManifest = serde_json::from_str(&raw).ok()?;
    manifest.id = crate::marketplace::sanitize_id(&manifest.id);
    if manifest.id.is_empty() || manifest.name.trim().is_empty() {
        return None;
    }
    manifest.builtin = false;
    let bin_name = manifest.entry.as_deref()?;
    if bin_name.is_empty()
        || bin_name.contains("..")
        || bin_name.contains('/')
        || bin_name.contains('\\')
    {
        return None;
    }
    let binary = dir.join(bin_name);
    if !binary.is_file() {
        return None;
    }
    Some(SidecarPlugin::new(manifest, dir.to_path_buf(), binary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_includes_obs_and_discord_builtins_and_blocks_uninstall() {
        let mut mgr = PluginManager {
            plugins: vec![Box::new(ObsPlugin::new()), Box::new(DiscordPlugin::new())],
            enabled_ids: BTreeMap::new(),
        };
        assert!(mgr.is_builtin(PLUGIN_ID_OBS));
        assert!(mgr.is_builtin(PLUGIN_ID_DISCORD));
        assert!(mgr.uninstall(PLUGIN_ID_OBS).is_err());
        assert!(mgr.uninstall(PLUGIN_ID_DISCORD).is_err());
        assert!(!mgr.any_enabled());
    }
}
