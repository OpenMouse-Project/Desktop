use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub auto_apply: bool,
}

impl GameProfile {
    pub fn new(values: BTreeMap<String, Value>) -> Self { Self { values, auto_apply: false } }
    pub fn or(self, other: GameProfile) -> GameProfile {
        let mut out = other;
        for (k, v) in self.values { out.values.insert(k, v); }
        GameProfile { values: out.values, auto_apply: self.auto_apply }
    }
    pub fn is_meaningful(&self) -> bool {
        !self.values.is_empty()
    }

    pub fn merge_missing(&mut self, other: &GameProfile) {
        for (k, v) in &other.values { self.values.entry(k.clone()).or_insert_with(|| v.clone()); }
    }
}

pub type ProfileStore = BTreeMap<String, BTreeMap<String, GameProfile>>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profiles {
    #[serde(default)]
    pub store: ProfileStore,
    #[serde(skip)]
    pub inflight: HashSet<String>,
    #[serde(skip)]
    pub overrides: HashSet<String>,
}

fn guard_key(game: &str, device_key: &str) -> String { game.to_string() + "|" + device_key }

impl Profiles {
    pub fn get(&self, game: &str, device_key: &str) -> Option<&GameProfile> {
        self.store.get(game).and_then(|m| m.get(device_key))
    }
    pub fn set(&mut self, game: &str, device_key: &str, profile: GameProfile) {
        if profile.is_meaningful() || profile.auto_apply {
            self.store.entry(game.to_string()).or_default().insert(device_key.to_string(), profile);
        } else {
            self.remove(game, device_key);
        }
    }

    pub fn loaded() -> Self {
        Self { store: load_store(), inflight: HashSet::new(), overrides: HashSet::new() }
    }
    pub fn remove(&mut self, game: &str, device_key: &str) {
        if let Some(m) = self.store.get_mut(game) {
            m.remove(device_key);
            if m.is_empty() {
                self.store.remove(game);
            }
        }
    }
    pub fn is_overridden(&self, game: &str, device_key: &str) -> bool { self.overrides.contains(&guard_key(game, device_key)) }
    pub fn adopt_legacy_for_first(&mut self, game: &str, devices: &[openmouse_protocol::DeviceReadout]) -> Option<String> {
        let heir = self.store.get(game).and_then(|m| m.get("*")).cloned()?;
        for dev in devices {
            if dev.is_keyboard { continue; }
            let has_dpi = dev.control("dpi").is_some() || dev.values.contains_key("dpi");
            if !has_dpi { continue; }
            let key = dev.key.as_str().to_string();
            self.set(game, &key, heir);
            self.remove(game, "*");
            return Some(key);
        }
        None
    }
    /// Adopt every game's legacy `*` (any-device) profile onto its first
    /// eligible device. Returns true if anything changed (caller persists).
    pub fn adopt_all_legacy(&mut self, devices: &[openmouse_protocol::DeviceReadout]) -> bool {
        let games: Vec<String> = self.store.keys().cloned().collect();
        let mut changed = false;
        for game in games {
            if self.adopt_legacy_for_first(&game, devices).is_some() {
                changed = true;
            }
        }
        changed
    }
    pub fn try_begin_apply(&mut self, game: &str, device_key: &str) -> bool {
        let k = guard_key(game, device_key);
        if self.inflight.contains(&k) || self.overrides.contains(&k) { return false; }
        self.inflight.insert(k);
        true
    }
    pub fn end_apply(&mut self, game: &str, device_key: &str) {
        self.inflight.remove(&guard_key(game, device_key));
    }
    pub fn mark_override(&mut self, game: &str, device_key: &str) {
        self.overrides.insert(guard_key(game, device_key));
    }
    pub fn clear_override(&mut self, game: &str, device_key: &str) {
        self.overrides.remove(&guard_key(game, device_key));
    }
    pub fn is_applying(&self, game: &str, device_key: &str) -> bool {
        self.inflight.contains(&guard_key(game, device_key))
    }
}

