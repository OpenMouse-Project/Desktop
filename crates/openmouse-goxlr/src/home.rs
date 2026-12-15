//! OpenMouse's own GoXLR folder. The first start copies goxlr-utility's
//! settings and files into it, then anything TC-Helicon's own GoXLR App has
//! in `Documents\GoXLR` that is not there yet, so profiles carry over; both
//! apps' folders are left as they were.

use goxlr_ipc::PathTypes;
use std::path::{Path, PathBuf};

const COPIED: [(&str, &str); 5] = [
    ("profile_directory", "profiles"),
    ("mic_profile_directory", "mic-profiles"),
    ("presets_directory", "presets"),
    ("samples_directory", "samples"),
    ("icons_directory", "icons"),
];

const PATH_KEYS: [&str; 7] = [
    "profile_directory",
    "mic_profile_directory",
    "samples_directory",
    "presets_directory",
    "icons_directory",
    "logs_directory",
    "backup_directory",
];

pub fn home() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.data_local_dir().join("openmouse").join("goxlr"))
}

pub fn settings_path() -> Option<PathBuf> {
    Some(home()?.join("settings.json"))
}

pub fn adopt_utility() {
    let Some(home) = home() else { return };
    if home.join("settings.json").exists() {
        return;
    }
    // The utility first: on a name in both, its newer copy is the one kept.
    if let Some(utility) = directories::ProjectDirs::from("org", "GoXLR-on-Linux", "GoXLR-Utility")
        && let Err(error) = adopt(&utility.config_dir().join("settings.json"), utility.data_dir(), &home)
    {
        log::warn!("Copying the GoXLR Utility's files failed: {error}");
    }
    if let Some(official) = directories::UserDirs::new().and_then(|dirs| dirs.document_dir().map(|d| d.join("GoXLR")))
        && let Err(error) = adopt_official(&official, &home)
    {
        log::warn!("Copying the GoXLR App's files failed: {error}");
    }
    add_defaults(&home);
}

fn add_defaults(home: &Path) {
    for (kind, folder) in [(PathTypes::Profiles, "profiles"), (PathTypes::MicProfiles, "mic-profiles"), (PathTypes::Presets, "presets"), (PathTypes::Icons, "icons")] {
        let _ = crate::daemon::files::extract_defaults(kind, &home.join(folder));
    }
}

fn official_folder(name: &str) -> Option<&'static str> {
    match std::path::Path::new(name).extension()?.to_str()? {
        "goxlr" => Some("profiles"),
        "goxlrMicProfile" => Some("mic-profiles"),
        "preset" => Some("presets"),
        e if crate::files::SAMPLE_EXTENSIONS.contains(&e) => Some("samples"),
        e if crate::files::ICON_EXTENSIONS.contains(&e) => Some("icons"),
        _ => None,
    }
}

fn adopt_official(official: &Path, home: &Path) -> std::io::Result<()> {
    fn walk(dir: &Path, sub: &Path, home: &Path, depth: u8) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_dir() {
                if depth < 4 {
                    walk(&entry.path(), &sub.join(&name), home, depth + 1)?;
                }
                continue;
            }
            let Some(folder) = name.to_str().and_then(official_folder) else { continue };
            let target_dir = if folder == "samples" { home.join(folder).join(sub.iter().skip(1).collect::<PathBuf>()) } else { home.join(folder) };
            let target = target_dir.join(&name);
            if !target.exists() {
                std::fs::create_dir_all(&target_dir)?;
                std::fs::copy(entry.path(), target)?;
            }
        }
        Ok(())
    }
    if !official.is_dir() {
        return Ok(());
    }
    walk(official, Path::new(""), home, 0)
}

