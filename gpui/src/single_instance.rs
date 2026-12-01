//! One running OpenMouse Desktop per user. A later launch hands its request to
//! the running copy (which brings its window back, even from the tray) and
//! exits instead of opening a second window.
//!
//! Two independent pieces, both the same on every platform:
//!
//! - **Ownership** is an exclusive OS file lock on `instance.lock` in the
//!   user's local data directory. The OS drops it when the process ends, crash
//!   included, so a stale lock can never block startup. Only the lock owner
//!   (the primary) ever creates the socket below, so two simultaneous launches
//!   cannot both decide they are first.
//! - **Messages** go over a local socket (a named pipe on Windows, an
//!   abstract Unix socket on Linux, a socket file next to the lock elsewhere).
//!   A launch sends one line, the primary answers `ok <pid>`.
//!
//! When the primary is killed, the OS closes its handles: the lock is released
//! and the pipe (Windows) or abstract socket (Linux) disappears. On macOS the
//! socket file stays behind and the next primary replaces it. Windows may
//! release a dead process's file locks a moment late, so a launch that finds
//! the lock held but nobody answering should call [`acquire`] once more before
//! giving up (`main` does).
//!
//! Protocol, one line each way:
//! - `show`: bring the main window to the front.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use interprocess::local_socket::{prelude::*, ListenerOptions, Name, Stream};

/// Asks the running instance to show its main window.
pub const SHOW: &str = "show";

/// How long a later launch keeps trying to reach a primary that holds the lock
/// but has not opened its socket yet (it is still starting up).
const CONNECT_RETRIES: u32 = 20;
const CONNECT_RETRY_DELAY: Duration = Duration::from_millis(100);
/// How long a later launch waits for the primary's reply before giving up.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// The result of [`acquire`].
pub enum Launch {
    /// This process is the only instance; keep the value alive for as long as
    /// the app runs, since dropping it releases the lock.
    Primary(Primary),
    /// Another instance already runs. Use [`forward`] to reach it, then exit.
    Secondary,
}

/// Proof that this process owns the instance lock. Holds the lock file open,
/// which is what keeps the lock.
pub struct Primary {
    _lock: File,
    /// The lock directory, which also names the socket.
    dir: PathBuf,
}

/// Directory holding the lock file (and, outside Windows and Linux, the socket
/// file): `<local data dir>/openmouse`, per user.
fn dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("openmouse")
}

/// Takes the instance lock if no other OpenMouse Desktop of this user holds it.
///
/// Returns [`Launch::Secondary`] when another instance owns it, and an error
/// only when the lock file itself cannot be created or locked. Callers should
/// then start normally rather than refuse to run.
pub fn acquire() -> std::io::Result<Launch> {
    acquire_in(&dir())
}

