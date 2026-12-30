//! Per-game device profiles: a saved DPI / polling rate / lift-off / surface
//! configuration per game, pushed to the connected mouse on demand or when the
//! game launches (mirrors `src/lib/game-profiles.ts`). A `None` field means
//! "this profile doesn't touch that setting".
//!
//! Native home: `<config_dir>/openmouse/game-profiles.json`, keyed by the
//! games catalog `id`. Load is best-effort; a corrupt file yields no profiles.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    #[serde(default)]
    pub dpi: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi_y: Option<f64>,
    #[serde(default)]
    pub polling: Option<u32>,
    #[serde(default)]
    pub lod: Option<String>,
    #[serde(default)]
    pub surface: Option<String>,
    /// Overrides for any device control (`control.id -> value`), covering
    /// Performance extras, Buttons, Advanced, and Receiver settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controls: BTreeMap<String, Value>,
    /// Optional lighting override (same shape `writeLighting` takes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub button_macros: crate::macro_runner::Macros,
    /// Optional Windows OS mouse pointer speed override (`1..=20`, default `10`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer_speed: Option<u8>,
    /// Push this profile the moment the game is detected running.
    #[serde(default)]
    pub auto_apply: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focus_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

pub const HOME_MODE: &str = "logi.stored.mode";
pub const STORED_DPI: &str = "logi.stored.dpi";
pub const STORED_RATE: &str = "logi.stored.rate";

impl GameProfile {
    /// True if the profile overrides at least one setting.
    pub fn in_force(&self, running: bool, focused: bool) -> bool {
        running && (!self.focus_only || focused || !crate::proc::knows_focus())
    }

    /// True if the profile writes at least one HID setting to the mouse.
    pub fn has_device_overrides(&self) -> bool {
        self.dpi.is_some()
            || self.dpi_y.is_some()
            || self.polling.is_some()
            || self.lod.is_some()
            || self.surface.is_some()
            || !self.controls.is_empty()
            || self.lighting.is_some()
    }

    pub fn take_stored_buttons(&mut self) -> GameProfile {
        let ids: Vec<String> = self.controls.keys().filter(|id| ["logi.button.", "logi.stored."].iter().any(|kind| id.starts_with(kind))).cloned().collect();
        let mut controls: BTreeMap<String, Value> = ids.iter().filter_map(|id| self.controls.remove_entry(id)).collect();
        if self.has_device_overrides() {
            self.controls.extend(controls.remove_entry(HOME_MODE));
        }
        GameProfile { controls, unit: self.unit.clone(), ..Default::default() }
    }

    pub fn stored_settings(&self) -> bool {
        [STORED_DPI, STORED_RATE].iter().any(|id| self.controls.contains_key(*id))
    }

    pub fn stored_records(&self) -> bool {
        self.stored_settings() || self.sets_buttons()
    }

    pub fn sets_buttons(&self) -> bool {
        self.controls.keys().any(|id| id.starts_with("logi.button."))
    }

    pub fn live_settings(&self) -> bool {
        self.dpi.is_some() || self.dpi_y.is_some() || self.polling.is_some() || self.lod.is_some()
    }

    pub fn is_meaningful(&self) -> bool {
        self.has_device_overrides() || !self.button_macros.is_empty() || self.pointer_speed.is_some()
    }

