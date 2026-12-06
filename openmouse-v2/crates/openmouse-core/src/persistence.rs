use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn part_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}
fn bad_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".bad");
    PathBuf::from(s)
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let part = part_path(path);
    let attempt = (|| -> Result<(), String> {
        let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        let mut f = fs::File::create(&part).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.write_all(b"\n").map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(&part, path).map_err(|e| e.to_string())
    })();
    if attempt.is_err() { let _ = fs::remove_file(&part); }
    attempt
}

pub fn read_json_quarantine<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match fs::read_to_string(path) { Ok(t) => t, Err(_) => return T::default() };
    match serde_json::from_str::<T>(&text) {
        Ok(v) => v,
        Err(_) => {
            let _ = fs::rename(path, bad_path(path));
            T::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Cfg { a: u32 }
    impl Default for Cfg { fn default() -> Self { Self { a: 7 } } }

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-core-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }
    #[test]
    fn atomic_roundtrip() {
        let dir = tempdir("rt");
        let p = dir.join("nested/cfg.json");
        write_json_atomic(&p, &Cfg { a: 3 }).expect("write");
        assert_eq!(read_json_quarantine::<Cfg>(&p), Cfg { a: 3 });
        assert!(!part_path(&p).exists());
    }
    #[test]
    fn missing_is_default() {
        let dir = tempdir("missing");
        assert_eq!(read_json_quarantine::<Cfg>(&dir.join("nope.json")), Cfg::default());
    }
    #[test]
    fn corrupt_quarantined() {
        let dir = tempdir("bad");
        let p = dir.join("cfg.json");
        fs::write(&p, "{oops").expect("seed");
        assert_eq!(read_json_quarantine::<Cfg>(&p), Cfg::default());
        assert!(!p.exists());
        assert!(bad_path(&p).exists());
    }
    struct Unserializable;
    impl Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _s: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("boom"))
        }
    }
    #[test]
    fn part_removed_on_serialize_error() {
        let dir = tempdir("part");
        let p = dir.join("cfg.json");
        assert!(write_json_atomic(&p, &Unserializable).is_err());
        assert!(!part_path(&p).exists());
        assert!(!p.exists());
    }
}