/// [`acquire`] with the lock (and socket name) in `dir` instead of the user's
/// data directory. Separate so tests never touch a real running instance.
fn acquire_in(dir: &Path) -> std::io::Result<Launch> {
    std::fs::create_dir_all(dir)?;
    let lock = File::options().create(true).truncate(false).write(true).open(dir.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Launch::Primary(Primary { _lock: lock, dir: dir.to_owned() })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(Launch::Secondary),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Sends `message` to the running instance and waits for it to confirm.
///
/// Retries for about two seconds when the primary holds the lock but has not
/// opened its socket yet. On Windows it then lets the primary take the
/// foreground: Windows only lets the process the user just started do that,
/// so without this the restored window would only flash in the taskbar.
/// Returns whether the primary answered.
pub fn forward(message: &str) -> bool {
    forward_in(dir(), message)
}

/// [`forward`] to the instance whose lock lives in `dir`.
fn forward_in(dir: PathBuf, message: &str) -> bool {
    let message = message.to_owned();
    let (done, reply) = mpsc::channel();
    // The socket API has no timeouts, so the exchange runs on its own thread
    // and a hung primary cannot keep this launch alive.
    std::thread::spawn(move || {
        let _ = done.send(exchange(&dir, &message));
    });
    let budget = CONNECT_RETRY_DELAY * CONNECT_RETRIES + REPLY_TIMEOUT;
    match reply.recv_timeout(budget) {
        Ok(Some(pid)) => {
            allow_foreground(pid);
            true
        }
        _ => false,
    }
}

/// Connects (with retries), sends `message` and returns the PID the primary
/// answers with, or `None` if it could not be reached.
fn exchange(dir: &Path, message: &str) -> Option<u32> {
    let name = socket_name(dir).ok()?;
    let mut stream = None;
    for _ in 0..CONNECT_RETRIES {
        if let Ok(connected) = Stream::connect(name.borrow()) {
            stream = Some(connected);
            break;
        }
        std::thread::sleep(CONNECT_RETRY_DELAY);
    }
    let mut stream = stream?;
    writeln!(stream, "{message}").ok()?;
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply).ok()?;
    reply.trim().strip_prefix("ok ")?.parse().ok()
}

/// Lets process `pid` bring its window to the foreground (Windows only).
#[cfg(windows)]
fn allow_foreground(pid: u32) {
    // SAFETY: plain Win32 call taking a process id; no pointers involved.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
}

/// Other platforms have no foreground lock to hand over.
#[cfg(not(windows))]
fn allow_foreground(_pid: u32) {}

impl Primary {
    /// Opens the socket and answers later launches on a background thread,
    /// calling `on_message` with each request line (e.g. [`SHOW`]).
    ///
    /// `on_message` runs on that background thread, so it should only queue
    /// work for the UI thread. Fails if the socket cannot be created (for
    /// example, another user already took the pipe name); the app then still
    /// runs as the only instance but cannot be woken by later launches.
    pub fn listen(&self, on_message: impl Fn(String) + Send + Sync + 'static) -> std::io::Result<()> {
        // Only the lock owner gets here, so a leftover socket file can only be
        // from a crashed instance and is safe to replace.
        let listener = ListenerOptions::new().name(socket_name(&self.dir)?).try_overwrite(true).create_sync()?;
        let on_message = std::sync::Arc::new(on_message);
        std::thread::Builder::new().name("single-instance".into()).spawn(move || {
            for stream in listener.incoming().filter_map(Result::ok) {
                // One thread per connection, so a client that connects and
                // never writes cannot block the launches behind it.
                let on_message = on_message.clone();
                std::thread::spawn(move || {
                    if let Some(message) = serve(&stream) {
                        on_message(message);
                    }
                });
            }
        })?;
        Ok(())
    }
}

/// Reads one request line from `stream` and acknowledges it with this
/// process's PID. Returns the request, or `None` if the client hung up early.
fn serve(stream: &Stream) -> Option<String> {
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let mut writer = stream;
    let _ = writeln!(writer, "ok {}", std::process::id());
    Some(line.trim().to_owned()).filter(|message| !message.is_empty())
}

/// The socket address for the instance whose lock lives in `dir`.
///
/// Named pipes (Windows) and Linux's abstract socket namespace are shared by
/// every user on the machine, so the name carries a hash of the lock
/// directory, which is per user. Elsewhere the socket is a file in that
/// directory.
fn socket_name(dir: &Path) -> std::io::Result<Name<'static>> {
    if cfg!(any(windows, target_os = "linux")) {
        use interprocess::local_socket::GenericNamespaced;
        format!("openmouse-desktop-{:016x}.sock", fnv1a(dir)).to_ns_name::<GenericNamespaced>()
    } else {
        use interprocess::local_socket::GenericFilePath;
        dir.join("instance.sock").to_fs_name::<GenericFilePath>()
    }
}

