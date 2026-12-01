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
//! Protocol, one short line per step:
//! 1. launch → primary: the request, e.g. `show` (bring the main window to
//!    the front).
//! 2. primary → launch: `ok <pid>`.
//! 3. launch → primary: `ready`, sent once the launch has let `<pid>` take the
//!    foreground (Windows). The primary acts on the request only after this
//!    (or after the launch hangs up or [`REQUEST_TIMEOUT`] passes), so the
//!    window never tries to come forward before it is allowed to.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use interprocess::local_socket::{prelude::*, ListenerOptions, Name, Stream};

/// Asks the running instance to show its main window.
pub const SHOW: &str = "show";
/// A launch's confirmation that it has handed over the foreground permission.
const READY: &str = "ready";

/// How long a later launch keeps retrying the exchange: the primary may hold
/// the lock but not have opened its socket yet (still starting up), or be
/// turning connections away because it is at [`MAX_CONNECTIONS`].
const CONNECT_WINDOW: Duration = Duration::from_secs(2);
const CONNECT_RETRY_DELAY: Duration = Duration::from_millis(100);
/// How long a later launch waits for the primary's reply before giving up.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// Connections the primary serves at once; more are closed straight away.
/// Real launches finish in milliseconds, so this only limits clients that
/// connect and then stay silent.
const MAX_CONNECTIONS: usize = 8;
/// How long the primary waits for a connection's request line before
/// dropping it, so a silent client frees its slot and thread.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
/// Longest line either side reads, newline included; a line that reaches it is
/// dropped. Room for every valid line (`show`, `ready`, `ok <pid>`).
const MAX_REQUEST: usize = 64;
/// Poll interval while waiting for request bytes on Windows, where named
/// pipes have no read timeouts (see `wait_readable`).
#[cfg(windows)]
const REQUEST_POLL: Duration = Duration::from_millis(10);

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
/// opened its socket yet, or turned the connection away. On Windows it lets
/// the primary take the foreground before the primary acts: Windows only lets
/// the process the user just started do that, so without this the restored
/// window would only flash in the taskbar. Returns whether the primary
/// answered.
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
    matches!(reply.recv_timeout(CONNECT_WINDOW + REPLY_TIMEOUT), Ok(Some(_)))
}

