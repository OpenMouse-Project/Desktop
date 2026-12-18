#[cfg(test)]
use super::player::{Mode, Step};
use super::TakeoverMacro;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SavedMacro {
    pub id: u64,
    pub name: String,
    #[serde(flatten)]
    pub body: TakeoverMacro,
}

#[derive(Serialize, Deserialize, Default)]
struct Contents {
    #[serde(default)]
    macros: Vec<SavedMacro>,
    #[serde(default)]
    used: BTreeMap<String, u64>,
    #[serde(default)]
    last_id: u64,
}

pub fn without_sector(place: &str) -> Option<String> {
    let (rest, button) = place.rsplit_once('/')?;
    let (device, sector) = rest.rsplit_once('/')?;
    sector.parse::<u32>().ok().map(|_| format!("{device}/{button}"))
}

pub struct Library {
    path: Option<PathBuf>,
    contents: Contents,
}

impl Library {
    pub fn load() -> Self {
        Self::read(dirs::config_dir().map(|dir| dir.join("openmouse").join("macro-library.json")))
    }

    pub fn read(path: Option<PathBuf>) -> Self {
        let contents = path.as_deref().and_then(crate::settings::read_json).unwrap_or_default();
        Library { path, contents }
    }

    pub fn macros(&self) -> &[SavedMacro] {
        &self.contents.macros
    }

    pub fn get(&self, id: u64) -> Option<&SavedMacro> {
        self.contents.macros.iter().find(|m| m.id == id)
    }

    pub fn put(&mut self, id: Option<u64>, name: &str, body: TakeoverMacro) -> u64 {
        let macros = &mut self.contents.macros;
        let id = match id.and_then(|id| macros.iter_mut().find(|m| m.id == id)) {
            Some(existing) => {
                existing.name = name.to_string();
                existing.body = body;
                existing.id
            }
            None => {
                let id = macros.iter().map(|m| m.id).max().unwrap_or(0).max(self.contents.last_id) + 1;
                self.contents.last_id = id;
                macros.push(SavedMacro { id, name: name.to_string(), body });
                id
            }
        };
        self.save();
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.contents.macros.retain(|m| m.id != id);
        self.contents.used.retain(|_, used| *used != id);
        self.save();
    }

    pub fn used_on(&self, place: &str) -> Option<u64> {
        let used = &self.contents.used;
        used.get(place).or_else(|| used.get(&without_sector(place)?)).copied()
    }

    pub fn places(&self, id: u64) -> Vec<String> {
        self.contents.used.iter().filter(|(_, used)| **used == id).map(|(place, _)| place.clone()).collect()
    }

    pub fn name_on(&self, place: &str) -> Option<String> {
        self.get(self.used_on(place)?).map(|m| m.name.clone())
    }

