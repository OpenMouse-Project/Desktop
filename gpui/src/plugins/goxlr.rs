use std::any::Any;

use super::manifest::{AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginStatus, PLUGIN_ID_GOXLR};

pub fn goxlr_manifest() -> PluginManifest {
    PluginManifest {
        id: PLUGIN_ID_GOXLR.to_string(),
        name: "GoXLR".to_string(),
        author: "OpenMouse".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        description: "Control a TC-Helicon GoXLR or GoXLR Mini: mixer, mic, effects, sampler and lighting."
            .to_string(),
        verified: true,
        builtin: true,
        icon: "goxlr".to_string(),
        permissions: Vec::new(),
        settings: Vec::new(),
        entry: None,
        homepage: Some("https://openmouse.app".to_string()),
    }
}

pub struct GoxlrPlugin {
    manifest: PluginManifest,
    wanted: bool,
}

impl Default for GoxlrPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl GoxlrPlugin {
    pub fn new() -> Self {
        Self { manifest: goxlr_manifest(), wanted: false }
    }
}

impl Plugin for GoxlrPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    fn status(&self) -> PluginStatus {
        if !self.wanted {
            return PluginStatus::Off;
        }
        let snapshot = openmouse_goxlr::snapshot();
        if snapshot.status.is_some_and(|s| !s.mixers.is_empty()) {
            return PluginStatus::Running("Connected".to_string());
        }
        match snapshot.reason {
            Some(openmouse_goxlr::REASON_DRIVER_MISSING) => PluginStatus::Error("Driver required".to_string()),
            Some(openmouse_goxlr::REASON_ERROR) => PluginStatus::Error("Couldn't start".to_string()),
            Some(openmouse_goxlr::REASON_UTILITY) => PluginStatus::Waiting("GoXLR Utility is running".to_string()),
            Some(openmouse_goxlr::REASON_OFFICIAL_APP) => PluginStatus::Waiting("The GoXLR App is running".to_string()),
            _ => PluginStatus::Waiting("Waiting for a GoXLR".to_string()),
        }
    }

    fn enable(&mut self, _config: &PluginConfig, _snapshot: &AppSnapshot) -> Result<(), String> {
        self.wanted = true;
        openmouse_goxlr::set_autostart_hooks(openmouse_goxlr::Autostart {
            is_enabled: crate::autostart::is_enabled,
            set: |on| if on { crate::autostart::enable() } else { crate::autostart::disable() },
        });
        openmouse_goxlr::start();
        Ok(())
    }

    fn disable(&mut self) {
        self.wanted = false;
        openmouse_goxlr::disable();
    }

    fn on_config_changed(&mut self, _config: &PluginConfig, _snapshot: &AppSnapshot) {}

    fn on_state_changed(&mut self, _snapshot: &AppSnapshot) {}

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goxlr_is_a_builtin_that_starts_off() {
        let plugin = GoxlrPlugin::new();
        assert_eq!(plugin.manifest().id, "goxlr");
        assert!(plugin.manifest().builtin);
        assert!(plugin.manifest().settings.is_empty());
        assert_eq!(plugin.status(), PluginStatus::Off);
    }
}