    /// Short summary of what the profile changes, for notifications.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(dpi) = self.dpi {
            match self.dpi_y {
                Some(y) if (y - dpi).abs() >= 0.5 => parts.push(format!("{dpi:.0}×{y:.0} DPI")),
                _ => parts.push(format!("{dpi:.0} DPI")),
            }
        }
        if let Some(hz) = self.polling {
            parts.push(format!("{hz} Hz"));
        }
        if let Some(lod) = &self.lod {
            parts.push(crate::i18n::tf(
                "{lod} lift-off",
                &[("lod", crate::i18n::lookup(lod).unwrap_or(lod))],
            ));
        }
        if let Some(surface) = &self.surface {
            parts.push(crate::i18n::tf(
                "surface {surface}",
                &[("surface", crate::i18n::lookup(surface).unwrap_or(surface))],
            ));
        }
        if let Some(speed) = self.pointer_speed {
            parts.push(crate::i18n::tf(
                "pointer speed {speed}/20",
                &[("speed", &crate::pointer_speed::clamp(speed).to_string())],
            ));
        }
        let extra = self.controls.len() + usize::from(self.lighting.is_some());
        if extra > 0 {
            if parts.is_empty() {
                if self.controls.is_empty() {
                    parts.push(crate::i18n::t("lighting").to_string());
                } else {
                    parts.push(crate::i18n::tf(
                        if extra == 1 { "{n} setting" } else { "{n} settings" },
                        &[("n", &extra.to_string())],
                    ));
                }
            } else {
                parts.push(crate::i18n::tf("+{n} more", &[("n", &extra.to_string())]));
            }
        }
        if !self.button_macros.is_empty() {
            parts.push(crate::i18n::t("button macros").to_string());
        }
        parts.join(", ")
    }

    /// The shape `applyProfile` (shared JS) takes.
    pub fn to_js(&self) -> Value {
        let mut out = serde_json::Map::new();
        if let Some(v) = self.dpi {
            out.insert("dpi".into(), json!(v));
        }
        if let Some(v) = self.dpi_y {
            out.insert("dpiY".into(), json!(v));
        }
        if let Some(v) = self.polling {
            out.insert("pollingRateHz".into(), json!(v));
        }
        if let Some(v) = &self.lod {
            out.insert("liftOffDistance".into(), json!(v));
        }
        if let Some(v) = &self.surface {
            out.insert("gamingSurfaceMode".into(), json!(v));
        }
        if !self.controls.is_empty() {
            out.insert("controls".into(), json!(self.controls));
        }
        if let Some(v) = &self.lighting {
            out.insert("lighting".into(), v.clone());
        }
        if let Some(v) = &self.unit {
            out.insert("unit".into(), json!(v));
        }
        out.insert("autoApply".into(), json!(self.auto_apply));
        Value::Object(out)
    }
}

/// Profiles live per game *and* per device (`game id -> device key -> profile`):
/// one game can drive a mouse and a keyboard differently. The device key is the
/// same `vendor:product` key the device list uses.
///
/// The first version stored one flat profile per game. Reading that file puts
/// each such profile under [`ANY_DEVICE`]: it applies to the first mouse-like
/// device and is rewritten under that device's own key the first time it is
/// edited.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Profiles(BTreeMap<String, BTreeMap<String, GameProfile>>);

/// Device key for a profile saved before profiles were per-device.
pub const ANY_DEVICE: &str = "*";

impl<'de> Deserialize<'de> for Profiles {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = BTreeMap::<String, Value>::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for (game, entry) in raw {
            let Some(object) = entry.as_object() else { continue };
            let legacy = ["dpi", "polling", "lod", "surface", "pointer_speed", "auto_apply"]
                .iter()
                .any(|k| object.contains_key(*k));
            let per_device: BTreeMap<String, GameProfile> = if legacy {
                serde_json::from_value::<GameProfile>(entry.clone())
                    .map(|p| BTreeMap::from([(ANY_DEVICE.to_string(), p)]))
                    .unwrap_or_default()
            } else {
                object
                    .iter()
                    .filter_map(|(device, v)| serde_json::from_value::<GameProfile>(v.clone()).ok().map(|p| (device.clone(), p)))
                    .collect()
            };
            if !per_device.is_empty() {
                out.insert(game, per_device);
            }
        }
        Ok(Profiles(out))
    }
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("game-profiles.json"))
}

fn restores_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("game-restores.json"))
}

fn save_json(path: Option<PathBuf>, value: &impl Serialize) {
    let Some(path) = path else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = crate::settings::write_atomic(&path, &text);
    }
}