/// Sends `message` and returns the PID the primary answers with, retrying the
/// whole exchange for [`CONNECT_WINDOW`]; `None` if it could not be reached.
fn exchange(dir: &Path, message: &str) -> Option<u32> {
    let name = socket_name(dir).ok()?;
    let deadline = Instant::now() + CONNECT_WINDOW;
    loop {
        if let Some(pid) = exchange_once(&name, message) {
            return Some(pid);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(CONNECT_RETRY_DELAY);
    }
}

/// One attempt: connect, send `message`, read `ok <pid>`, hand `<pid>` the
/// foreground and confirm with `ready`. A primary that is at
/// [`MAX_CONNECTIONS`] closes the connection, which ends up here as `None`.
fn exchange_once(name: &Name<'static>, message: &str) -> Option<u32> {
    let mut stream = Stream::connect(name.borrow()).ok()?;
    writeln!(stream, "{message}").ok()?;
    // Bounded, so whatever holds the socket name cannot feed an endless line.
    let mut reply = String::new();
    BufReader::new((&stream).take(MAX_REQUEST as u64)).read_line(&mut reply).ok()?;
    if !reply.ends_with('\n') {
        return None;
    }
    let pid = reply.trim().strip_prefix("ok ")?.parse().ok()?;
    allow_foreground(pid);
    // Best effort: without it the primary still acts after its timeout.
    let _ = writeln!(stream, "{READY}");
    Some(pid)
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
    /// `on_message` runs on a background thread, so it should only queue work
    /// for the UI thread. Fails if the socket cannot be created (for example,
    /// another user already took the pipe name); the caller should then drop
    /// `self` to release the lock, since later launches could not reach it.
    ///
    /// Misbehaving clients cannot wear the listener down: each connection
    /// gets its own short-lived thread, at most [`MAX_CONNECTIONS`] at once,
    /// and a connection that sends nothing is dropped after
    /// [`REQUEST_TIMEOUT`]. If a thread cannot be started, only that
    /// connection is dropped; the accept loop keeps running.
    pub fn listen(&self, on_message: impl Fn(String) + Send + Sync + 'static) -> std::io::Result<()> {
        // Only the lock owner gets here, so a leftover socket file can only be
        // from a crashed instance and is safe to replace.
        let listener = ListenerOptions::new().name(socket_name(&self.dir)?).try_overwrite(true).create_sync()?;
        let on_message = Arc::new(on_message);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new().name("single-instance".into()).spawn(move || {
            for stream in listener.incoming().filter_map(Result::ok) {
                // Over the limit: dropping `stream` closes it, and the client
                // retries shortly.
                let Some(slot) = Slot::take(&open) else { continue };
                let on_message = on_message.clone();
                // On failure the closure, and with it the stream and slot, is
                // dropped, which closes the connection and frees the slot.
                let _ = std::thread::Builder::new().name("single-instance-client".into()).spawn(move || {
                    let _slot = slot;
                    if let Some(message) = serve(&stream) {
                        on_message(message);
                    }
                });
            }
        })?;
        Ok(())
    }
}

/// One of the [`MAX_CONNECTIONS`] connection slots, given back on drop.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    /// Claims a slot, or `None` when all of them are in use.
    fn take(open: &Arc<AtomicUsize>) -> Option<Self> {
        // Claim first, then give back if that went over the limit: the count
        // is exact once every `take` has finished, and only this thread takes.
        let slot = Slot(open.clone());
        (open.fetch_add(1, Ordering::AcqRel) < MAX_CONNECTIONS).then_some(slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Runs the primary's side of the protocol on one connection: reads the
/// request, answers `ok <pid>`, then waits for the launch's `ready` (each step
/// at most [`REQUEST_TIMEOUT`]). Returns the request, or `None` if the client
/// sent nothing usable in time or hung up before asking anything.
///
/// The request is returned even when `ready` never comes (an older or
/// crashed launch): the window may then fail to take the foreground, but
/// showing it is still better than ignoring the launch.
fn serve(stream: &Stream) -> Option<String> {
    let request = read_line(stream, Instant::now() + REQUEST_TIMEOUT)?;
    let mut writer = stream;
    writeln!(writer, "ok {}", std::process::id()).ok()?;
    let _ready = read_line(stream, Instant::now() + REQUEST_TIMEOUT);
    Some(request)
}

/// Reads one line from `stream`, without waiting past `deadline`. Reads one
/// byte at a time so nothing after the newline is consumed. Returns `None` if
/// the line reaches [`MAX_REQUEST`] bytes without a newline, is not UTF-8, is
/// empty, or does not arrive in time.
fn read_line(stream: &Stream, deadline: Instant) -> Option<String> {
    let mut reader = stream;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if !wait_readable(stream, deadline) {
            return None;
        }
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => line.push(byte[0]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        // Counting the newline still to come, the line has reached the limit.
        if line.len() + 1 >= MAX_REQUEST {
            return None;
        }
    }
    let line = std::str::from_utf8(&line).ok()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Waits until a blocking read on `stream` returns at once: data has arrived
/// or the client hung up. Returns `false` if `deadline` passes first.
///
/// Named pipes have no read timeout, and in non-blocking mode an empty pipe
/// reads as end of file, so on Windows this polls `PeekNamedPipe`, which
/// reports both pending bytes and a closed pipe.
#[cfg(windows)]
fn wait_readable(stream: &Stream, deadline: Instant) -> bool {
    use std::os::windows::io::{AsHandle as _, AsRawHandle as _};
    let Stream::NamedPipe(pipe) = stream;
    let handle = pipe.inner().as_handle().as_raw_handle();
    loop {
        let mut available = 0u32;
        // SAFETY: `handle` stays valid while `stream` is borrowed; no buffer
        // is passed, only the out-parameter for the byte count.
        let ok = unsafe {
            windows_sys::Win32::System::Pipes::PeekNamedPipe(
                handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        // A failed peek means the client is gone; the read reports that.
        if ok == 0 || available > 0 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(REQUEST_POLL);
    }
}

/// Unix sockets support read timeouts, so the next read itself waits at most
/// until `deadline` (a timed-out read is an error, which ends the line).
#[cfg(not(windows))]
fn wait_readable(stream: &Stream, deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    !left.is_zero() && stream.set_recv_timeout(Some(left)).is_ok()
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
        let path = dir.join("instance.sock");
        // macOS `sockaddr_un.sun_path` is capped at 104 bytes (including NUL).
        // Fall back to a short deterministic path in `/tmp` when the lock
        // directory path is too long (e.g. long usernames or CI temp dirs).
        let path = if path.as_os_str().as_encoded_bytes().len() >= 100 {
            PathBuf::from(format!("/tmp/openmouse-{:016x}.sock", fnv1a(dir)))
        } else {
            path
        };
        path.to_fs_name::<GenericFilePath>()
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
        assert!(started.elapsed() < CONNECT_WINDOW + REPLY_TIMEOUT + Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Clients that connect and never send anything, more of them than there
    /// are slots, neither stop the listener nor lock out a real launch: the
    /// silent ones are dropped after `REQUEST_TIMEOUT` and the launch, which
    /// keeps retrying, gets through.
    #[test]
    fn silent_clients_do_not_block_launches() {
        let dir = temp_dir("silent");
        let primary = expect_primary(acquire_in(&dir));
        let (received, messages) = mpsc::channel();
        let received = std::sync::Mutex::new(received);
        primary
            .listen(move |message| {
                let _ = received.lock().unwrap().send(message);
            })
            .unwrap();

        let name = socket_name(&dir).unwrap();
        let silent: Vec<Stream> =
            (0..MAX_CONNECTIONS * 2).filter_map(|_| Stream::connect(name.borrow()).ok()).collect();
        assert!(silent.len() >= MAX_CONNECTIONS, "could not open the silent connections");

        assert!(forward_in(dir.clone(), SHOW));
        assert_eq!(messages.recv_timeout(Duration::from_secs(5)).unwrap(), SHOW);
        drop(silent);
    }

    /// Requests longer than `MAX_REQUEST` are refused instead of being read
    /// without limit, and the listener keeps serving afterwards.
    #[test]
    fn oversized_request_is_refused() {
        let dir = temp_dir("oversized");
        let primary = expect_primary(acquire_in(&dir));
        let (received, messages) = mpsc::channel();
        let received = std::sync::Mutex::new(received);
        primary
            .listen(move |message| {
                let _ = received.lock().unwrap().send(message);
            })
            .unwrap();

        let name = socket_name(&dir).unwrap();
        assert_eq!(exchange_once(&name, &"x".repeat(MAX_REQUEST * 4)), None);
        assert!(forward_in(dir.clone(), SHOW));
        assert_eq!(messages.recv_timeout(Duration::from_secs(5)).unwrap(), SHOW);
    }

    /// The primary acts on a request only after the launch has confirmed with
    /// `ready` (i.e. after it handed over the foreground permission).
    #[test]
    fn request_waits_for_ready() {
        let dir = temp_dir("ready");
        let primary = expect_primary(acquire_in(&dir));
        let (received, messages) = mpsc::channel();
        let received = std::sync::Mutex::new(received);
        primary
            .listen(move |message| {
                let _ = received.lock().unwrap().send(message);
            })
            .unwrap();

        let mut stream = Stream::connect(socket_name(&dir).unwrap().borrow()).unwrap();
        writeln!(stream, "{SHOW}").unwrap();
        let mut reply = String::new();
        BufReader::new(&stream).read_line(&mut reply).unwrap();
        assert_eq!(reply.trim(), format!("ok {}", std::process::id()));
        assert!(
            messages.recv_timeout(REQUEST_TIMEOUT / 2).is_err(),
            "acted on the request before the launch confirmed"
        );
        writeln!(stream, "{READY}").unwrap();
        assert_eq!(messages.recv_timeout(Duration::from_secs(5)).unwrap(), SHOW);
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
