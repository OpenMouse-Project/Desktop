//! Redaction order: home, other homes, device paths, serials, hex dumps.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_LOG_BYTES: u64 = 1_048_576;
pub const MAX_CRASH_FILES: usize = 10;

fn replace_user_homes(input: &str) -> String {
    let mut out = input.to_string();
    for prefix in ["/Users/", "/home/"] {
        while let Some(pos) = out.find(prefix) {
            let rest = &out[pos + prefix.len()..];
            let end = rest.find('/').unwrap_or(rest.len());
            if end == 0 { break; }
            let mut rebuilt = String::with_capacity(out.len());
            rebuilt.push_str(&out[..pos]);
            rebuilt.push_str("<user>");
            rebuilt.push_str(&rest[end..]);
            out = rebuilt;
        }
    }
        let pat = "\\Users\\";
    while let Some(pos) = out.find(pat) {
        let rest = &out[pos + pat.len()..];
        let end = rest.find('\\').unwrap_or(rest.len());
        if end == 0 { break; }
        let mut rebuilt = String::with_capacity(out.len());
        rebuilt.push_str(&out[..pos]);
        rebuilt.push_str("<user>");
        rebuilt.push_str(&rest[end..]);
        out = rebuilt;
    }
    out
}

fn replace_device_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let markers = [r"\\?\hid#", "/dev/hidraw", "/dev/bus/usb"];
    let mut rest = input;
    loop {
        let mut best: Option<(usize, &str)> = None;
        for m in markers {
            if let Some(pos) = rest.find(m) {
                if best.map(|(b, _)| pos < b).unwrap_or(true) { best = Some((pos, m)); }
            }
        }
        let Some((pos, marker)) = best else { out.push_str(rest); break };
        out.push_str(&rest[..pos]);
        out.push_str("<device>");
        let after = &rest[pos + marker.len()..];
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        rest = &after[end..];
    }
    out
}

fn replace_serial(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while let Some(rel) = lower[idx..].find("serial") {
        let pos = idx + rel;
        out.push_str(&input[idx..pos]);
        let after = &input[pos + 6..];
        let trimmed = after.strip_prefix(|c| c == ':' || c == '=').unwrap_or(after);
        let consumed = after.len() - trimmed.len();
        let val_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
        if consumed > 0 && val_end > 0 {
            out.push_str(&input[pos..pos + 6]);
            out.push_str(&after[..consumed]);
            out.push_str("<redacted>");
            idx = pos + 6 + consumed + val_end;
        } else {
            out.push_str("serial");
            idx = pos + 6;
        }
    }
    out.push_str(&input[idx..]);
    out
}

fn is_hex2(tok: &str) -> bool {
    tok.len() == 2 && tok.chars().all(|c| c.is_ascii_hexdigit())
}