fn adopt(utility_settings: &Path, utility_data: &Path, home: &Path) -> std::io::Result<()> {
    let target = home.join("settings.json");
    if target.exists() {
        return Ok(());
    }
    let Ok(text) = std::fs::read_to_string(utility_settings) else { return Ok(()) };
    let mut settings: serde_json::Value = serde_json::from_str(&text).map_err(std::io::Error::other)?;
    for (key, folder) in COPIED {
        let from = settings.get(key).and_then(|v| v.as_str()).map(PathBuf::from).unwrap_or_else(|| utility_data.join(folder));
        if let Err(error) = copy_dir(&from, &home.join(folder)) {
            log::warn!("Copying the GoXLR Utility's {folder} failed: {error}");
        }
    }
    if let Some(map) = settings.as_object_mut() {
        for key in PATH_KEYS {
            map.insert(key.to_string(), serde_json::Value::Null);
        }
    }
    std::fs::create_dir_all(home)?;
    std::fs::write(target, serde_json::to_string_pretty(&settings).map_err(std::io::Error::other)?)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else if !dest.exists() {
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_utility_once_and_points_paths_home() {
        let root = std::env::temp_dir().join(format!("goxlr-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, home, custom) = (root.join("utility"), root.join("home"), root.join("custom-samples"));
        std::fs::create_dir_all(data.join("profiles")).unwrap();
        std::fs::write(data.join("profiles").join("Onyx.goxlr"), "p").unwrap();
        std::fs::create_dir_all(custom.join("A")).unwrap();
        std::fs::write(custom.join("A").join("x.wav"), "s").unwrap();
        let settings = root.join("settings.json");
        let json = serde_json::json!({ "samples_directory": custom, "logs_directory": "C:/elsewhere", "show_tray_icon": true });
        std::fs::write(&settings, json.to_string()).unwrap();

        adopt(&settings, &data, &home).unwrap();
        assert!(home.join("profiles").join("Onyx.goxlr").exists());
        assert!(home.join("samples").join("A").join("x.wav").exists());
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap()).unwrap();
        assert!(written["samples_directory"].is_null() && written["logs_directory"].is_null());
        assert_eq!(written["show_tray_icon"], true);

        std::fs::write(home.join("profiles").join("Onyx.goxlr"), "changed").unwrap();
        std::fs::write(data.join("profiles").join("New.goxlr"), "n").unwrap();
        adopt(&settings, &data, &home).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("profiles").join("Onyx.goxlr")).unwrap(), "changed");
        assert!(!home.join("profiles").join("New.goxlr").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sorts_the_official_apps_files_by_type() {
        let root = std::env::temp_dir().join(format!("goxlr-official-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (official, home) = (root.join("GoXLR"), root.join("home"));
        for (path, text) in [
            ("Profiles/Stream.goxlr", "p"),
            ("Mic Profiles/SM7B.goxlrMicProfile", "m"),
            ("Presets/Robot.preset", "e"),
            ("Samples/Recorded/clip.wav", "s"),
            ("Icons/logo.png", "i"),
            ("notes.txt", "x"),
        ] {
            let file = official.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        std::fs::create_dir_all(home.join("profiles")).unwrap();
        std::fs::write(home.join("profiles").join("Stream.goxlr"), "kept").unwrap();

        adopt_official(&official, &home).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("profiles").join("Stream.goxlr")).unwrap(), "kept");
        assert!(home.join("mic-profiles").join("SM7B.goxlrMicProfile").exists());
        assert!(home.join("presets").join("Robot.preset").exists());
        assert!(home.join("samples").join("Recorded").join("clip.wav").exists());
        assert!(home.join("icons").join("logo.png").exists());
        assert!(!home.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_copy_still_imports_the_utility_settings() {
        let root = std::env::temp_dir().join(format!("goxlr-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, home) = (root.join("utility"), root.join("home"));
        for folder in ["profiles", "presets"] {
            std::fs::create_dir_all(data.join(folder)).unwrap();
            std::fs::write(data.join(folder).join("x"), "x").unwrap();
        }
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("profiles"), "not a folder").unwrap();
        let settings = root.join("settings.json");
        std::fs::write(&settings, r#"{"show_tray_icon":false}"#).unwrap();

        adopt(&settings, &data, &home).unwrap();
        assert!(home.join("presets").join("x").exists());
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap()).unwrap();
        assert_eq!(written["show_tray_icon"], false);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_extensions_the_library_lists_are_copied() {
        assert_eq!(official_folder("SM7B.goxlrMicProfile"), Some("mic-profiles"));
        assert_eq!(official_folder("Kick.wav"), Some("samples"));
        for name in ["Kick.WAV", "logo.PNG", "Stream.GOXLR", "SM7B.goxlrmicprofile"] {
            assert_eq!(official_folder(name), None, "{name}");
        }
    }

    #[test]
    fn defaults_fill_imported_folders_without_replacing_files() {
        let home = std::env::temp_dir().join(format!("goxlr-defaults-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("profiles")).unwrap();
        std::fs::write(home.join("profiles").join("Default.goxlr"), "mine").unwrap();

        add_defaults(&home);
        assert_eq!(std::fs::read_to_string(home.join("profiles").join("Default.goxlr")).unwrap(), "mine");
        assert!(home.join("profiles").join("Sleep.goxlr").exists());
        assert!(!home.join("presets").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
