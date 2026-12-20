#[cfg(test)]
use super::player::{Mode, Step};
use super::TakeoverMacro;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SavedMacro {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub name: String,
    #[serde(flatten)]
    pub body: TakeoverMacro,
}

#[derive(Serialize, Deserialize, Default)]
struct Contents {
    #[serde(default)]
    list: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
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
    older_ran: bool,
}

fn shared_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("shared-macros.json"))
}

pub fn changed_at() -> Option<std::time::SystemTime> {
    std::fs::metadata(shared_path()?).ok()?.modified().ok()
}

impl Library {
    pub fn load() -> Self {
        Self::read(shared_path())
    }

    pub fn read(path: Option<PathBuf>) -> Self {
        let changed = |path: &PathBuf| std::fs::metadata(path).ok()?.modified().ok();
        let old = path.as_ref().map(|path| path.with_file_name("macro-library.json")).filter(|old| old.exists());
        let older_ran = old.as_ref().and_then(changed) > path.as_ref().and_then(changed);
        let mut library = Library { path, contents: Contents::default(), older_ran };
        library.refresh();
        if let Some(old) = old.filter(|_| !library.contents.moved).and_then(|old| crate::settings::read_json(&old)) {
            library.take_over(old);
        }
        library
    }

    fn take_over(&mut self, old: Contents) {
        let contents = &mut self.contents;
        let base = contents.macros.iter().map(|m| m.id).fold(contents.last_id, u64::max);
        let mut numbers = BTreeMap::new();
        for m in old.macros {
            let twin = contents.macros.iter().find(|listed| listed.name == m.name && listed.body == m.body).map(|listed| listed.id);
            numbers.insert(m.id, twin.unwrap_or(base + m.id));
            if twin.is_none() {
                contents.macros.push(SavedMacro { id: base + m.id, ..m });
            }
        }
        for (place, id) in old.used {
            if let Some(id) = numbers.get(&id) {
                contents.used.entry(place).or_insert(*id);
            }
        }
        contents.last_id = base + old.last_id;
        contents.moved = true;
        self.older_ran = true;
        self.save();
    }

    pub fn take_older_ran(&mut self) -> bool {
        std::mem::take(&mut self.older_ran)
    }

    pub fn refresh(&mut self) {
        let fresh = self.path.as_deref().filter(|path| path.exists()).and_then(crate::settings::read_json);
        if let Some(fresh) = fresh {
            self.contents = fresh;
        }
    }

    pub fn used(&self) -> impl Iterator<Item = (&String, &SavedMacro)> {
        self.contents.used.iter().filter_map(|(place, id)| Some((place, self.get(*id)?)))
    }

    pub fn macros(&self) -> &[SavedMacro] {
        &self.contents.macros
    }

    pub fn get(&self, id: u64) -> Option<&SavedMacro> {
        self.contents.macros.iter().find(|m| m.id == id)
    }

    pub fn put(&mut self, id: Option<u64>, name: &str, body: TakeoverMacro) -> u64 {
        self.refresh();
        let macros = &mut self.contents.macros;
        let id = match id.and_then(|id| macros.iter_mut().find(|m| m.id == id)) {
            Some(existing) => {
                existing.name = name.to_string();
                existing.body = body;
                existing.id
            }
            None => {
                let id = macros.iter().map(|m| m.id).fold(self.contents.last_id, u64::max) + 1;
                self.contents.last_id = id;
                macros.push(SavedMacro { id, uid: None, name: name.to_string(), body });
                id
            }
        };
        self.save();
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.refresh();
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
        self.refresh();
        if let Some(old) = without_sector(place) {
            self.contents.used.remove(&old);
        }
        match id {
            Some(id) => self.contents.used.insert(place.to_string(), id),
            None => self.contents.used.remove(place),
        };
        self.save();
    }

    fn save(&mut self) {
        self.contents.list.get_or_insert_with(|| std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos().to_string());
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
        assert_eq!(again.macros(), &[SavedMacro { id, uid: None, name: "Reload".into(), body: steps("R") }]);
        assert_eq!(again.used_on("mouse/3"), Some(id));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_macro_bridge_added_meanwhile_survives_a_save_and_keeps_its_web_id() {
        let path = temp("shared");
        let mut lib = Library::read(Some(path.clone()));
        let mine = lib.put(None, "Mine", steps("A"));
        let mut file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut web = file["macros"][0].clone();
        (web["id"], web["uid"], web["name"]) = (2.into(), "web-1".into(), "Web".into());
        file["macros"].as_array_mut().unwrap().push(web);
        file["last_id"] = 2.into();
        std::fs::write(&path, file.to_string()).unwrap();
        lib.set_used("mouse/8", Some(mine));
        assert_eq!(lib.put(None, "Next", steps("C")), 3);
        lib.put(Some(2), "Web", steps("D"));
        let again = Library::read(Some(path.clone()));
        let names: Vec<_> = again.macros().iter().map(|m| (m.id, m.uid.as_deref(), m.name.as_str())).collect();
        assert_eq!(names, [(1, None, "Mine"), (2, Some("web-1"), "Web"), (3, None, "Next")]);
        assert_eq!((again.get(2).map(|m| m.body.clone()), again.used_on("mouse/8")), (Some(steps("D")), Some(mine)));
        std::fs::remove_file(&path).unwrap();
        lib.refresh();
        assert_eq!(lib.macros().len(), 3);
    }

    #[test]
    fn the_list_of_an_older_desktop_moves_to_its_own_file_once() {
        let dir = temp("moved").with_extension("");
        std::fs::create_dir_all(&dir).unwrap();
        let (path, old) = (dir.join("shared-macros.json"), dir.join("macro-library.json"));
        std::fs::write(&old, r#"{"used":{"mouse/3":1},"macros":[{"id":1,"name":"Old","mode":"once","steps":[{"key":"A","down":true,"delay":0},{"key":"A","down":false,"delay":20}]}]}"#).unwrap();
        let before = std::fs::read_to_string(&old).unwrap();
        let moved = Library::read(Some(path.clone()));
        assert_eq!(moved.name_on("mouse/3").as_deref(), Some("Old"));
        let body = moved.get(1).unwrap().body.clone();
        let file = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let first = file();
        assert_eq!((first["macros"][0]["delays"].as_str(), first["list"].is_string()), (Some("after"), true));
        let mut again = Library::read(Some(path.clone()));
        assert_eq!((again.get(1).map(|m| &m.body), file()), (Some(&body), first));
        again.remove(1);
        assert!(Library::read(Some(path.clone())).macros().is_empty());
        let web = r#"{"list":"1","macros":[{"id":1,"uid":"web-1","name":"Web","mode":"once","delays":"after","steps":[]},{"id":2,"uid":"web-2","name":"Old","mode":"once","delays":"after","steps":[{"key":"A","down":true,"delay":20},{"key":"A","down":false,"delay":0}]}],"last_id":2}"#;
        std::fs::write(&path, web).unwrap();
        std::fs::write(&old, before.replace(r#""macros":["#, r#""last_id":4,"macros":[{"id":4,"name":"Mine","mode":"once","steps":[]},"#)).unwrap();
        let both = Library::read(Some(path.clone()));
        assert_eq!(both.macros().iter().map(|m| (m.id, m.name.as_str())).collect::<Vec<_>>(), [(1, "Web"), (2, "Old"), (6, "Mine")]);
        assert_eq!(both.used_on("mouse/3"), Some(2));
        std::fs::write(&old, &before).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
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
