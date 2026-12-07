use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const CHECKPOINT_INTERVAL_SECS: u64 = 300;
pub const RETENTION_SECS: u64 = 30 * 24 * 3600;
pub const MAX_POINTS_PER_DEVICE: usize = 8640;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BatteryWindow {
    #[default]
    H24,
    D7,
    D30,
    All,
}

impl BatteryWindow {
    pub fn label(self) -> &'static str {
        match self {
            Self::H24 => "24H",
            Self::D7 => "7D",
            Self::D30 => "30D",
            Self::All => "All",
        }
    }

    pub fn duration_secs(self) -> Option<u64> {
        match self {
            Self::H24 => Some(86400),
            Self::D7 => Some(7 * 86400),
            Self::D30 => Some(30 * 86400),
            Self::All => None,
        }
    }

    pub const ALL: [BatteryWindow; 4] = [Self::H24, Self::D7, Self::D30, Self::All];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatteryPoint {
    pub ts: u64,
    pub pct: u8,
    #[serde(default)]
    pub charging: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatteryHistoryStore {
    #[serde(default)]
    pub devices: BTreeMap<String, Vec<BatteryPoint>>,
}

impl BatteryHistoryStore {
    pub fn record(&mut self, device_key: &str, ts: u64, pct: u8, charging: bool) -> bool {
        let pct = pct.min(100);
        let points = self.devices.entry(device_key.to_string()).or_default();

        let should_record = match points.last() {
            None => true,
            Some(last) => {
                let time_elapsed = ts >= last.ts && (ts - last.ts) >= CHECKPOINT_INTERVAL_SECS;
                let charging_changed = last.charging != charging;
                let pct_changed = last.pct.abs_diff(pct) >= 3;
                time_elapsed || charging_changed || pct_changed
            }
        };

        if !should_record {
            return false;
        }

        points.push(BatteryPoint { ts, pct, charging });

        // Prune points older than retention window
        let cutoff = ts.saturating_sub(RETENTION_SECS);
        points.retain(|p| p.ts >= cutoff);

        // Trim front if exceeding max points per device
        if points.len() > MAX_POINTS_PER_DEVICE {
            let drain_count = points.len() - MAX_POINTS_PER_DEVICE;
            points.drain(0..drain_count);
        }

        true
    }

    pub fn series(&self, device_key: &str, window: BatteryWindow, now_ts: u64, max_buckets: usize) -> Vec<BatteryPoint> {
        if max_buckets == 0 {
            return Vec::new();
        }
        let Some(points) = self.devices.get(device_key) else {
            return Vec::new();
        };

        let min_ts = match window.duration_secs() {
            Some(dur) => now_ts.saturating_sub(dur),
            None => 0,
        };

        let filtered: Vec<BatteryPoint> = points
            .iter()
            .filter(|p| p.ts >= min_ts && p.ts <= now_ts)
            .cloned()
            .collect();

        if filtered.is_empty() {
            return Vec::new();
        }

        if filtered.len() <= max_buckets {
            return filtered;
        }

        // Downsample evenly, preserving first and last
        let mut downsampled = Vec::with_capacity(max_buckets);
        let len = filtered.len();
        for i in 0..max_buckets {
            let idx = if max_buckets == 1 {
                0
            } else {
                (i * (len - 1)) / (max_buckets - 1)
            };
            downsampled.push(filtered[idx].clone());
        }
        downsampled
    }

    pub fn seed_demo_if_empty(&mut self, device_key: &str, current_pct: u8, charging: bool, now_ts: u64) {
        let points = self.devices.entry(device_key.to_string()).or_default();
        if !points.is_empty() {
            return;
        }

        let current_pct = current_pct.min(100);
        // Generate 24 hourly points ending at now_ts
        let start_ts = now_ts.saturating_sub(24 * 3600);
        for i in 0..24 {
            let ts = start_ts + (i as u64 * 3600);
            let offset = ((23 - i) * 2).min(20) as u8;
            let pct = if charging {
                current_pct.saturating_sub(offset)
            } else {
                current_pct.saturating_add(offset).min(100)
            };
            points.push(BatteryPoint { ts, pct, charging });
        }
        // Ensure last point matches current exactly
        if let Some(last) = points.last_mut() {
            last.ts = now_ts;
            last.pct = current_pct;
            last.charging = charging;
        }
    }
}

pub fn battery_history_path() -> PathBuf {
    if let Ok(path) = std::env::var("OPENMOUSE_BATTERY_HISTORY_FILE") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    crate::settings::config_base_dir().join("openmouse/battery-history.json")
}

pub fn load_battery_history() -> BatteryHistoryStore {
    crate::persistence::read_json_quarantine(&battery_history_path())
}

pub fn save_battery_history(store: &BatteryHistoryStore) -> Result<(), String> {
    crate::persistence::write_json_atomic(&battery_history_path(), store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_battery_window_properties() {
        assert_eq!(BatteryWindow::H24.label(), "24H");
        assert_eq!(BatteryWindow::H24.duration_secs(), Some(86400));
        assert_eq!(BatteryWindow::All.duration_secs(), None);
        assert_eq!(BatteryWindow::ALL.len(), 4);
    }

    #[test]
    fn test_record_dedup_and_triggers() {
        let mut store = BatteryHistoryStore::default();
        let key = "dev1";

        // First point records
        assert!(store.record(key, 1000, 80, false));
        assert_eq!(store.devices.get(key).unwrap().len(), 1);

        // Noisy duplicate within checkpoint interval (same pct, no charging flip) skipped
        assert!(!store.record(key, 1200, 80, false));
        assert_eq!(store.devices.get(key).unwrap().len(), 1);

        // >= 5 mins elapsed records
        assert!(store.record(key, 1600, 80, false));
        assert_eq!(store.devices.get(key).unwrap().len(), 2);

        // < 3% jump skipped if within interval
        assert!(!store.record(key, 1700, 81, false));

        // >= 3% jump records immediately even if within interval
        assert!(store.record(key, 1750, 84, false));
        assert_eq!(store.devices.get(key).unwrap().len(), 3);

        // Charging flip records immediately
        assert!(store.record(key, 1800, 84, true));
        assert_eq!(store.devices.get(key).unwrap().len(), 4);
    }

    #[test]
    fn test_retention_pruning() {
        let mut store = BatteryHistoryStore::default();
        let key = "dev2";

        let now = 40 * 24 * 3600;
        // Old point (> 30 days)
        let old_ts = now - (31 * 24 * 3600);
        store.record(key, old_ts, 50, false);
        assert_eq!(store.devices.get(key).unwrap().len(), 1);

        // New point within retention should trigger retention pruning of old point
        store.record(key, now, 50, false);
        let points = store.devices.get(key).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].ts, now);
    }

    #[test]
    fn test_series_downsampling_and_boundaries() {
        let mut store = BatteryHistoryStore::default();
        let key = "dev3";

        // Unknown device returns empty
        assert!(store.series("unknown", BatteryWindow::H24, 10000, 10).is_empty());
        // Zero buckets returns empty
        assert!(store.series(key, BatteryWindow::H24, 10000, 0).is_empty());

        let now = 100_000;
        for i in 0..100 {
            store.record(key, now - 50_000 + (i as u64 * 100), 50, false);
        }

        let sampled = store.series(key, BatteryWindow::H24, now, 10);
        assert_eq!(sampled.len(), 10);
        // Preserves first and last
        assert_eq!(sampled.first().unwrap().ts, store.devices.get(key).unwrap().first().unwrap().ts);
        assert_eq!(sampled.last().unwrap().ts, store.devices.get(key).unwrap().last().unwrap().ts);
    }

    #[test]
    fn test_seed_demo() {
        let mut store = BatteryHistoryStore::default();
        let key = "dev4";

        store.seed_demo_if_empty(key, 75, true, 200_000);
        let points = store.devices.get(key).unwrap();
        assert_eq!(points.len(), 24);
        assert_eq!(points.last().unwrap().pct, 75);
        assert!(points.last().unwrap().charging);

        // Seeding again on non-empty store does nothing
        let len_before = points.len();
        store.seed_demo_if_empty(key, 50, false, 200_000);
        assert_eq!(store.devices.get(key).unwrap().len(), len_before);
    }
}
