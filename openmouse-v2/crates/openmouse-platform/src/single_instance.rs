//! Secondary sends "show\n"; primary replies "ok <pid>\n" then "ready\n".

use interprocess::local_socket::{GenericFilePath, Name, Stream, ToFsName, prelude::*};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MAX_CLIENTS: usize = 8;
pub const MAX_LINE: usize = 64;
pub const MAX_STATUS_LINE: usize = 4096;
pub const STEP_TIMEOUT: Duration = Duration::from_secs(1);
pub const CONNECT_WINDOW: Duration = Duration::from_secs(2);
pub const CONNECT_RETRY: Duration = Duration::from_millis(100);

fn socket_name(dir: &Path, name: &str) -> Result<Name<'static>, String> {
    #[cfg(unix)]
    {
        let path = dir.join(format!("{name}.sock")).to_string_lossy().into_owned();
        path.as_str().to_fs_name::<GenericFilePath>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        let ns = format!("openmouse-{name}");
        ns.to_ns_name::<GenericNamespaced>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (dir, name);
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
    name: String,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl PrimaryInstance {
    pub fn show_requests(&self) -> usize { self.requests.load(Ordering::SeqCst) }
    pub fn dir(&self) -> &Path { &self.dir }
}

impl Drop for PrimaryInstance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        {
            let _ = fs::remove_file(self.dir.join(format!("{}.sock", self.name)));
        }
        // Non-blocking best-effort connect to unblock accept loop if waiting on accept
        if let Ok(name) = socket_name(&self.dir, &self.name) {
            let _ = Stream::connect(name);
        }
    }
}

/// Cross-process advisory lock naming the single process allowed to open
/// HID devices. Held for the owner's lifetime; released on drop/process exit.
#[allow(dead_code)] // field held only for the advisory-lock side effect
pub struct HidOwnerLock(openmouse_hid::HidOwnerGuard);

impl HidOwnerLock {
    /// `Ok(Some)` acquired, `Ok(None)` another process holds it,
    /// `Err` the lock file could not be opened/locked.
    pub fn try_acquire(dir: &Path) -> std::io::Result<Option<Self>> {
        openmouse_hid::HidOwnerGuard::try_acquire(dir).map(|opt| opt.map(Self))
    }

    pub fn describe_holder(dir: &Path) -> Option<String> {
        openmouse_hid::HidOwnerGuard::describe_holder(dir)
    }
}

