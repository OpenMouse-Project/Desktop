//! Central registry and lifecycle manager for all OpenMouse plugins:
//! always-installed native official plugins (`obs-overlay`, `discord-rpc`)
//! plus community Marketplace plugins loaded from `<config_dir>/openmouse/plugins/`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::discord::DiscordPlugin;
use super::js_runtime::JsPlugin;
use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginStatus, PLUGIN_ID_DISCORD,
    PLUGIN_ID_OBS,
};
use super::obs::ObsPlugin;

const MAX_PLUGIN_JS_BYTES: usize = 256 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// Manages every installed plugin (built-in native + community JS).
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
    /// Creates the manager with official always-installed built-ins and scans
    /// `<config_dir>/openmouse/plugins/` for installed community plugins.
    pub fn new() -> Self {
        let mut mgr = Self {
            plugins: vec![
                Box::new(ObsPlugin::new()),
                Box::new(DiscordPlugin::new()),
            ],
            enabled_ids: BTreeMap::new(),
        };
        if let Some(dir) = crate::marketplace::plugins_dir() {
            mgr.load_community_from(&dir);
        }
        mgr
    }

    /// Scans `dir` for community plugin subdirectories containing `plugin.json`
    /// and a JS entry file. Existing built-ins are never overwritten.
    pub fn load_community_from(&mut self, dir: &Path) {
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
            let Some(plugin) = load_js_plugin_from_dir(&plugin_dir) else {
                continue;
            };
            let id = plugin.manifest().id.clone();
            if self.plugins.iter().any(|p| p.manifest().id == id) {
                continue;
            }
            self.plugins.push(Box::new(plugin));
        }
    }

    /// Reloads community plugins from disk while keeping built-ins and already
    /// running community plugins intact.
    pub fn reload_community(
        &mut self,
        configs: &BTreeMap<String, PluginConfig>,
        snapshot: &AppSnapshot,
    ) {
        let Some(dir) = crate::marketplace::plugins_dir() else {
            return;
        };
        // Remove community plugins whose directories were deleted on disk.
        self.plugins.retain(|p| {
            if p.manifest().builtin {
                return true;
            }
            if let Some(js) = p.as_any().downcast_ref::<JsPlugin>() {
                js.dir().join("plugin.json").is_file()
            } else {
                true
            }
        });
        let existing_ids: Vec<String> = self
            .plugins
            .iter()
            .map(|p| p.manifest().id.clone())
            .collect();
        self.load_community_from(&dir);

        // Auto-enable any newly discovered community plugin whose config has enabled = true.
        for plugin in &mut self.plugins {
            let id = plugin.manifest().id.clone();
            if !existing_ids.contains(&id) {
                if let Some(cfg) = configs.get(&id) {
                    if cfg.enabled {
                        let _ = plugin.enable(cfg, snapshot);
                        self.enabled_ids.insert(id, true);
                    }
                }
            }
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

    /// Disables and unloads a community plugin, deleting its folder on disk.
    /// Built-in official plugins cannot be uninstalled.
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

    /// Registers a freshly installed community plugin from its directory on disk.
    pub fn register_community_dir(&mut self, dir: &Path) -> Result<PluginManifest, String> {
        let plugin = load_js_plugin_from_dir(dir)
            .ok_or_else(|| "Installed plugin is missing a valid plugin.json or entry script.".to_string())?;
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
}

pub fn load_js_plugin_from_dir(dir: &Path) -> Option<JsPlugin> {
    let manifest_path = dir.join("plugin.json");
    let manifest_meta = std::fs::metadata(&manifest_path).ok()?;
    if manifest_meta.len() as usize > MAX_MANIFEST_BYTES {
        return None;
    }
    let manifest_raw = std::fs::read_to_string(&manifest_path).ok()?;
    let mut manifest: PluginManifest = serde_json::from_str(&manifest_raw).ok()?;
    manifest.id = crate::marketplace::sanitize_id(&manifest.id);
    if manifest.id.is_empty() || manifest.name.trim().is_empty() {
        return None;
    }
    // Disk plugins are never built-in.
    manifest.builtin = false;
    let entry_name = manifest.entry.as_deref().unwrap_or("main.js");
    // Prevent path traversal outside the plugin folder.
    if entry_name.contains("..") || entry_name.contains('/') || entry_name.contains('\\') {
        return None;
    }
    let entry_path = dir.join(entry_name);
    let entry_meta = std::fs::metadata(&entry_path).ok()?;
    if entry_meta.len() as usize > MAX_PLUGIN_JS_BYTES {
        return None;
    }
    let source = std::fs::read_to_string(&entry_path).ok()?;
    Some(JsPlugin::new(manifest, dir.to_path_buf(), source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_always_includes_obs_and_discord_builtins_and_blocks_uninstall() {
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
