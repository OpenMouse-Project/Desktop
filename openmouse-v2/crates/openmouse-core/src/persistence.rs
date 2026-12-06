use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static WRITE_NONCE: AtomicU64 = AtomicU64::new(0);

fn temp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let nonce = WRITE_NONCE.fetch_add(1, Ordering::Relaxed);
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".{pid}.{nonce}.tmp"));
    PathBuf::from(s)
}

pub fn quarantine_path(path: &Path) -> PathBuf {
    let nonce = WRITE_NONCE.fetch_add(1, Ordering::Relaxed);
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".bad.{secs}.{nonce}"));
    PathBuf::from(s)
}

pub fn quarantine_file(path: &Path) -> Option<PathBuf> {
    let dst = quarantine_path(path);
    if fs::rename(path, &dst).is_ok() {
        Some(dst)
    } else {
        None
    }
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let tmp = temp_path(path);
    let attempt = (|| -> Result<(), String> {
        let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.write_all(b"\n").map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if attempt.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    attempt
}

pub fn read_json_checked<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    match serde_json::from_str::<T>(&text) {
        Ok(v) => Ok(v),
        Err(e) => {
            if let Some(_dst) = quarantine_file(path) {
                crate::logging::log_line(&format!("quarantined corrupt {}: {e}", path.display()));
            }
            Ok(T::default())
        }
    }
}

pub fn read_json_quarantine<T: DeserializeOwned + Default>(path: &Path) -> T {
    match read_json_checked(path) {
        Ok(v) => v,
        Err(e) => {
            crate::logging::log_line(&e);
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
        let entries = fs::read_dir(dir.join("nested")).expect("readdir");
        for e in entries.flatten() {
            assert!(!e.file_name().to_string_lossy().ends_with(".tmp"));
        }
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
        let entries = fs::read_dir(&dir).expect("readdir");
        let found_bad = entries.flatten().any(|e| e.file_name().to_string_lossy().contains(".bad."));
        assert!(found_bad);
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
        let entries = fs::read_dir(&dir).expect("readdir");
        for e in entries.flatten() {
            assert!(!e.file_name().to_string_lossy().contains(".tmp"));
        }
        assert!(!p.exists());
    }
    #[test]
    fn transient_os_error_returns_err_and_does_not_quarantine() {
        let dir = tempdir("transient");
        let p = dir.join("dir_as_file.json");
        fs::create_dir(&p).expect("create dir");
        let res = read_json_checked::<Cfg>(&p);
        assert!(res.is_err());
        assert!(p.is_dir());
        let entries = fs::read_dir(&dir).expect("readdir");
        let has_bad = entries.flatten().any(|e| e.file_name().to_string_lossy().contains(".bad."));
        assert!(!has_bad);
    }
}
