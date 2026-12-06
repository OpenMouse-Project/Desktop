//! Secondary sends "show\n"; primary replies "ok <pid>\n" then "ready\n".

use interprocess::TryClone as _;
#[cfg(windows)]
use interprocess::local_socket::{GenericNamespaced, ToNsName};
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Name, Stream, ToFsName, prelude::*};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub const MAX_CLIENTS: usize = 8;
pub const MAX_LINE: usize = 64;
pub const MAX_STATUS_LINE: usize = 4096;
pub const STEP_TIMEOUT: Duration = Duration::from_secs(1);
pub const CONNECT_WINDOW: Duration = Duration::from_secs(2);
pub const CONNECT_RETRY: Duration = Duration::from_millis(100);

fn socket_name(dir: &Path) -> Result<Name<'static>, String> {
    #[cfg(unix)]
    {
        let path = dir.join("instance.sock").to_string_lossy().into_owned();
        path.as_str().to_fs_name::<GenericFilePath>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        "openmouse-desktop".to_ns_name::<GenericNamespaced>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = dir;
        Err("local sockets unsupported on this platform".into())
    }
}

pub enum InstanceRole {
    Primary(PrimaryInstance),
    Secondary { woken: bool },
}

pub struct PrimaryInstance {
    _lock: File,
    dir: PathBuf,
    requests: Arc<AtomicUsize>,
}

impl PrimaryInstance {
    pub fn show_requests(&self) -> usize { self.requests.load(Ordering::SeqCst) }
    pub fn dir(&self) -> &Path { &self.dir }
}

/// Cross-process advisory lock naming the single process allowed to open
/// HID devices. Held for the owner's lifetime; released on drop/process exit.
#[allow(dead_code)] // field held only for the advisory-lock side effect
pub struct HidOwnerLock(File);

impl HidOwnerLock {
    /// `Ok(Some)` acquired, `Ok(None)` another process holds it,
    /// `Err` the lock file could not be opened/locked.
    pub fn try_acquire(dir: &Path) -> std::io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let file = OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("hid-owner.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }
}

fn read_line_capped_n<R: Read>(reader: &mut R, cap: usize) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 1];
    loop {
        if bytes.len() >= cap { break; }
        let n = reader.read(&mut buf)?;
        if n == 0 { break; }
        bytes.push(buf[0]);
        if buf[0] == b'\n' { break; }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_line_capped<R: Read>(reader: &mut R) -> std::io::Result<String> {
    read_line_capped_n(reader, MAX_LINE)
}

fn read_line_timed_n<R: Read + Send + 'static>(mut reader: R, cap: usize, timeout: Duration) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_line_capped_n(&mut reader, cap));
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(s)) => Ok(s),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timeout reading line".into()),
    }
}

fn read_line_timed<R: Read + Send + 'static>(reader: R) -> Result<String, String> {
    read_line_timed_n(reader, MAX_LINE, STEP_TIMEOUT)
}

static STATUS_PROVIDER: std::sync::OnceLock<Arc<dyn Fn() -> String + Send + Sync>> = std::sync::OnceLock::new();

pub fn set_status_provider(f: Arc<dyn Fn() -> String + Send + Sync>) {
    let _ = STATUS_PROVIDER.set(f);
}

fn current_status_json() -> String {
    let raw = match STATUS_PROVIDER.get() {
        Some(f) => f(),
        None => "{\"connected\":false}".to_string(),
    };
    let one_line: String = raw.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    one_line.chars().take(MAX_STATUS_LINE).collect()
}

pub fn query_status(timeout: Duration) -> Option<String> {
    let name = socket_name(&default_dir()).ok()?;
    let mut stream = Stream::connect(name).ok()?;
    stream.write_all(b"status\n").ok()?;
    let cloned = stream.try_clone().ok()?;
    let line = read_line_timed_n(cloned, MAX_STATUS_LINE, timeout).ok()?;
    let trimmed = line.trim();
    if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
}

