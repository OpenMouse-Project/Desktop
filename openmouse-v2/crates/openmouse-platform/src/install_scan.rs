use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledGame {
    pub name: String,
    pub source: String,
    pub install_path: PathBuf,
    pub exe_rel: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomGame {
    pub name: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub exe: Option<String>,
}

pub fn safe_relative(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\0') { return false; }
    if rel.starts_with('/') || rel.starts_with('\\') { return false; }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() { return false; }
    for part in rel.split(['/', '\\']) {
        if part == ".." { return false; }
    }
    !Path::new(rel).components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

fn kv_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split('"').filter(|s| !s.trim().is_empty());
        let k = parts.next()?.trim();
        if k == key {
            return parts.next().map(|s| s.to_string());
        }
    }
    None
}

pub fn steam_library_paths(steam_root: &Path) -> Vec<PathBuf> {
    let mut paths = vec![steam_root.to_path_buf()];
    let vdf = steam_root.join("steamapps/libraryfolders.vdf");
    if let Ok(text) = fs::read_to_string(&vdf) {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                let v = rest.trim().trim_start_matches('"');
                if let Some(end) = v.find('"') {
                    let p = &v[..end];
                    if !p.is_empty() { paths.push(PathBuf::from(p.replace("\\\\", "\\"))); }
                }
            }
        }
    }
    paths.dedup();
    paths
}

pub fn scan_steam(steam_root: &Path) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    for lib in steam_library_paths(steam_root) {
        let apps = lib.join("steamapps");
        for acf in read_dir_sorted(&apps) {
            let name = acf.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") { continue; }
            let Ok(text) = fs::read_to_string(&acf) else { continue };
            let game_name = kv_value(&text, "name").unwrap_or_else(|| name.clone());
            let installdir = kv_value(&text, "installdir").unwrap_or_default();
            let install_path = apps.join("common").join(&installdir);
            out.push(InstalledGame { name: game_name, source: "steam".into(), install_path, exe_rel: None });
        }
    }
    out
}

pub fn scan_epic(epic_root: &Path) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    for item in read_dir_sorted(epic_root) {
        if item.extension().map(|e| e != "item").unwrap_or(true) { continue; }
        let Ok(text) = fs::read_to_string(&item) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let name = v.get("DisplayName").and_then(|x| x.as_str()).unwrap_or("Epic game").to_string();
        let loc = v.get("InstallLocation").and_then(|x| x.as_str()).unwrap_or_default();
        out.push(InstalledGame { name, source: "epic".into(), install_path: PathBuf::from(loc), exe_rel: None });
    }
    out
}

fn find_product_paths(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, val) in m {
                if k == "product_install_full_path" {
                    if let Some(s) = val.as_str() { out.push(s.to_string()); }
                }
                find_product_paths(val, out);
            }
        }
        serde_json::Value::Array(a) => { for x in a { find_product_paths(x, out); } }
        _ => {}
    }
}

pub fn scan_riot(riot_root: &Path) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    for f in read_dir_sorted(riot_root) {
        if f.extension().map(|e| e != "json").unwrap_or(true) { continue; }
        let Ok(text) = fs::read_to_string(&f) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let mut paths = Vec::new();
        find_product_paths(&v, &mut paths);
        for p in paths {
            let path = PathBuf::from(&p);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Riot game".into());
            out.push(InstalledGame { name, source: "riot".into(), install_path: path, exe_rel: None });
        }
    }
    out
}

pub fn scan_custom(custom_file: &Path) -> Vec<InstalledGame> {
    let Ok(text) = fs::read_to_string(custom_file) else { return Vec::new() };
    let Ok(list) = serde_json::from_str::<Vec<CustomGame>>(&text) else { return Vec::new() };
    list.into_iter().map(|g| {
        let raw_path = g.path.clone().unwrap_or_default();
        let exe_rel = g.exe.clone().filter(|e| safe_relative(e));
        InstalledGame { name: g.name, source: "custom".into(), install_path: PathBuf::from(raw_path), exe_rel }
    }).collect()
}