fn replace_hex_dumps(input: &str) -> String {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    let has_separated = {
        let mut run = 0;
        let mut found = false;
        for t in &tokens {
            if is_hex2(t) { run += 1; if run >= 3 { found = true; break; } } else { run = 0; }
        }
        found
    };
    let stage1 = if has_separated {
        let _out = String::new();
        let mut i = 0;
        let toks: Vec<&str> = tokens.clone();
        let mut rebuilt = String::new();
        let mut cursor = 0usize;
        while i < toks.len() {
            if is_hex2(toks[i]) {
                let mut j = i;
                while j < toks.len() && is_hex2(toks[j]) { j += 1; }
                if j - i >= 3 {
                    if let Some(start_rel) = input[cursor..].find(toks[i]) {
                        rebuilt.push_str(&input[cursor..cursor + start_rel]);
                    }
                    rebuilt.push_str("[bytes]");
                    let mut c = cursor;
                    for tok in &toks[i..j] {
                        if let Some(r) = input[c..].find(tok) { c = c + r + tok.len(); }
                    }
                    cursor = c;
                    i = j;
                    continue;
                }
                i = j;
            } else { i += 1; }
        }
        rebuilt.push_str(&input[cursor..]);
        rebuilt
    } else { input.to_string() };
    let mut out = String::with_capacity(stage1.len());
    let chars: Vec<char> = stage1.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_hexdigit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_hexdigit() { i += 1; }
            let len = i - start;
            if len >= 6 && len % 2 == 0 {
                out.push_str("[bytes]");
            } else {
                for c in &chars[start..i] { out.push(*c); }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub fn redact(input: &str, home_dir: &Path) -> String {
    let mut out = input.to_string();
    let home = home_dir.to_string_lossy().into_owned();
    if !home.is_empty() {
        out = out.replace(&home, "~");
        let win = home.replace('/', "\\");
        if win != home { out = out.replace(&win, "~"); }
    }
    out = replace_user_homes(&out);
    out = replace_device_paths(&out);
    out = replace_serial(&out);
    out = replace_hex_dumps(&out);
    out
}

pub struct LogWriter {
    path: PathBuf,
    bytes: u64,
    pending: Option<String>,
    pending_count: u64,
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.flush();
    }
}

pub fn flush_global() {
    if let Some(lock) = GLOBAL_LOG.get() {
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.flush();
    }
}
impl LogWriter {
    pub fn new(path: PathBuf) -> Self {
        let bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, bytes, pending: None, pending_count: 0 }
    }
    fn rotated_path(&self) -> PathBuf {
        let mut s = self.path.as_os_str().to_os_string();
        s.push(".old.log");
        PathBuf::from(s)
    }
    fn append_raw(&mut self, text: &str) {
        if self.bytes > 0 && self.bytes + text.len() as u64 > MAX_LOG_BYTES {
            let _ = fs::rename(&self.path, self.rotated_path());
            self.bytes = 0;
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = f.write_all(text.as_bytes());
            self.bytes += text.len() as u64;
        }
    }
    fn flush_pending(&mut self) {
        if let Some(line) = self.pending.take() {
            if self.pending_count > 1 {
                self.append_raw(&format!("{line} (x{})
", self.pending_count));
            } else {
                self.append_raw(&format!("{line}
"));
            }
            self.pending_count = 0;
        }
    }
    pub fn write_line(&mut self, line: &str) {
        if self.pending.as_deref() == Some(line) {
            self.pending_count += 1;
            return;
        }
        self.flush_pending();
        self.pending = Some(line.to_string());
        self.pending_count = 1;
    }
    pub fn flush(&mut self) { self.flush_pending(); }
}

fn millis_now() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

pub fn write_crash_file(dir: &Path, message: &str) -> PathBuf {
    let _ = fs::create_dir_all(dir);
    let millis = millis_now();
    let path = dir.join(format!("crash-{millis}.txt"));
    let _ = fs::write(&path, message);
    let mut crashes: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("crash-") && name.ends_with(".txt") { crashes.push(e.path()); }
        }
    }
    crashes.sort();
    while crashes.len() > MAX_CRASH_FILES {
        let oldest = crashes.remove(0);
        let _ = fs::remove_file(oldest);
    }
    let seen = dir.join(".seen.txt");
    let mut retained_names = Vec::new();
    for c in &crashes {
        if let Some(n) = c.file_name().map(|s| s.to_string_lossy()) {
            retained_names.push(n.into_owned());
        }
    }
    let seen_content = retained_names.join("\n") + if retained_names.is_empty() { "" } else { "\n" };
    let _ = fs::write(&seen, seen_content);
    path
}

static GLOBAL_LOG: OnceLock<std::sync::Mutex<LogWriter>> = OnceLock::new();
static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn init_in(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = LOG_DIR.set(dir.to_path_buf());
    let _ = GLOBAL_LOG.set(std::sync::Mutex::new(LogWriter::new(dir.join("app.log"))));
    install_panic_hook();
}

pub fn init() {
    let dir = std::env::var("OPENMOUSE_LOG_DIR").map(PathBuf::from).unwrap_or_else(|_| {
        let base = std::env::var("XDG_STATE_HOME").map(PathBuf::from)
            .unwrap_or_else(|_| home_dir_path().join(".local/state"));
        base.join("openmouse")
    });
    init_in(&dir);
}

fn home_dir_path() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

pub fn log_line(message: &str) {
    let redacted = redact(message, &home_dir_path());
    let Some(lock) = GLOBAL_LOG.get() else { return };
    let mut guard = match lock.lock() { Ok(g) => g, Err(p) => p.into_inner() };
    guard.write_line(&redacted);
    guard.flush();
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = redact(&format!("panic: {info}"), &home_dir_path());
        if let Some(dir) = LOG_DIR.get() {
            write_crash_file(dir, &msg);
        }
        if let Some(lock) = GLOBAL_LOG.get() {
            if let Ok(mut g) = lock.try_lock() {
                g.write_line(&msg);
                g.flush();
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn home() -> PathBuf { PathBuf::from("/home/marvin") }
    #[test]
    fn logging_redacts_home() {
        assert_eq!(redact("wrote /home/marvin/.config/x.json ok", &home()), "wrote ~/.config/x.json ok");
    }
    #[test]
    fn logging_redacts_other_users() {
        let out = redact("read /Users/alice/code and /home/bob/x and \\Users\\carol\\y", &home());
        assert!(out.contains("<user>/code"), "{out}");
        assert!(out.contains("<user>/x"), "{out}");
        assert!(out.contains(r"<user>\y"), "{out}");
        assert!(!out.contains("alice"), "{out}");
    }
    #[test]
    fn logging_redacts_devices_and_serial() {
        let out = redact("open /dev/hidraw3 serial=ABC123 done", &home());
        assert!(out.contains("<device>"), "{out}");
        assert!(out.contains("serial=<redacted>"), "{out}");
        assert!(!out.contains("ABC123"), "{out}");
        let out2 = redact(r"path \\?\hid#VID_046D rest", &home());
        assert!(out2.contains("<device>"), "{out2}");
    }
    #[test]
    fn logging_redacts_hex_dumps() {
        let out = redact("payload de ad be ef 01 02 end", &home());
        assert!(out.contains("[bytes]"), "{out}");
        assert!(!out.contains("de ad"), "{out}");
    }
    #[test]
    fn logging_collapses_repeats_and_rotates() {
        let dir = std::env::temp_dir().join(format!("openmouse-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("app.log");
        let mut w = LogWriter::new(path.clone());
        w.write_line("same");
        w.write_line("same");
        w.write_line("same");
        w.write_line("different");
        w.flush();
        let text = fs::read_to_string(&path).expect("log");
        assert!(text.contains("same (x3)"), "{text}");
        assert!(text.contains("different"), "{text}");
        let big = "x".repeat(64);
        let w2 = LogWriter::new(path.clone());
        let _ = fs::write(&path, "y".repeat((MAX_LOG_BYTES - 10) as usize));
        let mut w3 = LogWriter::new(path.clone());
        w3.write_line(&big);
        w3.flush();
        assert!(w2.bytes > 0);
        let rotated = { let mut s = path.as_os_str().to_os_string(); s.push(".old.log"); PathBuf::from(s) };
        assert!(rotated.exists(), "rotated log exists");
    }
    #[test]
    fn log_writer_flushes_on_drop() {
        let dir = std::env::temp_dir().join(format!("openmouse-drop-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("app.log");
        {
            let mut w = LogWriter::new(path.clone());
            w.write_line("hello drop");
        }
        let text = fs::read_to_string(&path).expect("log");
        assert!(text.contains("hello drop"));
    }

    #[test]
    fn logging_crash_files_retained() {
        let dir = std::env::temp_dir().join(format!("openmouse-crash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        for i in 0..12 {
            let p = dir.join(format!("crash-{}.txt", 1000 + i));
            fs::write(&p, "x").expect("seed");
        }
        let _ = write_crash_file(&dir, "boom");
        let count = fs::read_dir(&dir).expect("readdir").flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("crash-")).count();
        assert_eq!(count, MAX_CRASH_FILES);
        assert!(dir.join(".seen.txt").exists());
    }
}
