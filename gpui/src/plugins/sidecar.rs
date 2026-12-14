//! Native out-of-process sidecar plugin runtime (newline-delimited JSON over stdio).
//!
//! Enables release-free downloads and updates of native plugins (written in
//! Rust, Go, C++, etc.) with full OS/USB/audio access and crash isolation.
//!
//! ## Protocol (NDJSON over stdin / stdout)
//!
//! Host -> Plugin (stdin, one JSON object per line):
//! - `{"type":"enable","config":{...},"state":{...}}`
//! - `{"type":"state_changed","state":{...}}`
//! - `{"type":"config_changed","config":{...},"state":{...}}`
//! - `{"type":"disable"}`
//!
//! Plugin -> Host (stdout, one JSON object per line):
//! - `{"type":"status","kind":"running"|"waiting"|"error","text":"Connected"}`
//! - `{"type":"note","text":"Live readout shown on Configure page"}`
//! - `{"type":"log","message":"..."}`

use std::any::Any;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use serde::Deserialize;

use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission, PluginStatus,
};

#[derive(Debug)]
struct SharedState {
    status: PluginStatus,
    last_error: Option<String>,
    detail_note: Option<String>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            status: PluginStatus::Off,
            last_error: None,
            detail_note: None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum HostReply {
    Status { kind: String, text: String },
    Note { text: String },
    Log { message: String },
}

enum SidecarCmd {
    StateChanged(String),
    RawLine(String),
    Stop,
}

/// A downloaded native plugin living in `<config_dir>/openmouse/plugins/<id>/`.
pub struct SidecarPlugin {
    manifest: PluginManifest,
    dir: PathBuf,
    binary: PathBuf,
    shared: Arc<Mutex<SharedState>>,
    running: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    tx: Option<mpsc::Sender<SidecarCmd>>,
    allow_device_read: bool,
    allow_game_read: bool,
}

impl SidecarPlugin {
    pub fn new(manifest: PluginManifest, dir: PathBuf, binary: PathBuf) -> Self {
        let allow_device_read = manifest.permissions.contains(&PluginPermission::DeviceRead);
        let allow_game_read = manifest.permissions.contains(&PluginPermission::GameRead);
        Self {
            manifest,
            dir,
            binary,
            shared: Arc::new(Mutex::new(SharedState::default())),
            running: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(None)),
            tx: None,
            allow_device_read,
            allow_game_read,
        }
    }

    pub fn dir(&self) -> &PathBuf {
        &self.dir
    }

    fn scoped_state_value(&self, snapshot: &AppSnapshot) -> serde_json::Value {
        let devices = if self.allow_device_read {
            &snapshot.devices[..]
        } else {
            &[]
        };
        let running_game = if self.allow_game_read {
            snapshot.running_game.as_deref()
        } else {
            None
        };
        serde_json::json!({
            "devices": devices,
            "activeMouseKey": if self.allow_device_read { snapshot.active_mouse_key.as_deref() } else { None },
            "openDeviceKey": if self.allow_device_read { snapshot.open_device_key.as_deref() } else { None },
            "runningGame": running_game,
        })
    }
}

fn apply_reply(id: &str, line: &str, shared: &Arc<Mutex<SharedState>>) {
    let Ok(reply) = serde_json::from_str::<HostReply>(line.trim()) else {
        return;
    };
    match reply {
        HostReply::Status { kind, text } => {
            if let Ok(mut s) = shared.lock() {
                s.status = match kind.to_ascii_lowercase().as_str() {
                    "waiting" => PluginStatus::Waiting(text),
                    "error" => {
                        s.last_error = Some(text.clone());
                        PluginStatus::Error(text)
                    }
                    _ => {
                        s.last_error = None;
                        PluginStatus::Running(text)
                    }
                };
            }
        }
        HostReply::Note { text } => {
            if let Ok(mut s) = shared.lock() {
                s.detail_note = if text.trim().is_empty() { None } else { Some(text) };
            }
        }
        HostReply::Log { message } => {
            crate::logging::log(&format!("[plugin:{id}] {message}"));
        }
    }
}

impl Drop for SidecarPlugin {
    fn drop(&mut self) {
        self.disable();
    }
}