    pub fn set_used(&mut self, place: &str, id: Option<u64>) {
        if let Some(old) = without_sector(place) {
            self.contents.used.remove(&old);
        }
        match id {
            Some(id) => self.contents.used.insert(place.to_string(), id),
            None => self.contents.used.remove(place),
        };
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.contents) {
            if let Err(error) = crate::settings::write_atomic(path, &text) {
                crate::logging::log(&format!("[macros] could not save the macro library: {error}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(key: &str) -> TakeoverMacro {
        let steps = vec![Step { key: key.into(), down: true, delay: 20 }, Step { key: key.into(), down: false, delay: 20 }];
        TakeoverMacro { steps, mode: Mode::Once, hold: vec![], release: vec![] }
    }

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("openmouse-library-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn a_button_names_the_macro_on_it_until_the_macro_is_deleted() {
        let mut lib = Library::read(Some(temp("name-on")));
        let id = lib.put(None, "Reload", steps("R"));
        lib.set_used("mouse/3", Some(id));
        assert_eq!(lib.name_on("mouse/3").as_deref(), Some("Reload"));
        assert_eq!(lib.name_on("mouse/4"), None);
        lib.remove(id);
        assert_eq!(lib.name_on("mouse/3"), None);
    }

    #[test]
    fn each_onboard_profile_names_its_own_macro_and_an_old_entry_is_replaced() {
        let path = temp("profiles");
        std::fs::write(&path, r#"{"macros":[],"used":{"046d:c54f/3":1,"046d:c54f/4":1,"game/046d:c54f/8":1},"last_id":1}"#).unwrap();
        let mut lib = Library::read(Some(path.clone()));
        let (one, two) = ("046d:c54f/1/3", "046d:c54f/2/3");
        assert_eq!((lib.used_on(one), lib.used_on(two)), (Some(1), Some(1)));
        lib.set_used(one, Some(5));
        assert_eq!((lib.used_on(one), lib.used_on(two)), (Some(5), None));
        lib.set_used(two, Some(6));
        assert_eq!((lib.used_on(one), lib.used_on(two)), (Some(5), Some(6)));
        lib.set_used(two, None);
        let again = Library::read(Some(path.clone()));
        assert_eq!((again.used_on(one), again.used_on(two)), (Some(5), None));
        assert_eq!(again.places(1), ["046d:c54f/4", "game/046d:c54f/8"]);
        assert_eq!(without_sector("game/046d:c54f/8"), None);
        assert_eq!(without_sector("046d:c54f/8"), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saved_macros_come_back_after_a_restart() {
        let path = temp("restart");
        let mut lib = Library::read(Some(path.clone()));
        let id = lib.put(None, "Reload", steps("R"));
        lib.set_used("mouse/3", Some(id));
        let again = Library::read(Some(path.clone()));
        assert_eq!(again.macros(), &[SavedMacro { id, name: "Reload".into(), body: steps("R") }]);
        assert_eq!(again.used_on("mouse/3"), Some(id));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn editing_keeps_the_id_and_new_ones_get_their_own() {
        let mut lib = Library::read(None);
        let first = lib.put(None, "A", steps("A"));
        let second = lib.put(None, "B", steps("B"));
        assert_ne!(first, second);
        assert_eq!(lib.put(Some(first), "A2", steps("C")), first);
        assert_eq!(lib.get(first).map(|m| m.name.as_str()), Some("A2"));
        assert_eq!(lib.macros().len(), 2);
    }

    #[test]
    fn deleting_a_macro_forgets_where_it_was_used() {
        let mut lib = Library::read(None);
        let id = lib.put(None, "A", steps("A"));
        lib.set_used("mouse/3", Some(id));
        lib.remove(id);
        assert!(lib.macros().is_empty());
        assert_eq!(lib.used_on("mouse/3"), None);
        let next = lib.put(None, "B", steps("B"));
        assert_ne!(next, id);
    }

    #[test]
    fn a_sequence_keeps_its_type_and_parts() {
        let path = temp("sequence");
        let mut lib = Library::read(Some(path.clone()));
        let body = TakeoverMacro { mode: Mode::Sequence, hold: steps("B").steps, release: steps("C").steps, ..steps("A") };
        let id = lib.put(None, "Seq", body.clone());
        assert_eq!(Library::read(Some(path.clone())).get(id).map(|m| m.body.clone()), Some(body));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn macros_saved_before_types_load_as_no_repeat() {
        let path = temp("old");
        std::fs::write(&path, r#"{"macros":[{"id":1,"name":"Old","steps":[{"key":"A","down":true,"delay":0}]}]}"#).unwrap();
        let lib = Library::read(Some(path.clone()));
        assert_eq!(lib.get(1).map(|m| m.body.mode), Some(Mode::Once));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_broken_file_starts_an_empty_library() {
        let path = temp("broken");
        std::fs::write(&path, "{nope").unwrap();
        assert!(Library::read(Some(path.clone())).macros().is_empty());
        let _ = std::fs::remove_file(path);
    }
}
