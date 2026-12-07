use openmouse_protocol::DeviceReadout;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceCache {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub devices: BTreeMap<String, DeviceReadout>,
}

pub fn cache_path() -> PathBuf {
    if let Ok(p) = std::env::var("OPENMOUSE_DEVICE_CACHE_FILE") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    crate::settings::config_base_dir().join("openmouse/device-cache.json")
}

pub fn load_cache() -> DeviceCache {
    load_cache_at(&cache_path())
}

pub fn load_cache_at(path: &Path) -> DeviceCache {
    match crate::persistence::read_json_checked::<DeviceCache>(path) {
        Ok(c) => {
            if c.version == 0 {
                // If loaded without version field or version 0, treat as default/version 1
                DeviceCache { version: 1, devices: c.devices }
            } else {
                c
            }
        }
        Err(_) => DeviceCache::default(),
    }
}

pub fn save_cache(cache: &DeviceCache) -> Result<(), String> {
    save_cache_at(&cache_path(), cache)
}

pub fn save_cache_at(path: &Path, cache: &DeviceCache) -> Result<(), String> {
    crate::persistence::write_json_atomic(path, cache)
}

impl DeviceCache {
    pub fn get(&self, key: &str) -> Option<&DeviceReadout> {
        self.devices.get(key)
    }

    pub fn upsert(&mut self, readout: &DeviceReadout) -> bool {
        if !readout.values_verified && readout.controls.is_empty() {
            return false;
        }
        if readout.driver == "generic" {
            return false;
        }
        let key = readout.key.as_str();
        let mut normalized = readout.clone();
        normalized.read_at_ms = None;
        let existing_same = self.devices.get(key).map(|prev| {
            let mut p = prev.clone();
            p.read_at_ms = None;
            p == normalized
        }).unwrap_or(false);
        if !existing_same {
            self.devices.insert(key.to_string(), readout.clone());
        }
        !existing_same
    }
}

pub fn merge_cached_controls(live: &mut DeviceReadout, cached: &DeviceReadout) {
    for c in &cached.controls {
        if !live.controls.iter().any(|existing| existing.id == c.id) {
            let mut cloned = c.clone();
            // Copy its values entry if present in cached.values (or c.current.clone())
            if let Some(val) = cached.values.get(&c.id) {
                cloned.current = val.clone();
            }
            live.controls.push(cloned);
        } else {
            // Even if control spec exists in live, ensure cached value fills in if live doesn't have it in values
            if !live.values.contains_key(&c.id) {
                if let Some(val) = cached.values.get(&c.id) {
                    live.values.insert(c.id.clone(), val.clone());
                }
            }
        }
    }
    // Copy any cached.values entries not covered by controls
    for (k, v) in &cached.values {
        live.values.entry(k.clone()).or_insert_with(|| v.clone());
    }

    if live.battery_pct.is_none() && cached.battery_pct.is_some() {
        live.battery_pct = cached.battery_pct;
        live.battery_at_ms = cached.battery_at_ms;
        live.battery_stale = true;
    }

    if live.name == "2.4G Wireless Device" && cached.name != "2.4G Wireless Device" && !cached.name.is_empty() {
        live.name = cached.name.clone();
        live.brand = cached.brand.clone();
    }

    *live = live.clone().finish();
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmouse_protocol::{ControlSpec, DeviceKey};
    use std::fs;

    fn temp_cache_path(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-device-cache-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d.join("device-cache.json")
    }

    #[test]
    fn cache_roundtrip_and_upsert_skips_generic() {
        let path = temp_cache_path("roundtrip");
        let mut cache = DeviceCache::default();
        let key = DeviceKey::from_vid_pid(0x1189, 0x8890);

        let mut generic_ro = DeviceReadout::new(key.clone(), "2.4G Wireless Device", "Generic", "generic", false);
        generic_ro.controls = vec![ControlSpec::toggle("led", "LED", "Lighting", true)];
        let generic_ro = generic_ro.finish();

        // Upserting generic driver should return false and not cache
        assert!(!cache.upsert(&generic_ro));
        assert!(cache.get(key.as_str()).is_none());

        let mut real_ro = DeviceReadout::new(key.clone(), "Attack Shark R1", "Attack Shark", "compx", false);
        real_ro.controls = vec![ControlSpec::number("dpi", "DPI", "Sensor", 1600.0, 100.0, 26000.0, 50.0)];
        real_ro.values_verified = true;
        let real_ro = real_ro.finish();

        // First upsert returns true (changed)
        assert!(cache.upsert(&real_ro));
        // Second identical upsert returns false (unchanged)
        assert!(!cache.upsert(&real_ro));

        save_cache_at(&path, &cache).expect("save");
        let loaded = load_cache_at(&path);
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.get(key.as_str()), Some(&real_ro));
    }

    #[test]
    fn merge_cached_controls_fills_missing_without_overwriting_live() {
        let key = DeviceKey::from_vid_pid(0x1189, 0x8890);

        // Live has updated DPI 3200 (verified or current)
        let mut live = DeviceReadout::new(key.clone(), "2.4G Wireless Device", "Generic", "compx", false);
        live.controls = vec![ControlSpec::number("dpi", "DPI", "Sensor", 3200.0, 100.0, 26000.0, 50.0)];
        let live = live.finish();

        // Cached has DPI 1600 + polling 1000 + debounce 4 + firmware "1.11" + name "Attack Shark R1" + battery 90%
        let mut cached = DeviceReadout::new(key.clone(), "Attack Shark R1", "Attack Shark", "compx", false);
        cached.controls = vec![
            ControlSpec::number("dpi", "DPI", "Sensor", 1600.0, 100.0, 26000.0, 50.0),
            ControlSpec::number("polling_rate", "Polling Rate", "Sensor", 1000.0, 125.0, 1000.0, 125.0),
            ControlSpec::number("debounce", "Debounce", "Sensor", 4.0, 0.0, 30.0, 1.0),
            ControlSpec::info("firmware", "Firmware", "About", serde_json::Value::String("1.11".into())),
        ];
        cached.battery_pct = Some(90);
        cached.battery_at_ms = Some(12345);
        let cached = cached.finish();

        let mut live_mut = live;
        merge_cached_controls(&mut live_mut, &cached);

        // Live keeps DPI 3200
        assert_eq!(live_mut.value("dpi"), Some(&serde_json::Value::from(3200.0)));
        // Gains polling, debounce, firmware
        assert!(live_mut.control("polling_rate").is_some());
        assert!(live_mut.control("debounce").is_some());
        assert!(live_mut.control("firmware").is_some());
        // Name & brand updated from generic dongle string
        assert_eq!(live_mut.name, "Attack Shark R1");
        assert_eq!(live_mut.brand, "Attack Shark");
        // Battery 90% marked battery_stale = true
        assert_eq!(live_mut.battery_pct, Some(90));
        assert_eq!(live_mut.battery_at_ms, Some(12345));
        assert!(live_mut.battery_stale);
    }
}