pub struct ProcessLock(#[allow(dead_code)] File);

impl ProcessLock {
    pub fn try_acquire(dir: &Path, name: &str) -> std::io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(format!("{name}.lock")))?;
        match file.try_lock() {
            Ok(()) => {
                openmouse_hid::HidOwnerGuard::write_holder_metadata(&mut file);
                Ok(Some(Self(file)))
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }

    pub fn describe_holder(dir: &Path, name: &str) -> Option<String> {
        openmouse_hid::HidOwnerGuard::describe_lock_file(&dir.join(format!("{name}.lock")))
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

#[allow(dead_code)]
fn read_line_timed_n<R: Read>(reader: R, cap: usize, timeout: Duration) -> Result<String, String> {
    #[cfg(unix)]
    {
        let _ = reader;
        let _ = timeout;
        let _ = cap;
        Err("unix uses direct stream timeouts".into())
    }
    #[cfg(not(unix))]
    {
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
}

#[allow(dead_code)]
fn read_line_timed<R: Read>(reader: R) -> Result<String, String> {
    read_line_timed_n(reader, MAX_LINE, STEP_TIMEOUT)
}

static STATUS_PROVIDER: std::sync::OnceLock<Arc<dyn Fn() -> String + Send + Sync>> = std::sync::OnceLock::new();
static STATUS_NOTIFY: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();

fn status_notify() -> &'static (Mutex<u64>, Condvar) {
    STATUS_NOTIFY.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

pub fn notify_status_changed() {
    let (lock, cvar) = status_notify();
    if let Ok(mut count) = lock.lock() {
        *count = count.wrapping_add(1);
        cvar.notify_all();
    }
}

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
    let default_d = default_dir();
    #[cfg(unix)]
    {
        let path = default_d.join("instance.sock");
        let mut stream = std::os::unix::net::UnixStream::connect(path).ok()?;
        stream.set_read_timeout(Some(timeout)).ok()?;
        stream.set_write_timeout(Some(timeout)).ok()?;
        stream.write_all(b"status\n").ok()?;
        let line = read_line_capped_n(&mut stream, MAX_STATUS_LINE).ok()?;
        let trimmed = line.trim();
        if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
    }
    #[cfg(not(unix))]
    {
        let name = socket_name(&default_d, "instance").ok()?;
        let mut stream = Stream::connect(name).ok()?;
        stream.write_all(b"status\n").ok()?;
        let cloned = stream.try_clone().ok()?;
        let line = read_line_timed_n(cloned, MAX_STATUS_LINE, timeout).ok()?;
        let trimmed = line.trim();
        if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
    }
}

pub fn stream_status(mut on_line: impl FnMut(&str)) -> std::io::Result<()> {
    let default_d = default_dir();
    #[cfg(unix)]
    {
        let path = default_d.join("instance.sock");
        let mut stream = std::os::unix::net::UnixStream::connect(path)?;
        stream.write_all(b"subscribe\n")?;
        loop {
            let line = read_line_capped_n(&mut stream, MAX_STATUS_LINE)?;
            if line.is_empty() { return Ok(()); }
            on_line(line.trim_end_matches(['\n', '\r']));
        }
    }
    #[cfg(not(unix))]
    {
        let name = socket_name(&default_d, "instance").map_err(std::io::Error::other)?;
        let mut stream = Stream::connect(name)?;
        stream.write_all(b"subscribe\n")?;
        loop {
            let line = read_line_capped_n(&mut stream, MAX_STATUS_LINE)?;
            if line.is_empty() { return Ok(()); }
            on_line(line.trim_end_matches(['\n', '\r']));
        }
    }
}

fn handle_client<S: Read + Write>(mut stream: S, pid: u32, requests: Arc<AtomicUsize>, stop: Arc<AtomicBool>) {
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
            let mut last;
            // Send initial snapshot immediately
            let cur = current_status_json();
            if stream.write_all(cur.as_bytes()).is_err() { return; }
            if stream.write_all(b"\n").is_err() { return; }
            if stream.flush().is_err() { return; }
            last = cur.clone();

            let (lock, cvar) = status_notify();
            loop {
                if stop.load(Ordering::SeqCst) { break; }
                let cur = current_status_json();
                if cur != last {
                    if stream.write_all(cur.as_bytes()).is_err() { break; }
                    if stream.write_all(b"\n").is_err() { break; }
                    if stream.flush().is_err() { break; }
                    last = cur;
                }

                // Wait without holding the mutex during socket I/O above.
                let guard = match lock.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                let _ = cvar.wait_timeout(guard, Duration::from_millis(500));
            }
        }
        _ => {}
    }
}

pub fn acquire_named(dir: &Path, name: &str, autostart: bool) -> Result<InstanceRole, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{name}.lock")))
        .map_err(|e| format!("instance lock: {e}"))?;

    match lock_file.try_lock() {
        Ok(()) => {
            let _sock_name = socket_name(dir, name)?;
            #[cfg(unix)]
            let listener = {
                let _ = fs::remove_file(dir.join(format!("{name}.sock")));
                use std::os::unix::net::UnixListener;
                let l = UnixListener::bind(dir.join(format!("{name}.sock"))).map_err(|e| e.to_string())?;
                l.set_nonblocking(true).map_err(|e| e.to_string())?;
                l
            };

            #[cfg(not(unix))]
            let listener = ListenerOptions::new()
                .name(sock_name)
                .try_overwrite(true)
                .create_sync()
                .map_err(|e| e.to_string())?;
            let _ = listener;

            let requests = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let pid = std::process::id();

            #[cfg(unix)]
            {
                let requests_clone = requests.clone();
                let stop_clone = stop.clone();
                let dir_buf = dir.to_path_buf();
                let name_string = name.to_string();
                let active = Arc::new(AtomicUsize::new(0));

                std::thread::Builder::new().name("openmouse-single-instance-unix".into()).spawn(move || {
                    while !stop_clone.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((stream, _addr)) => {
                                if active.load(Ordering::SeqCst) >= MAX_CLIENTS {
                                    drop(stream);
                                    continue;
                                }
                                let _ = stream.set_read_timeout(Some(STEP_TIMEOUT));
                                let _ = stream.set_write_timeout(Some(STEP_TIMEOUT));
                                active.fetch_add(1, Ordering::SeqCst);
                                let reqs = requests_clone.clone();
                                let stp = stop_clone.clone();
                                let act = active.clone();
                                std::thread::spawn(move || {
                                    handle_client(stream, pid, reqs, stp);
                                    act.fetch_sub(1, Ordering::SeqCst);
                                });
                            }
                            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                                std::thread::sleep(Duration::from_millis(50));
                            }
                            Err(_) => {
                                if stop_clone.load(Ordering::SeqCst) { break; }
                                std::thread::sleep(Duration::from_millis(50));
                            }
                        }
                    }
                    let _ = fs::remove_file(dir_buf.join(format!("{name_string}.sock")));
                }).map_err(|e| e.to_string())?;
            }

            #[cfg(not(unix))]
            {
                let requests_clone = requests.clone();
                let stop_clone = stop.clone();
                let active = Arc::new(AtomicUsize::new(0));

                std::thread::Builder::new().name("openmouse-single-instance".into()).spawn(move || {
                    for conn in listener.incoming() {
                        if stop_clone.load(Ordering::SeqCst) { break; }
                        let Ok(mut stream) = conn else { continue };
                        if active.load(Ordering::SeqCst) >= MAX_CLIENTS { drop(stream); continue; }
                        let _ = stream.set_read_timeout(Some(STEP_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(STEP_TIMEOUT));
                        active.fetch_add(1, Ordering::SeqCst);
                        let reqs = requests_clone.clone();
                        let stp = stop_clone.clone();
                        let act = active.clone();
                        std::thread::spawn(move || {
                            handle_client(stream, pid, reqs, stp);
                            act.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                }).map_err(|e| e.to_string())?;
            }

            Ok(InstanceRole::Primary(PrimaryInstance {
                _lock: lock_file,
                dir: dir.to_path_buf(),
                name: name.to_string(),
                requests,
                stop,
            }))
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            if autostart {
                Ok(InstanceRole::Secondary { woken: false })
            } else {
                let woken = try_wake_named(dir, name)?;
                Ok(InstanceRole::Secondary { woken })
            }
        }
        Err(std::fs::TryLockError::Error(e)) => Err(format!("instance lock: {e}")),
    }
}

pub fn acquire(dir: &Path, autostart: bool) -> Result<InstanceRole, String> {
    acquire_named(dir, "instance", autostart)
}

fn try_wake_named(dir: &Path, name: &str) -> Result<bool, String> {
    let deadline = Instant::now() + CONNECT_WINDOW;
    loop {
        #[cfg(unix)]
        {
            let path = dir.join(format!("{name}.sock"));
            match std::os::unix::net::UnixStream::connect(&path) {
                Ok(mut stream) => {
                    let _ = stream.set_read_timeout(Some(STEP_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(STEP_TIMEOUT));
                    stream.write_all(b"show\n").map_err(|e| e.to_string())?;
                    let line1 = read_line_capped_n(&mut stream, MAX_LINE).map_err(|e| e.to_string())?;
                    if !line1.trim().starts_with("ok ") {
                        return Err(format!("unexpected wake reply: {line1:?}"));
                    }
                    let line2 = read_line_capped_n(&mut stream, MAX_LINE).map_err(|e| e.to_string())?;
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
        #[cfg(not(unix))]
        {
            let _sock_name = socket_name(dir, name)?;
            match Stream::connect(sock_name.clone()) {
                Ok(mut stream) => {
                    let _ = stream.set_read_timeout(Some(STEP_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(STEP_TIMEOUT));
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
}

pub fn default_dir() -> PathBuf {
    openmouse_hid::HidOwnerGuard::canonical_runtime_dir()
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
        let (tx, rx) = std::sync::mpsc::channel::<String>();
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
        notify_status_changed();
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
    #[test]
    fn flock_reacquires_immediately_after_drop_with_no_stale_wait() {
        let dir = tempdir("flock-drop");
        let primary = match acquire(&dir, false) {
            Ok(InstanceRole::Primary(p)) => p,
            _ => panic!("expected primary"),
        };
        let start = Instant::now();
        drop(primary);
        let second = acquire(&dir, false);
        let elapsed = start.elapsed();
        match second {
            Ok(InstanceRole::Primary(_)) => {}
            _ => panic!("expected primary after drop"),
        }
        assert!(elapsed < Duration::from_millis(500), "reacquire took too long: {elapsed:?}");
    }
    #[test]
    fn separate_named_locks_do_not_collide() {
        let dir = tempdir("named-locks");
        let daemon_lock = ProcessLock::try_acquire(&dir, "daemon").expect("daemon lock").expect("daemon acquired");
        let ui_role = acquire_named(&dir, "ui", false).expect("ui acquire");
        match ui_role {
            InstanceRole::Primary(_) => {}
            _ => panic!("ui expected primary"),
        }
        drop(daemon_lock);
    }
    #[test]
    fn process_lock_describe_holder_reports_current_pid() {
        let dir = tempdir("process-holder");
        assert_eq!(ProcessLock::describe_holder(&dir, "test"), None);
        let lock = ProcessLock::try_acquire(&dir, "test")
            .expect("try_acquire")
            .expect("lock acquired");
        let desc = ProcessLock::describe_holder(&dir, "test").expect("describe_holder");
        let expected_pid = format!("pid={}", std::process::id());
        assert!(desc.contains(&expected_pid), "unexpected desc: {desc}");
        drop(lock);
        let _ = fs::remove_dir_all(&dir);
    }
}