/// 64-bit FNV-1a of a path. Chosen over `std`'s hasher because its output must
/// match between different builds (an old running version and a newly
/// installed one have to agree on the socket name).
fn fnv1a(path: &Path) -> u64 {
    path.as_os_str().as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    /// Set by [`killed_instance_releases_lock_and_socket`] for its child process.
    const HOLDER_DIR_ENV: &str = "OPENMOUSE_TEST_LOCK_HOLDER_DIR";

    /// A fresh, empty lock directory per test, so tests can run in parallel
    /// and never meet the user's real instance.
    fn temp_dir(test: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("openmouse-si-{test}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Unwraps a [`Launch::Primary`], failing the test on anything else.
    fn expect_primary(launch: std::io::Result<Launch>) -> Primary {
        match launch {
            Ok(Launch::Primary(primary)) => primary,
            Ok(Launch::Secondary) => panic!("expected to own the lock, but it was held"),
            Err(error) => panic!("acquire failed: {error}"),
        }
    }

    #[test]
    fn fnv1a_is_stable() {
        // Pinned so a refactor cannot silently rename the socket between versions.
        assert_eq!(fnv1a(Path::new("")), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(Path::new("a")), 0xaf63_dc4c_8601_ec8c);
    }

    /// The lock admits one owner at a time and frees up when that owner drops it.
    #[test]
    fn second_acquire_waits_for_first_to_release() {
        let dir = temp_dir("release");
        let first = expect_primary(acquire_in(&dir));
        assert!(matches!(acquire_in(&dir), Ok(Launch::Secondary)));
        drop(first);
        drop(expect_primary(acquire_in(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A later launch's message reaches the primary's callback, and the
    /// primary's acknowledgement makes `forward` report success.
    #[test]
    fn forward_delivers_message_to_primary() {
        let dir = temp_dir("forward");
        let primary = expect_primary(acquire_in(&dir));
        let (received, messages) = mpsc::channel();
        let received = std::sync::Mutex::new(received);
        primary
            .listen(move |message| {
                let _ = received.lock().unwrap().send(message);
            })
            .unwrap();

        assert!(forward_in(dir.clone(), SHOW));
        assert_eq!(messages.recv_timeout(Duration::from_secs(5)).unwrap(), SHOW);
    }

    /// With nobody listening, `forward` gives up after its retries instead of
    /// hanging, so a launch can never get stuck.
    #[test]
    fn forward_without_primary_gives_up() {
        let dir = temp_dir("nobody");
        let started = Instant::now();
        assert!(!forward_in(dir.clone(), SHOW));
        assert!(started.elapsed() < CONNECT_RETRY_DELAY * CONNECT_RETRIES + REPLY_TIMEOUT + Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real crash case, across processes: a primary in a child process is
    /// killed without any cleanup, and the next launch must still become the
    /// primary and be reachable (no stale lock, no stale socket in the way).
    #[test]
    fn killed_instance_releases_lock_and_socket() {
        let dir = temp_dir("killed");
        // Re-run this test binary, executing only `lock_holder_child`.
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["single_instance::tests::lock_holder_child", "--exact", "--ignored", "--nocapture"])
            .env(HOLDER_DIR_ENV, &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let ready = std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .any(|line| line.contains("LOCK HELD"));
        assert!(ready, "child never took the lock");

        // While it lives, the child is the primary and answers.
        assert!(matches!(acquire_in(&dir), Ok(Launch::Secondary)));
        assert!(forward_in(dir.clone(), SHOW));

        child.kill().unwrap();
        child.wait().unwrap();

        // The OS may release a dead process's lock a moment late (Windows),
        // which is why `main` tries `acquire` once more; allow for it here too.
        let deadline = Instant::now() + Duration::from_secs(5);
        let primary = loop {
            match acquire_in(&dir) {
                Ok(Launch::Primary(primary)) => break primary,
                Ok(Launch::Secondary) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                Ok(Launch::Secondary) => panic!("lock still held 5s after its owner was killed"),
                Err(error) => panic!("acquire failed: {error}"),
            }
        };
        primary.listen(|_| {}).expect("socket left behind by the killed instance blocks the new one");
        assert!(forward_in(dir.clone(), SHOW));
    }

    /// Child half of [`killed_instance_releases_lock_and_socket`]: becomes the
    /// primary for the given directory and waits to be killed. Ignored so it
    /// only runs when that test starts it (and does nothing without its env var).
    #[test]
    #[ignore = "helper process for killed_instance_releases_lock_and_socket"]
    fn lock_holder_child() {
        let Some(dir) = std::env::var_os(HOLDER_DIR_ENV) else { return };
        let primary = expect_primary(acquire_in(Path::new(&dir)));
        primary.listen(|_| {}).unwrap();
        println!("LOCK HELD");
        std::io::stdout().flush().unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}