pub fn stream_status(mut on_line: impl FnMut(&str)) -> std::io::Result<()> {
    let name = socket_name(&default_dir()).map_err(std::io::Error::other)?;
    let mut stream = Stream::connect(name)?;
    stream.write_all(b"subscribe\n")?;
    loop {
        let line = read_line_capped_n(&mut stream, MAX_STATUS_LINE)?;
        if line.is_empty() { return Ok(()); }
        on_line(line.trim_end_matches(['\n', '\r']));
    }
}
fn handle_client(mut stream: Stream, pid: u32, requests: Arc<AtomicUsize>) {
    let line = read_line_capped(&mut stream).unwrap_or_default();
    match line.trim() {
        "show" => {
            requests.fetch_add(1, Ordering::SeqCst);
            let _ = stream.write_all(format!("ok {pid}\n").as_bytes());
            let _ = stream.write_all(b"ready\n");
            let _ = stream.flush();
        }
        "status" => {
            let json = current_status_json();
            let _ = stream.write_all(json.as_bytes());
            let _ = stream.write_all(b"\n");
            let _ = stream.flush();
        }
        "subscribe" => {
            let mut last = String::new();
            loop {
                let cur = current_status_json();
                if cur != last {
                    if stream.write_all(cur.as_bytes()).is_err() { break; }
                    if stream.write_all(b"\n").is_err() { break; }
                    if stream.flush().is_err() { break; }
                    last = cur;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        _ => {}
    }
}

fn become_primary(dir: &Path) -> Result<PrimaryInstance, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock_path = dir.join("instance.lock");
    let lock = OpenOptions::new().write(true).create_new(true).open(&lock_path)
        .map_err(|e| format!("instance lock: {e}"))?;
    let name = socket_name(dir)?;
    let listener = ListenerOptions::new()
        .name(name)
        .try_overwrite(true)
        .create_sync()
        .map_err(|e| e.to_string())?;
    let requests = Arc::new(AtomicUsize::new(0));
    let pid = std::process::id();
    {
        let requests = requests.clone();
        let active = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new().name("openmouse-single-instance".into()).spawn(move || {
            for conn in listener.incoming() {
                let Ok(stream) = conn else { continue };
                if active.load(Ordering::SeqCst) >= MAX_CLIENTS { drop(stream); continue; }
                active.fetch_add(1, Ordering::SeqCst);
                let requests = requests.clone();
                let active = active.clone();
                std::thread::spawn(move || {
                    handle_client(stream, pid, requests);
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
        }).map_err(|e| e.to_string())?;
    }
    Ok(PrimaryInstance { _lock: lock, dir: dir.to_path_buf(), requests })
}

fn try_wake(dir: &Path) -> Result<bool, String> {
    let name = socket_name(dir)?;
    let deadline = Instant::now() + CONNECT_WINDOW;
    loop {
        match Stream::connect(name.clone()) {
            Ok(mut stream) => {
                stream.write_all(b"show\n").map_err(|e| e.to_string())?;
                let line1 = read_line_timed(stream.try_clone().map_err(|e| e.to_string())?)?;
                if !line1.trim().starts_with("ok ") {
                    return Err(format!("unexpected wake reply: {line1:?}"));
                }
                let line2 = read_line_timed(stream)?;
                if line2.trim() != "ready" {
                    return Err(format!("unexpected wake reply: {line2:?}"));
                }
                return Ok(true);
            }
            Err(_) => {
                if Instant::now() >= deadline { return Ok(false); }
                std::thread::sleep(CONNECT_RETRY);
            }
        }
    }
}

pub fn acquire(dir: &Path, autostart: bool) -> Result<InstanceRole, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock_path = dir.join("instance.lock");
    if lock_path.exists() {
        if autostart {
            return Ok(InstanceRole::Secondary { woken: false });
        }
        match try_wake(dir) {
            Ok(true) => return Ok(InstanceRole::Secondary { woken: true }),
            Ok(false) => {
                let _ = fs::remove_file(&lock_path);
                #[cfg(unix)]
                { let _ = fs::remove_file(dir.join("instance.sock")); }
            }
            Err(e) => return Err(e),
        }
    }
    become_primary(dir).map(InstanceRole::Primary)
}

pub fn default_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_RUNTIME_DIR") {
        if !x.is_empty() { return PathBuf::from(x).join("openmouse"); }
    }
    std::env::temp_dir().join("openmouse")
}

#[cfg(test)]
mod single_instance_tests {
    use super::*;
    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-instance-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }
    #[test]
    fn single_instance_primary_then_secondary_wakes() {
        let dir = tempdir("wake");
        let primary = match acquire(&dir, false) {
            Ok(InstanceRole::Primary(p)) => p,
            Ok(InstanceRole::Secondary { .. }) => panic!("expected primary"),
            Err(e) => panic!("acquire: {e}"),
        };
        match acquire(&dir, false) {
            Ok(InstanceRole::Secondary { woken }) => assert!(woken),
            Ok(InstanceRole::Primary(_)) => panic!("expected secondary"),
            Err(e) => panic!("second acquire: {e}"),
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while primary.show_requests() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(primary.show_requests(), 1);
    }
    #[test]
    fn single_instance_autostart_secondary_does_not_wake() {
        let dir = tempdir("autostart");
        let primary = match acquire(&dir, false) {
            Ok(InstanceRole::Primary(p)) => p,
            other => match other { Ok(InstanceRole::Secondary { .. }) => panic!("expected primary"), Ok(InstanceRole::Primary(_)) => panic!("expected primary"), Err(e) => panic!("acquire: {e}") },
        };
        match acquire(&dir, true) {
            Ok(InstanceRole::Secondary { woken }) => assert!(!woken),
            Ok(InstanceRole::Primary(_)) => panic!("expected secondary"),
            Err(e) => panic!("autostart acquire: {e}"),
        }
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(primary.show_requests(), 0);
    }
    #[test]
    fn single_instance_status_and_subscribe_roundtrip() {
        let state = Arc::new(std::sync::Mutex::new(
            "{\"connected\":false}".to_string(),
        ));
        let st = state.clone();
        set_status_provider(Arc::new(move || {
            st.lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }));
        let base = tempdir("status");
        std::env::set_var("XDG_RUNTIME_DIR", &base);
        let dir = base.join("openmouse");
        let _primary = match acquire(&dir, false) {
            Ok(InstanceRole::Primary(p)) => p,
            Ok(InstanceRole::Secondary { .. }) => panic!("expected primary"),
            Err(e) => panic!("acquire: {e}"),
        };
        let q = query_status(Duration::from_secs(2)).expect("status reply");
        assert!(q.contains("\"connected\":false"), "{q}");
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let _ = stream_status(|line| {
                let _ = tx.send(line.to_string());
            });
        });
        let first = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("first subscribe line");
        assert!(first.contains("connected"), "{first}");
        *state.lock().unwrap_or_else(|e| e.into_inner()) =
            "{\"connected\":true,\"dpi\":1600}".to_string();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut got_update = false;
        while Instant::now() < deadline {
            if let Ok(l) = rx.recv_timeout(Duration::from_millis(500)) {
                if l.contains("1600") {
                    got_update = true;
                    break;
                }
            }
        }
        assert!(got_update, "subscribe pushed updated snapshot");
    }
    #[test]
    fn hid_owner_lock_excludes_second_handle_until_drop() {
        let dir = std::env::temp_dir().join(format!("openmouse-hidowner-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let first = HidOwnerLock::try_acquire(&dir).expect("first acquire").expect("first lock held");
        assert!(HidOwnerLock::try_acquire(&dir).expect("second acquire").is_none());
        drop(first);
        let third = HidOwnerLock::try_acquire(&dir).expect("third acquire");
        assert!(third.is_some());
        drop(third);
        let _ = fs::remove_dir_all(&dir);
    }
}
