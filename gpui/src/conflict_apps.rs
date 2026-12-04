//! Detects background peripheral software (Logitech G HUB, Razer Synapse, etc.)
//! that actively polls/writes to the same HID endpoints as OpenMouse and can
//! cause USB endpoint stalls, timeouts, or settings being overwritten.

use std::collections::HashSet;
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictingApp {
    pub id: &'static str,
    pub name: &'static str,
    pub brand: &'static str,
    pub processes: Vec<String>,
}

struct Rule {
    id: &'static str,
    name: &'static str,
    brand: &'static str,
    /// Always alert even if no matching brand device is currently connected
    /// (G HUB and Synapse install resident virtual drivers/services).
    always_alert: bool,
    exes: &'static [&'static str],
}

const RULES: &[Rule] = &[
    Rule {
        id: "ghub",
        name: "Logitech G HUB",
        brand: "Logitech",
        always_alert: true,
        exes: &["lghub.exe", "lghub_agent.exe", "lghub_system_tray.exe", "lghub"],
    },
    Rule {
        id: "lgs",
        name: "Logitech Gaming Software",
        brand: "Logitech",
        always_alert: false,
        exes: &["lcore.exe"],
    },
    Rule {
        id: "synapse",
        name: "Razer Synapse",
        brand: "Razer",
        always_alert: true,
        exes: &[
            "razer synapse 3.exe",
            "razersynapseservice.exe",
            "razer synapse service.exe",
            "razer central.exe",
            "razercentralservice.exe",
            "razerappengine.exe",
            "razer synapse.exe",
        ],
    },
    Rule {
        id: "steelseries-gg",
        name: "SteelSeries GG",
        brand: "SteelSeries",
        always_alert: false,
        exes: &["steelseriesgg.exe", "steelseriesggclient.exe", "steelseriesengine.exe"],
    },
    Rule {
        id: "icue",
        name: "Corsair iCUE",
        brand: "Corsair",
        always_alert: false,
        exes: &["icue.exe", "corsair.service.exe"],
    },
];

/// Scans currently running processes and returns any conflicting mouse software.
/// `connected_brands` is the list of brands currently plugged into OpenMouse.
pub fn detect(connected_brands: &[String]) -> Vec<ConflictingApp> {
    let mut sys = System::new();
    let refresh = ProcessRefreshKind::nothing().without_tasks();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

    let names: Vec<String> = sys
        .processes()
        .values()
        .filter(|p| !matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead))
        .map(|p| p.name().to_string_lossy().to_ascii_lowercase())
        .collect();

    match_process_names(&names, connected_brands)
}

pub(crate) fn match_process_names(
    running_lowercase: &[String],
    connected_brands: &[String],
) -> Vec<ConflictingApp> {
    let running_set: HashSet<&str> = running_lowercase.iter().map(String::as_str).collect();
    let brands_lower: Vec<String> = connected_brands
        .iter()
        .map(|b| b.to_ascii_lowercase())
        .collect();

    let mut found = Vec::new();
    for rule in RULES {
        let mut matched_procs: Vec<String> = rule
            .exes
            .iter()
            .filter(|&&exe| running_set.contains(exe))
            .map(|&s| s.to_string())
            .collect();
        if matched_procs.is_empty() {
            continue;
        }
        let brand_connected = brands_lower
            .iter()
            .any(|b| b.contains(&rule.brand.to_ascii_lowercase()));
        if !rule.always_alert && !brand_connected {
            continue;
        }
        matched_procs.sort();
        matched_procs.dedup();
        found.push(ConflictingApp {
            id: rule.id,
            name: rule.name,
            brand: rule.brand,
            processes: matched_procs,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_ghub_and_synapse_even_without_brand_filter() {
        let procs = vec![
            "explorer.exe".to_string(),
            "lghub_agent.exe".to_string(),
            "razersynapseservice.exe".to_string(),
        ];
        let found = match_process_names(&procs, &[]);
        let ids: Vec<&str> = found.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec!["ghub", "synapse"]);
    }

    #[test]
    fn filters_secondary_suites_to_connected_brand() {
        let procs = vec!["steelseriesgg.exe".to_string()];
        assert!(match_process_names(&procs, &[]).is_empty());
        let found = match_process_names(&procs, &["SteelSeries".to_string()]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "steelseries-gg");
    }
}
