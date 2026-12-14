//! Central registry and lifecycle manager for all native OpenMouse plugins.

use std::collections::BTreeMap;

use super::discord::DiscordPlugin;
use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginStatus, PLUGIN_ID_DISCORD, PLUGIN_ID_OBS,
};
use super::obs::ObsPlugin;

/// Manages every registered native plugin.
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
    /// Creates the manager with all official native plugins.
    pub fn new() -> Self {
        Self {
            plugins: vec![
                Box::new(ObsPlugin::new()),
                Box::new(DiscordPlugin::new()),
            ],
            enabled_ids: BTreeMap::new(),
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
            return Err(format!("Plugin \"{id}\" is not available."));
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_includes_obs_and_discord_native_plugins() {
        let mgr = PluginManager::new();
        assert!(mgr.is_builtin(PLUGIN_ID_OBS));
        assert!(mgr.is_builtin(PLUGIN_ID_DISCORD));
        assert!(!mgr.any_enabled());
    }
}
