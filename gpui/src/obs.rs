//! The OBS overlay plugin: a tiny HTTP server on localhost that OBS loads as a
//! Browser Source. It serves one page (`/`), which polls the active mouse as
//! JSON (`/state`) and shows its artwork (`/art`), name and live stats.
//!
//! The server runs on its own thread and only ever reads the latest
//! [`Snapshot`] the app pushed, so nothing here touches the UI thread or HID.
//! It binds to 127.0.0.1 only: the page is for OBS on this machine.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

/// Fixed so the URL pasted into OBS keeps working across launches.
pub const PORT: u16 = 47850;

pub fn url() -> String {
    format!("http://127.0.0.1:{PORT}/")
}

static PAGE: &str = include_str!("../assets/obs-overlay.html");
static LOGO: &[u8] = include_bytes!("../assets/logo-mark.svg");

/// What the overlay shows. `name: None` means no mouse is connected, and the
/// page hides its card.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Snapshot {
    pub name: Option<String>,
    pub brand: Option<String>,
    pub dpi: Option<f64>,
    pub polling_hz: Option<f64>,
    pub battery: Option<f64>,
    pub charging: bool,
    pub connection: Option<String>,
    /// Changes whenever the artwork does, so the page refetches `/art`.
    pub art_version: Option<u64>,
    #[serde(skip)]
    pub art_path: Option<PathBuf>,
    /// The plugin's display settings (URL parameters on the page override them).
    pub show: Show,
}

/// Which parts of the card the page draws, and in which style.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Show {
    pub art: bool,
    pub brand: bool,
    pub dpi: bool,
    pub polling: bool,
    pub battery: bool,
    /// One of the page's themes.
    pub theme: String,
}

impl Default for Show {
    fn default() -> Self {
        Self { art: true, brand: true, dpi: true, polling: true, battery: true, theme: "card".into() }
    }
}

#[derive(Default)]
pub struct ObsServer {
    activity: Option<crate::active_mouse::Monitor>,
    snapshot: Arc<Mutex<Snapshot>>,
    stop: Option<Arc<AtomicBool>>,
}

impl ObsServer {
    pub fn is_running(&self) -> bool {
        self.stop.is_some()
    }

    /// Starts serving; a no-op if already running. Fails when the port is taken.
    pub fn start(&mut self) -> std::io::Result<()> {
        if self.is_running() {
            return Ok(());
        }
        let listener = TcpListener::bind(("127.0.0.1", PORT))?;
        let activity = crate::active_mouse::Monitor::start()?;
        // Non-blocking accept so the thread can notice `stop` and release the port.
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let snapshot = self.snapshot.clone();
        let flag = stop.clone();
        std::thread::Builder::new().name("obs-overlay".into()).spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(stream, &snapshot);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        })?;
        self.stop = Some(stop);
        self.activity = Some(activity);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.activity = None;
    }

    /// Replaces what the page shows (cheap; the page picks it up on its next poll).
    pub fn publish(&self, snapshot: Snapshot) {
        if let Ok(mut current) = self.snapshot.lock() {
            *current = snapshot;
        }
    }
}

impl Drop for ObsServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The request path without its query string, from the request's first line.
fn request_path(head: &str) -> Option<&str> {
    let mut parts = head.lines().next()?.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    Some(target.split('?').next().unwrap_or(target))
}

/// Rejects requests with a non-loopback `Host` header (mitigates DNS rebinding).
fn is_allowed_host(head: &str) -> bool {
    let Some(host_line) = head.lines().skip(1).find(|line| {
        line.len() >= 5 && line[..5].eq_ignore_ascii_case("host:")
    }) else {
        return true;
    };
    let host = host_line[5..].trim();
    host.eq_ignore_ascii_case(&format!("127.0.0.1:{PORT}"))
        || host.eq_ignore_ascii_case(&format!("localhost:{PORT}"))
        || host.eq_ignore_ascii_case(&format!("[::1]:{PORT}"))
}

fn serve(mut stream: TcpStream, snapshot: &Mutex<Snapshot>) -> std::io::Result<()> {
    // Accepted sockets inherit the listener's non-blocking mode on Windows.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf)?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let (status, kind, body): (&str, &str, std::borrow::Cow<'static, [u8]>) = if !is_allowed_host(&head) {
        ("403 Forbidden", "text/plain", std::borrow::Cow::Borrowed(b"forbidden"))
    } else {
        match request_path(&head) {
            Some("/") => ("200 OK", "text/html; charset=utf-8", std::borrow::Cow::Borrowed(PAGE.as_bytes())),
            Some("/logo") => ("200 OK", "image/svg+xml", std::borrow::Cow::Borrowed(LOGO)),
            Some("/state") => {
                let bytes = snapshot
                    .lock()
                    .ok()
                    .and_then(|s| serde_json::to_vec(&*s).ok())
                    .unwrap_or_default();
                ("200 OK", "application/json", std::borrow::Cow::Owned(bytes))
            }
            Some("/art") => {
                let art_path = snapshot.lock().ok().and_then(|s| s.art_path.clone());
                match art_path.and_then(|path| std::fs::read(path).ok()) {
                    Some(bytes) => ("200 OK", "image/png", std::borrow::Cow::Owned(bytes)),
                    None => ("404 Not Found", "text/plain", std::borrow::Cow::Borrowed(b"no artwork")),
                }
            }
            _ => ("404 Not Found", "text/plain", std::borrow::Cow::Borrowed(b"not found")),
        }
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_path_drops_the_query() {
        assert_eq!(request_path("GET /art?v=3 HTTP/1.1\r\nHost: x\r\n"), Some("/art"));
        assert_eq!(request_path("GET / HTTP/1.1\r\n"), Some("/"));
        assert_eq!(request_path("POST /state HTTP/1.1\r\n"), None);
        assert_eq!(request_path(""), None);
    }

    #[test]
    fn host_check_allows_loopback_and_rejects_foreign_hosts() {
        assert!(is_allowed_host(&format!("GET /state HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\n")));
        assert!(is_allowed_host(&format!("GET /state HTTP/1.1\r\nhost: localhost:{PORT}\r\n")));
        assert!(is_allowed_host("GET /state HTTP/1.0\r\n"));
        assert!(!is_allowed_host(&format!("GET /state HTTP/1.1\r\nHost: evil.example:{PORT}\r\n")));
    }

    #[test]
    fn snapshot_json_hides_the_art_path() {
        let snapshot = Snapshot {
            name: Some("Mouse".into()),
            art_path: Some(PathBuf::from("C:/secret/art.png")),
            ..Default::default()
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(json.contains("\"name\":\"Mouse\""));
        assert!(!json.contains("secret"));
    }
}