static RESTORES: std::sync::Mutex<Option<BTreeMap<String, GameProfile>>> = std::sync::Mutex::new(None);

pub const HOST_PROFILE: &str = "@host";

pub fn restores() -> BTreeMap<String, GameProfile> {
    let mut held = RESTORES.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(|| restorable(restores_path().and_then(|p| crate::settings::read_json(&p)).unwrap_or_default())).clone()
}

pub fn has_light_mode(lighting: &Value) -> bool {
    lighting.get("mode").is_some_and(Value::is_string)
}

fn restorable(mut all: BTreeMap<String, GameProfile>) -> BTreeMap<String, GameProfile> {
    for restore in all.values_mut() {
        restore.lighting = restore.lighting.take().filter(has_light_mode);
        restore.controls.retain(|id, value| !(id.starts_with("logi.button.") && matches!(value.as_str(), Some("Macro" | "Custom"))));
    }
    all
}

pub fn set_restore(device: &str, restore: Option<GameProfile>) {
    let mut all = restores();
    match restore {
        Some(r) => all.insert(device.to_string(), r),
        None => all.remove(device),
    };
    save_json(restores_path(), &all);
    *RESTORES.lock().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

fn host_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("host-settings.json"))
}

static HOST: std::sync::Mutex<Option<BTreeMap<String, GameProfile>>> = std::sync::Mutex::new(None);

pub fn host_settings() -> BTreeMap<String, GameProfile> {
    let mut held = HOST.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(|| host_path().and_then(|p| crate::settings::read_json(&p)).unwrap_or_default()).clone()
}

