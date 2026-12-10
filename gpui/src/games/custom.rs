//! Games and apps the user added themselves, so they can have device profiles
//! too. Like catalog games they are recognised by executable name while running.
//!
//! Saved in `<config dir>/openmouse/custom-games.json`: a name and an
//! executable file name for each. No folder paths are kept.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Game;

const ID_PREFIX: &str = "custom-";
/// Longest name kept; cards show two short lines.
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub executable: String,
}

impl Entry {
    pub fn to_game(&self) -> Game {
        Game {
            id: self.id.clone(),
            name: self.name.clone(),
            artwork: None,
            steam_app_id: None,
            epic_id: None,
            riot_id: None,
            executables: vec![self.executable.clone()],
            // The user pointed at it, so it is here.
            installed: true,
            running: false,
            custom: true,
            discovered: false,
            install_dir: None,
        }
    }
}

/// Where a custom entry's icon is kept.
pub fn icon_path(id: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("custom-icons").join(format!("{id}.png")))
}

/// Why a picked file cannot be added.
#[derive(Debug, PartialEq, Eq)]
pub enum AddError {
    /// Not something that runs as a program here.
    NotAProgram,
    /// Another entry already watches this executable; its id.
    AlreadyListed(String),
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("custom-games.json"))
}

/// The saved entries; none if there are none or the file cannot be read.
pub fn load() -> Vec<Entry> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(entries: &[Entry]) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("no settings folder"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(entries).map_err(std::io::Error::other)?;
    // Written beside and renamed, so an interrupted save keeps the old list.
    let temporary = path.with_extension("json.part");
    std::fs::write(&temporary, text)?;
    std::fs::rename(temporary, path)
}

/// The executable a picked file runs as. On macOS an app is a folder holding it.
fn executable_of(picked: &Path, windows: bool) -> Option<String> {
    let file_name = picked.file_name()?.to_str()?;
    let extension = picked.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if windows {
        return extension.eq_ignore_ascii_case("exe").then(|| file_name.to_string());
    }
    if extension.eq_ignore_ascii_case("app") {
        let stem = picked.file_stem()?.to_str()?;
        let mut inside: Vec<String> = std::fs::read_dir(picked.join("Contents/MacOS"))
            .ok()?
            .flatten()
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        inside.sort();
        let named = inside.iter().position(|name| name.eq_ignore_ascii_case(stem)).unwrap_or(0);
        return (!inside.is_empty()).then(|| inside.swap_remove(named));
    }
    picked.is_file().then(|| file_name.to_string())
}

/// A name to start with, from the file's: `elden_ring.exe` becomes `Elden ring`.
fn name_of(picked: &Path) -> String {
    let stem = picked.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let spaced = stem.replace(['_', '-'], " ");
    let name = clean_name(&spaced).unwrap_or_else(|| "My app".to_string());
    if name.chars().any(char::is_uppercase) {
        return name;
    }
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or(name)
}

/// A typed name, tidied; `None` if nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    let tidy = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = tidy.chars().take(MAX_NAME).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_string())
}

/// A new entry for a picked file. `games` is everything already listed.
pub fn entry_for(picked: &Path, games: &[Game], windows: bool) -> Result<Entry, AddError> {
    let executable = executable_of(picked, windows).ok_or(AddError::NotAProgram)?;
    let base = |name: &str| name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let wanted = base(&executable);
    if let Some(game) = games.iter().find(|g| g.executables.iter().any(|e| base(e) == wanted)) {
        return Err(AddError::AlreadyListed(game.id.clone()));
    }
    let slug: String = wanted
        .trim_end_matches(".exe")
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let mut id = format!("{ID_PREFIX}{slug}");
    let mut next = 2;
    while games.iter().any(|g| g.id == id) {
        id = format!("{ID_PREFIX}{slug}-{next}");
        next += 1;
    }
    Ok(Entry { id, name: name_of(picked), executable })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, games: &[Game]) -> Result<Entry, AddError> {
        entry_for(Path::new(path), games, true)
    }

    #[test]
    fn a_program_becomes_a_named_entry() {
        let added = entry("tools/elden_ring.EXE", &[]).unwrap();
        assert_eq!(added.id, "custom-elden-ring");
        assert_eq!(added.name, "Elden ring");
        assert_eq!(added.executable, "elden_ring.EXE");
        assert_eq!(entry("OBS.exe", &[]).unwrap().name, "OBS");
        let game = added.to_game();
        assert!(game.custom && game.installed && !game.running);
    }

    #[test]
    fn only_programs_and_only_once() {
        assert_eq!(entry("notes.txt", &[]), Err(AddError::NotAProgram));
        assert_eq!(entry("shortcut.lnk", &[]), Err(AddError::NotAProgram));
        let listed = crate::games::load_catalog();
        assert_eq!(
            entry("somewhere/CS2.exe", &listed),
            Err(AddError::AlreadyListed("counter-strike-2".into()))
        );
    }

    #[test]
    fn ids_stay_unique() {
        let mut other = entry("a.exe", &[]).unwrap().to_game();
        other.executables = vec!["different.exe".into()];
        assert_eq!(entry("a.exe", &[other]).unwrap().id, "custom-a-2");
    }

    #[test]
    fn names_are_tidied() {
        assert_eq!(clean_name("  My   Game \n"), Some("My Game".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(200)).unwrap().len(), MAX_NAME);
    }

    #[test]
    fn a_mac_app_is_matched_by_the_binary_inside_it() {
        let app = std::env::temp_dir().join(format!("openmouse-custom-{}/Cool Game.app", std::process::id()));
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        for name in ["Cool Game", "AA Helper"] {
            std::fs::write(app.join("Contents/MacOS").join(name), "").unwrap();
        }
        let added = entry_for(&app, &[], false).unwrap();
        assert_eq!((added.name.as_str(), added.executable.as_str()), ("Cool Game", "Cool Game"));
        std::fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }
}