pub fn scan_all(steam_root: &Path, epic_root: &Path, riot_root: &Path, custom_file: &Path) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    out.extend(scan_steam(steam_root));
    out.extend(scan_epic(epic_root));
    out.extend(scan_riot(riot_root));
    out.extend(scan_custom(custom_file));
    let mut seen: BTreeMap<String, ()> = BTreeMap::new();
    out.retain(|g| seen.insert(format!("{}|{}", g.source, g.name.to_lowercase()), ()).is_none());
    out
}

pub fn steam_default_root() -> PathBuf {
    #[cfg(target_os = "linux")]
    { PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/Steam") }
    #[cfg(target_os = "macos")]
    { PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Application Support/Steam") }
    #[cfg(windows)]
    { PathBuf::from(r"C:\Program Files (x86)\Steam") }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    { PathBuf::from(".steam") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-scan-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }
    #[test]
    fn install_scan_safe_relative() {
        assert!(safe_relative("bin/game.exe"));
        assert!(safe_relative("game.exe"));
        assert!(!safe_relative("../evil.exe"));
        assert!(!safe_relative("bin/../../evil.exe"));
        assert!(!safe_relative("/abs/game.exe"));
        assert!(!safe_relative("\\abs\\game.exe"));
        assert!(!safe_relative("C:\\game.exe"));
        assert!(!safe_relative(""));
        assert!(!safe_relative("a\0b.exe"));
    }
    #[test]
    fn install_scan_steam_fixture() {
        let dir = tempdir("steam");
        let apps = dir.join("steamapps");
        fs::create_dir_all(apps.join("common/GameOne")).expect("mkdir");
        fs::write(apps.join("libraryfolders.vdf"), format!("\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\"\t\"{}\"\n}}\n}}\n", dir.display())).expect("vdf");
        fs::write(apps.join("appmanifest_123.acf"), "\"AppState\"\n{\n\"appid\"\t\"123\"\n\"name\"\t\"Game One\"\n\"installdir\"\t\"GameOne\"\n}\n").expect("acf");
        let games = scan_steam(&dir);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "Game One");
        assert_eq!(games[0].source, "steam");
        assert!(games[0].install_path.ends_with("common/GameOne"));
    }
    #[test]
    fn install_scan_epic_riot_custom_fixtures() {
        let dir = tempdir("mix");
        fs::write(dir.join("game.item"), "{\"DisplayName\":\"Epic Game\",\"InstallLocation\":\"C:/Games/Epic\"}").expect("item");
        let epic = scan_epic(&dir);
        assert_eq!(epic.len(), 1);
        assert_eq!(epic[0].name, "Epic Game");
        fs::write(dir.join("RiotClientInstalls.json"), "{\"rc_default\":\"x\",\"artifacts\":{\"lol\":{\"product_install_full_path\":\"C:/Riot/League\"}}}").expect("riot");
        let riot = scan_riot(&dir);
        assert_eq!(riot.len(), 1);
        assert_eq!(riot[0].source, "riot");
        fs::write(dir.join("custom-games.json"), "[{\"name\":\"Mine\",\"path\":\"/games/mine\",\"exe\":\"bin/mine.exe\"},{\"name\":\"Bad\",\"path\":\"/games/bad\",\"exe\":\"../evil.exe\"}]").expect("custom");
        let custom = scan_custom(&dir.join("custom-games.json"));
        assert_eq!(custom.len(), 2);
        assert_eq!(custom[0].exe_rel.as_deref(), Some("bin/mine.exe"));
        assert_eq!(custom[1].exe_rel, None);
    }
    #[test]
    fn install_scan_missing_dirs_empty() {
        let dir = tempdir("empty");
        assert!(scan_steam(&dir.join("nope")).is_empty());
        assert!(scan_epic(&dir.join("nope")).is_empty());
        assert!(scan_custom(&dir.join("nope.json")).is_empty());
    }
}
