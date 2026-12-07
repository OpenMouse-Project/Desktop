use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamePreset {
    pub slug: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub executables: &'static [&'static str],
    pub accent_hex: &'static str,
    pub suggested_dpi: u32,
    pub suggested_polling_hz: u32,
}

pub const MAX_LOCAL_APPS: usize = 256;

pub const GAME_PRESETS: &[GamePreset] = &[
    GamePreset {
        slug: "cs2",
        name: "Counter-Strike 2",
        category: "FPS",
        executables: &["cs2.exe", "cs2"],
        accent_hex: "#de9b3b",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "valorant",
        name: "VALORANT",
        category: "FPS",
        executables: &["VALORANT-Win64-Shipping.exe"],
        accent_hex: "#ff4655",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "league",
        name: "League of Legends / TFT",
        category: "MOBA",
        executables: &["League of Legends.exe"],
        accent_hex: "#c4b69c",
        suggested_dpi: 1200,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "apex",
        name: "Apex Legends",
        category: "Battle Royale",
        executables: &["r5apex.exe", "r5apex_dx12.exe"],
        accent_hex: "#da292a",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "overwatch2",
        name: "Overwatch 2",
        category: "FPS",
        executables: &["Overwatch.exe"],
        accent_hex: "#fa9c1e",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "fortnite",
        name: "Fortnite",
        category: "Battle Royale",
        executables: &["FortniteClient-Win64-Shipping.exe"],
        accent_hex: "#9b51e0",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "r6",
        name: "Rainbow Six Siege",
        category: "FPS",
        executables: &["RainbowSix.exe", "RainbowSix_Vulkan.exe"],
        accent_hex: "#1c2833",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "bf6",
        name: "Battlefield 6",
        category: "FPS",
        executables: &["BF6.exe"],
        accent_hex: "#f39c12",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "marvel-rivals",
        name: "Marvel Rivals",
        category: "Action",
        executables: &["Marvel-Win64-Shipping.exe"],
        accent_hex: "#e74c3c",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "rust",
        name: "Rust",
        category: "Action",
        executables: &["RustClient.exe", "Rust.exe", "rust"],
        accent_hex: "#ce422b",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "deadlock",
        name: "Deadlock",
        category: "Action",
        executables: &["deadlock.exe", "project8"],
        accent_hex: "#27ae60",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "the-finals",
        name: "The Finals",
        category: "FPS",
        executables: &["Discovery.exe", "Discovery-d.exe", "discovery-e.exe"],
        accent_hex: "#e67e22",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "ror2",
        name: "Risk of Rain 2",
        category: "Action",
        executables: &["Risk Of Rain 2.exe"],
        accent_hex: "#3498db",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "destiny2",
        name: "Destiny 2",
        category: "Action",
        executables: &["Destiny2.exe"],
        accent_hex: "#5d6d7e",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
    GamePreset {
        slug: "wardogs",
        name: "WARDOGS",
        category: "Action",
        executables: &["WardogsClient-Win64-Shipping.exe"],
        accent_hex: "#8e44ad",
        suggested_dpi: 800,
        suggested_polling_hz: 1000,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LocalAppKind {
    #[default]
    Game,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActivationMode {
    #[default]
    Running,
    Focused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAppEntry {
    pub id: String,
    pub name: String,
    pub executable: String,
    #[serde(default)]
    pub kind: LocalAppKind,
    #[serde(default)]
    pub activation: ActivationMode,
}

pub fn validate_local_target(executable: &str) -> Result<String, String> {
    let trimmed = executable.trim();
    if trimmed.is_empty() {
        return Err("executable cannot be empty".to_string());
    }
    if trimmed.contains('\0') {
        return Err("executable contains null bytes".to_string());
    }
    if trimmed.contains("..") {
        return Err("executable contains path traversal".to_string());
    }

    let lower = trimmed.to_lowercase();
    let forbidden_exts = [
        ".sh", ".bash", ".zsh", ".py", ".pyw", ".rb", ".pl", ".js", ".ts", ".ps1", ".bat", ".cmd",
        ".vbs",
    ];
    for ext in &forbidden_exts {
        if lower.ends_with(ext) {
            return Err(format!("script extension not allowed: {ext}"));
        }
    }

    Ok(trimmed.to_string())
}

pub fn find_preset(query: &str) -> Option<&'static GamePreset> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    GAME_PRESETS
        .iter()
        .find(|p| p.slug.to_lowercase() == q || p.name.to_lowercase() == q)
}

pub fn local_apps_path() -> PathBuf {
    if let Ok(val) = std::env::var("OPENMOUSE_LOCAL_APPS_FILE") {
        if !val.trim().is_empty() {
            return PathBuf::from(val);
        }
    }
    crate::settings::config_base_dir().join("openmouse/local-apps.json")
}

pub fn load_local_apps() -> Vec<LocalAppEntry> {
    let path = local_apps_path();
    let mut apps: Vec<LocalAppEntry> = crate::persistence::read_json_quarantine(&path);
    if apps.len() > MAX_LOCAL_APPS {
        apps.truncate(MAX_LOCAL_APPS);
    }
    apps
}

pub fn save_local_apps(apps: &[LocalAppEntry]) -> Result<(), String> {
    if apps.len() > MAX_LOCAL_APPS {
        return Err(format!("exceeds MAX_LOCAL_APPS ({MAX_LOCAL_APPS})"));
    }
    let path = local_apps_path();
    crate::persistence::write_json_atomic(&path, &apps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_presets_count_and_executables() {
        assert_eq!(GAME_PRESETS.len(), 15);
        for p in GAME_PRESETS {
            assert!(!p.slug.is_empty());
            assert!(!p.name.is_empty());
            assert!(!p.executables.is_empty());
            for ex in p.executables {
                assert!(!ex.is_empty());
            }
        }
    }

    #[test]
    fn test_validate_local_target() {
        assert!(validate_local_target("cs2.exe").is_ok());
        assert!(validate_local_target("/usr/bin/blender").is_ok());
        assert!(validate_local_target("").is_err());
        assert!(validate_local_target("   ").is_err());
        assert!(validate_local_target("script.sh").is_err());
        assert!(validate_local_target("script.py").is_err());
        assert!(validate_local_target("script.ps1").is_err());
        assert!(validate_local_target("script.bat").is_err());
        assert!(validate_local_target("../foo/bar").is_err());
    }

    #[test]
    fn test_find_preset() {
        assert!(find_preset("cs2").is_some());
        assert!(find_preset("VALORANT").is_some());
        assert!(find_preset("unknown").is_none());
    }

    #[test]
    fn test_save_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("openmouse-local-apps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file_path = dir.join("local-apps.json");
        std::env::set_var("OPENMOUSE_LOCAL_APPS_FILE", &file_path);

        let apps = vec![LocalAppEntry {
            id: "1".into(),
            name: "Test App".into(),
            executable: "test.exe".into(),
            kind: LocalAppKind::App,
            activation: ActivationMode::Focused,
        }];

        save_local_apps(&apps).unwrap();
        let loaded = load_local_apps();
        assert_eq!(apps, loaded);

        let mut many = Vec::new();
        for i in 0..(MAX_LOCAL_APPS + 10) {
            many.push(LocalAppEntry {
                id: i.to_string(),
                name: format!("App {i}"),
                executable: "app.exe".into(),
                kind: LocalAppKind::App,
                activation: ActivationMode::Running,
            });
        }
        assert!(save_local_apps(&many).is_err());

        std::env::remove_var("OPENMOUSE_LOCAL_APPS_FILE");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