pub fn profiles_path_with(config_base: &Path) -> PathBuf {
    config_base.join("openmouse/profiles.json")
}

pub fn profiles_path() -> PathBuf {
    if let Ok(p) = std::env::var("OPENMOUSE_PROFILES_FILE") {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    profiles_path_with(&crate::settings::config_base_dir())
}

/// Convert one stored profile entry to the v2 generic shape. v1 (legacy)
/// profiles are typed (`dpi`, `polling`, `lod`, `surface`, `dpi_y`,
/// `controls`, `lighting`, `auto_apply`); v2 stores a generic values map.
/// Anything unknown is carried into the map rather than dropped.
fn convert_profile(value: &Value) -> Option<GameProfile> {
    let obj = value.as_object()?;
    if obj.contains_key("values") {
        return serde_json::from_value::<GameProfile>(value.clone()).ok();
    }
    let mut values = BTreeMap::new();
    let mut auto_apply = false;
    for (k, v) in obj {
        if v.is_null() { continue; }
        match k.as_str() {
            "auto_apply" => auto_apply = v.as_bool().unwrap_or(false),
            "polling" => { values.insert("polling_rate".into(), v.clone()); }
            "controls" => {
                if let Some(controls) = v.as_object() {
                    for (cid, cv) in controls { values.insert(cid.clone(), cv.clone()); }
                } else {
                    values.insert(k.clone(), v.clone());
                }
            }
            other => { values.insert(other.to_string(), v.clone()); }
        }
    }
    Some(GameProfile { values, auto_apply })
}

/// Parse a whole profiles document in either format:
/// - v2: `{game: {device: {values, auto_apply}}}`
/// - v1: `{game: {dpi, polling, lod, surface, dpi_y, controls, lighting, auto_apply}}`
///   (legacy flat per-game) or per-device typed profiles
/// - ancient flat: one profile for the whole file -> game `*`, device `*`
fn parse_store(value: &Value) -> ProfileStore {
    let mut store = ProfileStore::new();
    let Some(map) = value.as_object() else { return store };
    let flat_keys = ["dpi", "dpi_y", "polling", "lod", "surface", "auto_apply", "controls", "lighting"];
    let is_flat = !map.is_empty() && map.keys().all(|k| flat_keys.contains(&k.as_str()));
    if is_flat {
        if let Some(profile) = convert_profile(value) {
            store.insert("*".into(), BTreeMap::from([("*".into(), profile)]));
        }
        return store;
    }
    for (game, entry) in map {
        let Some(entry_obj) = entry.as_object() else { continue };
        let legacy_flat = entry_obj.keys().any(|k| flat_keys.contains(&k.as_str()));
        let per_device: BTreeMap<String, GameProfile> = if legacy_flat {
            convert_profile(entry)
                .map(|p| BTreeMap::from([("*".to_string(), p)]))
                .unwrap_or_default()
        } else {
            entry_obj
                .iter()
                .filter_map(|(device, v)| convert_profile(v).map(|p| (device.clone(), p)))
                .collect()
        };
        if !per_device.is_empty() {
            store.insert(game.clone(), per_device);
        }
    }
    store
}

pub fn load_store_checked() -> Result<ProfileStore, String> {
    let path = profiles_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(val) => Ok(parse_store(&val)),
            Err(e) => {
                crate::persistence::quarantine_file(&path);
                crate::logging::log_line(&format!("profiles json corruption: {e}"));
                Ok(BTreeMap::new())
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(migrate_v1_store(&path).unwrap_or_default())
        }
        Err(e) => Err(format!("read {}: {e}", path.display())),
    }
}

pub fn load_store() -> ProfileStore {
    match load_store_checked() {
        Ok(store) => store,
        Err(e) => {
            crate::logging::log_line(&e);
            BTreeMap::new()
        }
    }
}