impl Plugin for SidecarPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    fn status(&self) -> PluginStatus {
        self.shared
            .lock()
            .map(|s| s.status.clone())
            .unwrap_or(PluginStatus::Off)
    }

    fn last_error(&self) -> Option<String> {
        self.shared.lock().ok().and_then(|s| s.last_error.clone())
    }

    fn detail_note(&self) -> Option<String> {
        self.shared.lock().ok().and_then(|s| s.detail_note.clone())
    }

    fn enable(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) -> Result<(), String> {
        self.disable();

        if !self.binary.is_file() {
            let msg = format!("Plugin executable not found: {}", self.binary.display());
            if let Ok(mut s) = self.shared.lock() {
                s.status = PluginStatus::Error("Missing binary".to_string());
                s.last_error = Some(msg.clone());
            }
            return Err(msg);
        }

        let mut cmd = Command::new(&self.binary);
        cmd.current_dir(&self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }

        let mut child = cmd.spawn().map_err(|e| {
            let msg = format!("Could not launch plugin process: {e}");
            if let Ok(mut s) = self.shared.lock() {
                s.status = PluginStatus::Error("Failed to start".to_string());
                s.last_error = Some(msg.clone());
            }
            msg
        })?;

        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            return Err("Could not open plugin stdin.".to_string());
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err("Could not open plugin stdout.".to_string());
        };

        self.running.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child.lock() {
            *guard = Some(child);
        }
        if let Ok(mut s) = self.shared.lock() {
            s.status = PluginStatus::Running("Running".to_string());
            s.last_error = None;
            s.detail_note = None;
        }

        let id = self.manifest.id.clone();
        let shared_read = self.shared.clone();
        let running_read = self.running.clone();
        let _ = std::thread::Builder::new()
            .name(format!("plugin-read-{id}"))
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    apply_reply(&id, &line, &shared_read);
                }
                if running_read.load(Ordering::Relaxed) {
                    if let Ok(mut s) = shared_read.lock() {
                        s.status = PluginStatus::Error("Exited unexpectedly".to_string());
                        if s.last_error.is_none() {
                            s.last_error = Some("Plugin process exited unexpectedly.".to_string());
                        }
                    }
                }
            });

        let (tx, rx) = mpsc::channel::<SidecarCmd>();
        let id_w = self.manifest.id.clone();
        let _ = std::thread::Builder::new()
            .name(format!("plugin-write-{id_w}"))
            .spawn(move || {
                while let Ok(mut msg) = rx.recv() {
                    // Coalesce bursty state updates so rapid slider drags only send the newest.
                    if matches!(msg, SidecarCmd::StateChanged(_)) {
                        while let Ok(next) = rx.try_recv() {
                            msg = next;
                            if !matches!(msg, SidecarCmd::StateChanged(_)) {
                                break;
                            }
                        }
                    }
                    match msg {
                        SidecarCmd::StateChanged(line) | SidecarCmd::RawLine(line) => {
                            if writeln!(stdin, "{line}").is_err() || stdin.flush().is_err() {
                                break;
                            }
                        }
                        SidecarCmd::Stop => {
                            let _ = writeln!(stdin, r#"{{"type":"disable"}}"#);
                            let _ = stdin.flush();
                            break;
                        }
                    }
                }
            });

        let enable_line = serde_json::json!({
            "type": "enable",
            "config": config.settings,
            "state": self.scoped_state_value(snapshot),
        })
        .to_string();
        let _ = tx.send(SidecarCmd::RawLine(enable_line));
        self.tx = Some(tx);
        Ok(())
    }

    fn disable(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(SidecarCmd::Stop);
        }
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut s) = self.shared.lock() {
            s.status = PluginStatus::Off;
            s.last_error = None;
            s.detail_note = None;
        }
    }

    fn on_config_changed(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) {
        let Some(tx) = &self.tx else {
            return;
        };
        let line = serde_json::json!({
            "type": "config_changed",
            "config": config.settings,
            "state": self.scoped_state_value(snapshot),
        })
        .to_string();
        let _ = tx.send(SidecarCmd::RawLine(line));
    }

    fn on_state_changed(&mut self, snapshot: &AppSnapshot) {
        let Some(tx) = &self.tx else {
            return;
        };
        let line = serde_json::json!({
            "type": "state_changed",
            "state": self.scoped_state_value(snapshot),
        })
        .to_string();
        let _ = tx.send(SidecarCmd::StateChanged(line));
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sidecar_status_and_note_replies() {
        let shared = Arc::new(Mutex::new(SharedState::default()));
        apply_reply("demo", r#"{"type":"status","kind":"running","text":"Connected"}"#, &shared);
        apply_reply("demo", r#"{"type":"note","text":"800 DPI · 1000 Hz"}"#, &shared);
        let s = shared.lock().unwrap();
        assert_eq!(s.status, PluginStatus::Running("Connected".into()));
        assert_eq!(s.detail_note.as_deref(), Some("800 DPI · 1000 Hz"));
        assert!(s.last_error.is_none());
    }
}