pub fn set_host_setting(device: &str, settings: Option<GameProfile>) {
    let mut all = host_settings();
    match settings {
        Some(s) => all.insert(device.to_string(), s),
        None => all.remove(device),
    };
    save_json(host_path(), &all);
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

impl GameProfile {
    pub fn or(mut self, other: &GameProfile) -> GameProfile {
        self.dpi = self.dpi.or(other.dpi);
        self.dpi_y = self.dpi_y.or(other.dpi_y);
        self.polling = self.polling.or(other.polling);
        self.lod = self.lod.or_else(|| other.lod.clone());
        self.surface = self.surface.or_else(|| other.surface.clone());
        for (id, value) in &other.controls {
            self.controls.entry(id.clone()).or_insert_with(|| value.clone());
        }
        self.lighting = self.lighting.or_else(|| other.lighting.clone());
        self.pointer_speed = self.pointer_speed.or(other.pointer_speed);
        self.unit = self.unit.or_else(|| other.unit.clone());
        self
    }
}

impl Profiles {
    pub fn load() -> Self {
        path().and_then(|p| crate::settings::read_json(&p)).unwrap_or_default()
    }

    pub fn save(&self) {
        save_json(path(), self);
    }

    /// This device's own profile for the game, if it has one.
    pub fn get(&self, game_id: &str, device: &str) -> Option<&GameProfile> {
        self.0.get(game_id).and_then(|per| per.get(device))
    }

    /// A profile saved before profiles were per-device, if the game has one.
    pub fn legacy(&self, game_id: &str) -> Option<&GameProfile> {
        self.get(game_id, ANY_DEVICE)
    }

    /// This device's profile, or - for the device that inherits it - the legacy
    /// one. `inherits_legacy` is the caller's call (first mouse-like device).
    pub fn effective(&self, game_id: &str, device: &str, inherits_legacy: bool) -> Option<&GameProfile> {
        self.get(game_id, device).or_else(|| if inherits_legacy { self.legacy(game_id) } else { None })
    }

    /// True if any device has a profile that changes something.
    pub fn has_any(&self, game_id: &str) -> bool {
        self.0.get(game_id).is_some_and(|per| per.values().any(GameProfile::is_meaningful))
    }

    pub fn has_macros(&self) -> bool {
        self.0.values().flat_map(BTreeMap::values).any(|p| !p.button_macros.is_empty())
    }

    /// True if any device's profile for the game applies on launch.
    pub fn any_auto(&self, game_id: &str) -> bool {
        self.0.get(game_id).is_some_and(|per| per.values().any(|p| p.auto_apply && p.is_meaningful()))
    }

    /// Stores `profile` for the device, or drops it when it no longer does
    pub fn set(&mut self, game_id: &str, device: &str, profile: GameProfile, inherits_legacy: bool) {
        if profile.is_meaningful() || profile.auto_apply {
            let per = self.0.entry(game_id.to_string()).or_default();
            per.insert(device.to_string(), profile);
            if inherits_legacy {
                per.remove(ANY_DEVICE);
            }
        } else {
            self.clear(game_id, device);
        }
    }

    /// Forgets every device's profile for a game.
    pub fn remove_game(&mut self, game_id: &str) {
        self.0.remove(game_id);
    }

    pub fn clear(&mut self, game_id: &str, device: &str) {
        if let Some(per) = self.0.get_mut(game_id) {
            per.remove(device);
            if per.is_empty() {
                self.0.remove(game_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_stored_buttons_can_go_back_on_their_own() {
        let mut restore = GameProfile {
            dpi: Some(800.0),
            controls: [("logi.button.primary.5".to_string(), json!({ "sector": 1, "raw": [128, 1, 0, 16] })), ("perf.motionSync".to_string(), json!(true))].into(),
            ..Default::default()
        };
        let buttons = restore.take_stored_buttons();
        assert_eq!(buttons.controls.keys().collect::<Vec<_>>(), ["logi.button.primary.5"]);
        assert_eq!((buttons.dpi, restore.dpi), (None, Some(800.0)));
        assert_eq!(restore.controls.keys().collect::<Vec<_>>(), ["perf.motionSync"]);
    }

    #[test]
    fn a_mouse_that_still_gets_a_live_setting_back_goes_home_with_it() {
        let both = [(super::HOME_MODE.to_string(), json!("Onboard")), (super::STORED_DPI.to_string(), json!({ "sector": 1 }))];
        let mut live = GameProfile { dpi: Some(800.0), controls: both.clone().into(), unit: Some("A".into()), ..Default::default() };
        let stored = live.take_stored_buttons();
        assert_eq!((stored.controls.len(), stored.stored_settings(), stored.unit.as_deref()), (1, true, Some("A")));
        assert_eq!(stored.to_js()["unit"], json!("A"));
        assert_eq!(live.controls.keys().collect::<Vec<_>>(), [super::HOME_MODE]);
        let mut only = GameProfile { controls: both.into(), ..Default::default() };
        assert_eq!(only.take_stored_buttons().controls.len(), 2);
        assert!(!only.is_meaningful());
        assert!(!GameProfile { unit: Some("A".into()), ..Default::default() }.is_meaningful());
    }
    #[test]
    fn a_focus_only_profile_holds_only_while_its_game_is_in_front() {
        let plain = GameProfile::default();
        let focus = GameProfile { focus_only: true, ..Default::default() };
        assert!(plain.in_force(true, false));
        assert!(!plain.in_force(false, true));
        assert!(focus.in_force(true, true));
        assert_eq!(focus.in_force(true, false), !crate::proc::knows_focus());
        assert!(!serde_json::to_string(&plain).unwrap().contains("focus_only"));
    }
    use super::*;

    fn dpi(v: f64) -> GameProfile {
        GameProfile { dpi: Some(v), ..Default::default() }
    }

    #[test]
    fn a_saved_button_that_only_says_macro_is_dropped_so_it_cannot_block_the_rest() {
        let stored = r#"{"m":{"controls":{"logi.button.primary.3":"Macro","logi.button.primary.4":"Custom","logi.button.primary.2":"Back","logi.button.primary.5":{"sector":1,"raw":[0,6,0,0]}}},"n":{"controls":{"logi.button.primary.3":"Macro"}}}"#;
        let all = restorable(serde_json::from_str(stored).unwrap());
        assert_eq!(all["m"].controls.keys().collect::<Vec<_>>(), ["logi.button.primary.2", "logi.button.primary.5"]);
        assert!(!all["n"].is_meaningful());
    }

    #[test]
    fn saved_lighting_without_an_effect_is_dropped_so_it_cannot_block_the_rest() {
        let stored = r##"{"m":{"dpi":800,"lighting":{"color":"#00ff00","speed":5000}},"n":{"lighting":{"color":"#00ff00"}},"o":{"lighting":{"mode":"Static","color":"#ff0000"}}}"##;
        let all = restorable(serde_json::from_str(stored).unwrap());
        assert_eq!((all["m"].dpi, &all["m"].lighting), (Some(800.0), &None));
        assert!(!all["n"].is_meaningful());
        assert!(all["o"].lighting.is_some());
    }

    #[test]
    fn old_profiles_without_button_macros_still_load() {
        let p: GameProfile = serde_json::from_str(r#"{"dpi": 800, "auto_apply": true}"#).unwrap();
        assert!(p.button_macros.is_empty());
        assert_eq!(p.dpi, Some(800.0));
    }

    #[test]
    fn a_profile_with_only_macros_is_kept() {
        let m = crate::macro_runner::TakeoverMacro { steps: vec![], mode: crate::macro_runner::player::Mode::Once, hold: vec![], release: vec![] };
        let p = GameProfile { button_macros: [(0x00c3, m)].into(), ..Default::default() };
        assert!(p.is_meaningful());
        assert_eq!(p.describe(), "button macros");
        let back: GameProfile = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(back.button_macros.len(), 1);
    }

    #[test]
    fn describes_only_what_it_sets() {
        let p = GameProfile { dpi: Some(800.0), polling: Some(1000), ..Default::default() };
        assert_eq!(p.describe(), "800 DPI, 1000 Hz");
        assert!(p.is_meaningful());
        assert!(!GameProfile { auto_apply: true, ..Default::default() }.is_meaningful());
    }

    #[test]
    fn js_shape_omits_untouched_fields() {
        let p = GameProfile { lod: Some("Low".into()), ..Default::default() };
        let v = p.to_js();
        assert_eq!(v["liftOffDistance"], "Low");
        assert!(v.get("dpi").is_none() && v.get("pollingRateHz").is_none());
    }

    #[test]
    fn profiles_are_per_device() {
        let mut ps = Profiles::default();
        ps.set("cs2", "046d:c54d", dpi(400.0), false);
        ps.set("cs2", "31e3:1322", dpi(1600.0), false);
        assert_eq!(ps.get("cs2", "046d:c54d").unwrap().dpi, Some(400.0));
        assert_eq!(ps.get("cs2", "31e3:1322").unwrap().dpi, Some(1600.0));
        ps.clear("cs2", "046d:c54d");
        assert!(ps.get("cs2", "046d:c54d").is_none() && ps.has_any("cs2"));
        ps.clear("cs2", "31e3:1322");
        assert!(!ps.has_any("cs2"));
    }

    #[test]
    fn empty_profiles_are_dropped() {
        let mut ps = Profiles::default();
        ps.set("cs2", "a:b", dpi(400.0), false);
        ps.set("cs2", "a:b", GameProfile::default(), false);
        assert!(ps.get("cs2", "a:b").is_none() && !ps.has_any("cs2"));
    }

    /// The first file format: one flat profile per game. It must still load, and
    /// be taken over by the first device that edits it.
    #[test]
    fn reads_the_old_flat_format() {
        let old = r#"{ "valorant": { "dpi": 800.0, "polling": 8000, "lod": null, "surface": null, "auto_apply": true } }"#;
        let mut ps: Profiles = serde_json::from_str(old).unwrap();
        let legacy = ps.legacy("valorant").expect("kept as the any-device profile");
        assert_eq!((legacy.dpi, legacy.polling, legacy.auto_apply), (Some(800.0), Some(8000), true));
        // Only the device that inherits it sees it.
        assert!(ps.effective("valorant", "046d:c54d", true).is_some());
        assert!(ps.effective("valorant", "31e3:1322", false).is_none());
        // Editing under a device takes it over.
        let mut mine = ps.effective("valorant", "046d:c54d", true).cloned().unwrap();
        mine.dpi = Some(1600.0);
        ps.set("valorant", "31e3:1322", dpi(400.0), false);
        assert!(ps.legacy("valorant").is_some());
        ps.set("valorant", "046d:c54d", mine, true);
        assert!(ps.legacy("valorant").is_none());
        assert_eq!(ps.get("valorant", "046d:c54d").unwrap().polling, Some(8000));
    }

    #[test]
    fn controls_and_lighting_round_trip_and_describe() {
        let mut p = GameProfile { dpi: Some(800.0), dpi_y: Some(1200.0), ..Default::default() };
        p.controls.insert("adv.motionSync".into(), json!(true));
        p.lighting = Some(json!({ "mode": "static", "color": "#ff0000" }));
        assert!(p.is_meaningful());
        assert_eq!(p.describe(), "800×1200 DPI, +2 more");

        let js = p.to_js();
        assert_eq!(js["dpi"], 800.0);
        assert_eq!(js["dpiY"], 1200.0);
        assert_eq!(js["controls"]["adv.motionSync"], true);
        assert_eq!(js["lighting"]["mode"], "static");

        let mut ps = Profiles::default();
        ps.set("valorant", "3434:d05a", p.clone(), false);
        let back: Profiles = serde_json::from_str(&serde_json::to_string(&ps).unwrap()).unwrap();
        assert_eq!(back.get("valorant", "3434:d05a"), Some(&p));
    }

    #[test]
    fn round_trips_the_new_format() {
        let mut ps = Profiles::default();
        ps.set("cs2", "046d:c54d", dpi(400.0), false);
        let back: Profiles = serde_json::from_str(&serde_json::to_string(&ps).unwrap()).unwrap();
        assert_eq!(back.get("cs2", "046d:c54d").unwrap().dpi, Some(400.0));
    }

    #[test]
    fn pointer_speed_only_profile_is_meaningful_and_merges_restore_baseline() {
        let speed_only = GameProfile { pointer_speed: Some(6), ..Default::default() };
        assert!(speed_only.is_meaningful());
        assert!(!speed_only.has_device_overrides());
        assert_eq!(speed_only.describe(), "pointer speed 6/20");

        let combined = GameProfile { dpi: Some(800.0), pointer_speed: Some(12), ..Default::default() };
        assert!(combined.has_device_overrides());
        assert_eq!(combined.describe(), "800 DPI, pointer speed 12/20");

        // Serialization omits `pointer_speed` when unset and preserves it when set.
        assert!(!serde_json::to_string(&dpi(800.0)).unwrap().contains("pointer_speed"));
        let back: GameProfile = serde_json::from_str(&serde_json::to_string(&speed_only).unwrap()).unwrap();
        assert_eq!(back.pointer_speed, Some(6));

        // Old JSON without `pointer_speed` loads cleanly with `None`.
        let old: GameProfile = serde_json::from_str(r#"{"dpi": 1600}"#).unwrap();
        assert_eq!(old.pointer_speed, None);

        // `or` keeps the original pre-game baseline speed when layering snapshots.
        let baseline = GameProfile { pointer_speed: Some(10), ..Default::default() };
        let later = GameProfile { dpi: Some(800.0), pointer_speed: Some(6), ..Default::default() };
        let merged = baseline.or(&later);
        assert_eq!(merged.pointer_speed, Some(10));
        assert_eq!(merged.dpi, Some(800.0));
    }
}