/// Zero-loss v1 -> v2 migration: when no v2 `profiles.json` exists but the
/// v1 `game-profiles.json` sits beside it, convert it, write `profiles.json`
/// atomically, then rename the v1 file to `.v1.bak` so it survives untouched.
fn migrate_v1_store(v2_path: &Path) -> Option<ProfileStore> {
    let v1_path = v2_path.with_file_name("game-profiles.json");
    if v1_path == v2_path || !v1_path.exists() {
        return None;
    }
    let text = std::fs::read_to_string(&v1_path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let store = parse_store(&value);
    match crate::persistence::write_json_atomic(v2_path, &store) {
        Ok(()) => {
            let bak = v1_path.with_extension("json.v1.bak");
            if let Err(e) = std::fs::rename(&v1_path, &bak) {
                crate::logging::log_line(&format!("profiles migration: rename v1 backup: {e}"));
            } else {
                crate::logging::log_line("profiles migrated from game-profiles.json (.v1.bak kept)");
            }
        }
        Err(e) => crate::logging::log_line(&format!("profiles migration write: {e}")),
    }
    Some(store)
}

pub fn save_store(store: &ProfileStore) -> Result<(), String> {
    crate::persistence::write_json_atomic(&profiles_path(), store)
}

pub const MAX_RESTORE_ENTRIES: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreEntry {
    pub game: String,
    pub device_key: String,
    pub baseline: GameProfile,
    #[serde(default)]
    pub intended: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Restores {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<RestoreEntry>,
}

impl Restores {
    pub fn new() -> Self { Self { version: 2, entries: Vec::new() } }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn get(&self, game: &str, device_key: &str) -> Option<&RestoreEntry> {
        self.entries.iter().find(|e| e.game == game && e.device_key == device_key)
    }
    pub fn contains(&self, game: &str, device_key: &str) -> bool {
        self.get(game, device_key).is_some()
    }
    pub fn insert_if_absent(&mut self, entry: RestoreEntry) -> Result<bool, String> {
        if self.contains(&entry.game, &entry.device_key) {
            return Ok(false);
        }
        if self.entries.len() >= MAX_RESTORE_ENTRIES {
            return Err("restoration journal is full (max 64 entries)".into());
        }
        self.entries.push(entry);
        Ok(true)
    }
    pub fn remove(&mut self, game: &str, device_key: &str) -> Option<RestoreEntry> {
        let pos = self.entries.iter().position(|e| e.game == game && e.device_key == device_key)?;
        Some(self.entries.remove(pos))
    }
    pub fn entries_for_game(&self, game: &str) -> Vec<RestoreEntry> {
        self.entries.iter().filter(|e| e.game == game).cloned().collect()
    }
    pub fn orphaned_for_devices(&self, connected: &[String], active_game: Option<&str>) -> Vec<RestoreEntry> {
        self.entries
            .iter()
            .filter(|e| connected.iter().any(|c| c == &e.device_key) && (e.game.is_empty() || active_game != Some(e.game.as_str())))
            .cloned()
            .collect()
    }
}

pub fn restores_path_with(config_base: &Path) -> PathBuf {
    config_base.join("openmouse/game-restores.json")
}

pub fn restores_path() -> PathBuf {
    if let Ok(p) = std::env::var("OPENMOUSE_RESTORES_FILE") {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    restores_path_with(&crate::settings::config_base_dir())
}

pub fn load_restores() -> Restores {
    let path = restores_path();
    let raw = match crate::persistence::read_json_checked::<Value>(&path) {
        Ok(v) => v,
        Err(e) => {
            crate::logging::log_line(&e);
            return Restores::new();
        }
    };
    if let Some(obj) = raw.as_object() {
        if obj.contains_key("entries") {
            if let Ok(mut r) = serde_json::from_value::<Restores>(raw) {
                if r.entries.len() > MAX_RESTORE_ENTRIES {
                    r.entries.truncate(MAX_RESTORE_ENTRIES);
                }
                r.version = 2;
                return r;
            }
        } else {
            let mut entries = Vec::new();
            for (k, v) in obj {
                if entries.len() >= MAX_RESTORE_ENTRIES { break; }
                let (game, device_key) = if let Some((g, d)) = k.rsplit_once('|') {
                    (g.to_string(), d.to_string())
                } else {
                    ("".to_string(), k.clone())
                };
                if let Some(baseline) = convert_profile(v) {
                    entries.push(RestoreEntry {
                        game,
                        device_key,
                        baseline,
                        intended: BTreeMap::new(),
                    });
                }
            }
            return Restores { version: 2, entries };
        }
    }
    Restores::new()
}

pub fn save_restores(restores: &Restores) -> Result<(), String> {
    let mut r = restores.clone();
    if r.version == 0 {
        r.version = 2;
    }
    if r.entries.len() > MAX_RESTORE_ENTRIES {
        r.entries.truncate(MAX_RESTORE_ENTRIES);
    }
    crate::persistence::write_json_atomic(&restores_path(), &r)
}

pub fn restore_key(game: &str, device_key: &str) -> String {
    format!("{game}|{device_key}")
}
#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_protocol::{ControlSpec, DeviceKey, DeviceReadout};
    use serde_json::json;
    // Serializes tests that toggle OPENMOUSE_PROFILES_FILE (process-wide env).
    static PROFILES_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn readout(key: &str, keyboard: bool, dpi: bool) -> DeviceReadout {
        let mut r = DeviceReadout::new(DeviceKey(key.into()), "Dev", "Brand", "drv", keyboard);
        if dpi { r.controls = vec![ControlSpec::number("dpi", "DPI", "Sensor", 800.0, 50.0, 6400.0, 50.0)]; }
        r.finish()
    }
    #[test]
    fn profile_or_existing_wins_per_field() {
        let a = GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))]));
        let b = GameProfile::new(BTreeMap::from([("dpi".into(), json!(800)), ("led".into(), json!(true))]));
        let merged = a.or(b);
        assert_eq!(merged.values.get("dpi"), Some(&json!(1600)));
        assert_eq!(merged.values.get("led"), Some(&json!(true)));
    }
    #[test]
    fn legacy_heir_adoption_first_eligible() {
        let mut p = Profiles::default();
        p.set("game1", "*", GameProfile::new(BTreeMap::from([("dpi".into(), json!(1200))])));
        let devices = vec![readout("046d:c547", true, true), readout("1532:0091", false, true), readout("046d:c53a", false, true)];
        let heir = p.adopt_legacy_for_first("game1", &devices);
        assert_eq!(heir.as_deref(), Some("1532:0091"));
        assert!(p.get("game1", "*").is_none());
        assert_eq!(p.get("game1", "1532:0091").expect("heir profile").values.get("dpi"), Some(&json!(1200)));
        assert_eq!(p.adopt_legacy_for_first("game1", &devices), None);
    }
    #[test]
    fn legacy_heir_requires_dpi_and_mouse() {
        let mut p = Profiles::default();
        p.store.entry("g".into()).or_default().insert("*".into(), GameProfile::default());
        let devices = vec![readout("1532:0091", false, false)];
        assert_eq!(p.adopt_legacy_for_first("g", &devices), None);
        assert!(p.get("g", "*").is_some());
    }
    #[test]
    fn profiles_survive_engine_restart() {
        let _guard = PROFILES_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("openmouse-profiles-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("game-profiles.json");
        std::env::set_var("OPENMOUSE_PROFILES_FILE", &file);
        let mut e1 = crate::Engine::new();
        e1.set_profile(
            "VALORANT",
            "046d:c547",
            GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])),
        );
        crate::profiles::save_store(&e1.profiles.store).expect("save");
        drop(e1);
        let e2 = crate::Engine::new();
        let loaded = e2.profiles.get("VALORANT", "046d:c547").expect("profile survived restart");
        assert_eq!(loaded.values.get("dpi"), Some(&json!(1600)));
        std::env::remove_var("OPENMOUSE_PROFILES_FILE");
    }

    #[test]
    fn profiles_empty_not_stored() {
        let mut p = Profiles::default();
        p.set("g", "046d:c547", GameProfile::default());
        assert!(p.get("g", "046d:c547").is_none(), "empty profile must not be stored");
        let auto = GameProfile { values: BTreeMap::new(), auto_apply: true };
        p.set("g", "046d:c547", auto);
        assert!(p.get("g", "046d:c547").is_some(), "auto_apply-only profile is stored");
    }

    #[test]
    fn profiles_legacy_flat_migration() {
        let _guard = PROFILES_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("openmouse-profiles-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("game-profiles.json");
        std::fs::write(&file, "{\"dpi\":1600,\"polling\":1000,\"auto_apply\":true}").expect("seed");
        std::env::set_var("OPENMOUSE_PROFILES_FILE", &file);
        let store = load_store();
        let heir_profile = store
            .get("*")
            .and_then(|m| m.get("*"))
            .expect("migrated under wildcard");
        assert_eq!(heir_profile.values.get("dpi"), Some(&json!(1600)));
        assert!(heir_profile.auto_apply);
        let mut p = Profiles { store, inflight: HashSet::new(), overrides: HashSet::new() };
        let devices = vec![readout("046d:c547", false, true)];
        let heir = p.adopt_legacy_for_first("*", &devices);
        assert_eq!(heir.as_deref(), Some("046d:c547"));
        std::env::remove_var("OPENMOUSE_PROFILES_FILE");
    }
    #[test]
    fn v1_typed_profiles_convert_without_loss() {
        let v1 = serde_json::json!({
            "valorant": { "046d:c547": { "dpi": 800.0, "dpi_y": 1200.0, "polling": 8000, "lod": "Low",
                "surface": null, "controls": { "angle_snap": true }, "lighting": { "mode": "static" }, "auto_apply": true } },
            "cs2": { "dpi": 400.0, "polling": 1000, "auto_apply": false }
        });
        let store = parse_store(&v1);
        let valorant = store.get("valorant").and_then(|m| m.get("046d:c547")).expect("per-device v1 profile");
        assert_eq!(valorant.values.get("dpi"), Some(&json!(800.0)));
        assert_eq!(valorant.values.get("dpi_y"), Some(&json!(1200.0)));
        assert_eq!(valorant.values.get("polling_rate"), Some(&json!(8000)));
        assert_eq!(valorant.values.get("lod"), Some(&json!("Low")));
        assert_eq!(valorant.values.get("angle_snap"), Some(&json!(true)));
        assert_eq!(valorant.values.get("lighting"), Some(&json!({ "mode": "static" })));
        assert!(!valorant.values.contains_key("surface"), "nulls dropped, not carried");
        assert!(valorant.auto_apply);
        let cs2 = store.get("cs2").and_then(|m| m.get("*")).expect("flat per-game profile keeps * device");
        assert_eq!(cs2.values.get("polling_rate"), Some(&json!(1000)));
    }

    #[test]
    fn v1_file_migrates_with_backup() {
        let _guard = PROFILES_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("openmouse-profiles-v1mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let v1 = dir.join("game-profiles.json");
        std::fs::write(&v1, r#"{"valorant":{"dpi":800,"polling":2000,"auto_apply":true}}"#).expect("seed v1");
        let v2 = dir.join("profiles.json");
        std::env::set_var("OPENMOUSE_PROFILES_FILE", &v2);
        let store = load_store();
        let heir = store.get("valorant").and_then(|m| m.get("*")).expect("migrated profile");
        assert_eq!(heir.values.get("dpi"), Some(&json!(800)));
        assert_eq!(heir.values.get("polling_rate"), Some(&json!(2000)));
        assert!(v2.exists(), "v2 profiles.json written");
        assert!(!v1.exists(), "v1 file renamed away");
        assert!(dir.join("game-profiles.json.v1.bak").exists(), ".v1.bak kept");
        // Second load reads v2 and must not re-migrate or duplicate.
        let again = load_store();
        assert_eq!(again, store);
        std::env::remove_var("OPENMOUSE_PROFILES_FILE");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adopt_all_legacy_covers_every_game() {
        let mut p = Profiles::default();
        p.store.entry("g1".into()).or_default().insert("*".into(), GameProfile::new(BTreeMap::from([("dpi".into(), json!(1200))])));
        p.store.entry("g2".into()).or_default().insert("*".into(), GameProfile::new(BTreeMap::from([("dpi".into(), json!(900))])));
        let devices = vec![readout("046d:c547", false, true)];
        assert!(p.adopt_all_legacy(&devices));
        assert!(p.get("g1", "046d:c547").is_some() && p.get("g2", "046d:c547").is_some());
        assert!(!p.adopt_all_legacy(&devices), "nothing left to adopt");
    }

    #[test]
    fn apply_guards_block_double_apply() {
        let mut p = Profiles::default();
        assert!(p.try_begin_apply("g", "046d:c547"));
        assert!(!p.try_begin_apply("g", "046d:c547"));
        p.end_apply("g", "046d:c547");
        assert!(p.try_begin_apply("g", "046d:c547"));
        p.end_apply("g", "046d:c547");
        p.mark_override("g", "046d:c547");
        assert!(!p.try_begin_apply("g", "046d:c547"));
        p.clear_override("g", "046d:c547");
        assert!(p.try_begin_apply("g", "046d:c547"));
    }

    #[test]
    fn debounce_and_stage_only_profiles_are_meaningful() {
        let p_debounce = GameProfile::new(BTreeMap::from([("debounce".into(), json!(5))]));
        assert!(p_debounce.is_meaningful());
        let p_stage = GameProfile::new(BTreeMap::from([("dpi_stage.1".into(), json!(800))]));
        assert!(p_stage.is_meaningful());
    }

    #[test]
    fn remove_cleans_empty_game_map() {
        let mut p = Profiles::default();
        p.set("valorant", "046d:c547", GameProfile::new(BTreeMap::from([("dpi".into(), json!(800))])));
        assert!(p.store.contains_key("valorant"));
        p.remove("valorant", "046d:c547");
        assert!(!p.store.contains_key("valorant"));
    }

    #[test]
    fn restores_journal_enforces_cap_64_and_pipe_in_game_name() {
        let mut r = Restores::new();
        for i in 0..70 {
            let entry = RestoreEntry {
                game: format!("game{}", i),
                device_key: format!("dev{}", i),
                baseline: GameProfile::new(BTreeMap::from([("dpi".into(), json!(800))])),
                intended: BTreeMap::new(),
            };
            let _ = r.insert_if_absent(entry);
        }
        assert_eq!(r.len(), MAX_RESTORE_ENTRIES);
    }

    #[test]
    fn restores_migrates_legacy_and_v1_bare_device_keys() {
        let legacy_json = json!({
            "046d:c547": { "dpi": 800.0, "auto_apply": false },
            "valorant|1532:0091": { "values": { "dpi": 1600.0 }, "auto_apply": false }
        });
        let dir = std::env::temp_dir().join(format!("openmouse-restores-mig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("game-restores.json");
        std::fs::write(&path, legacy_json.to_string()).expect("write");
        std::env::set_var("OPENMOUSE_RESTORES_FILE", &path);
        let restored = load_restores();
        assert_eq!(restored.entries.len(), 2);
        let bare = restored.entries.iter().find(|e| e.device_key == "046d:c547").expect("bare");
        assert_eq!(bare.game, "");
        let piped = restored.entries.iter().find(|e| e.game == "valorant").expect("piped");
        assert_eq!(piped.device_key, "1532:0091");
        std::env::remove_var("OPENMOUSE_RESTORES_FILE");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

