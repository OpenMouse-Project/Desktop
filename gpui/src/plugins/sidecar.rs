//! Native out-of-process sidecar plugin runtime (newline-delimited JSON over stdio).
//!
//! Enables release-free downloads and updates of native plugins — including
//! rich interactive hardware panels (faders, live meters, routing matrices,
//! color pickers, virtual Overview devices) rendered natively in GPUI.
//!
//! ## Protocol (NDJSON over stdin / stdout)
//!
//! Host -> Plugin (stdin, one JSON object per line):
//! - `{"type":"enable","config":{...},"state":{...}}`
//! - `{"type":"state_changed","state":{...}}`
//! - `{"type":"config_changed","config":{...},"state":{...}}`
//! - `{"type":"action","device_id":"...|null","id":"fader-mic","value":200}`
//! - `{"type":"open_device","device_id":"goxlr-mini"}`
//! - `{"type":"close_device"}`
//! - `{"type":"disable"}`
//!
//! Plugin -> Host (stdout, one JSON object per line):
//! - `{"type":"status","kind":"running"|"waiting"|"error","text":"Connected"}`
//! - `{"type":"note","text":"Live readout shown on Configure page"}`
//! - `{"type":"log","message":"..."}`
//! - `{"type":"toast","message":"...","error":false}`
//! - `{"type":"devices","devices":[...]}`
//! - `{"type":"ui","device_id":"...|null","title":"...","tabs":[...]}`
//! - `{"type":"meters","values":{"mic":0.72}}`

use std::any::Any;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use serde::Deserialize;

use super::manifest::{
    AppSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission, PluginStatus,
};
use super::ui_schema::{MeterMap, PluginDevice, PluginUiPage, PluginUiTab};

#[derive(Debug)]
struct SharedState {
    status: PluginStatus,
    last_error: Option<String>,
    detail_note: Option<String>,
    devices: Vec<PluginDevice>,
    /// Keyed by `device_id` (`""` = plugin's own Configure page).
    ui_pages: BTreeMap<String, PluginUiPage>,
    meters: MeterMap,
    pending_toasts: Vec<(String, bool)>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            status: PluginStatus::Off,
            last_error: None,
            detail_note: None,
            devices: Vec::new(),
            ui_pages: BTreeMap::new(),
            meters: MeterMap::new(),
            pending_toasts: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum HostReply {
    Status {
        kind: String,
        text: String,
    },
    Note {
        text: String,
    },
    Log {
        message: String,
    },
    Toast {
        message: String,
        #[serde(default)]
        error: bool,
    },
    Devices {
        devices: Vec<PluginDevice>,
    },
    Ui {
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        tabs: Vec<PluginUiTab>,
    },
    Meters {
        values: BTreeMap<String, f32>,
    },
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
    revision: Arc<AtomicU64>,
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
            revision: Arc::new(AtomicU64::new(0)),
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

fn apply_reply(id: &str, line: &str, shared: &Arc<Mutex<SharedState>>, revision: &Arc<AtomicU64>) {
    let Ok(reply) = serde_json::from_str::<HostReply>(line.trim()) else {
        return;
    };
    let mut changed = true;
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
            changed = false;
        }
        HostReply::Toast { message, error } => {
            if let Ok(mut s) = shared.lock() {
                if s.pending_toasts.len() < 16 {
                    s.pending_toasts.push((message, error));
                }
            }
        }
        HostReply::Devices { devices } => {
            if let Ok(mut s) = shared.lock() {
                s.devices = devices;
            }
        }
        HostReply::Ui {
            device_id,
            title,
            subtitle,
            tabs,
        } => {
            let key = device_id.unwrap_or_default();
            if let Ok(mut s) = shared.lock() {
                s.ui_pages.insert(key, PluginUiPage { title, subtitle, tabs });
            }
        }
        HostReply::Meters { values } => {
            if let Ok(mut s) = shared.lock() {
                for (k, v) in values {
                    s.meters.insert(k, v.clamp(0.0, 1.0));
                }
            }
        }
    }
    if changed {
        revision.fetch_add(1, Ordering::Relaxed);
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

    fn devices(&self) -> Vec<PluginDevice> {
        self.shared
            .lock()
            .map(|s| s.devices.clone())
            .unwrap_or_default()
    }

    fn ui_page(&self, device_id: Option<&str>) -> Option<PluginUiPage> {
        let key = device_id.unwrap_or("");
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.ui_pages.get(key).cloned())
    }

    fn meters(&self) -> MeterMap {
        self.shared
            .lock()
            .map(|s| s.meters.clone())
            .unwrap_or_default()
    }

    fn on_action(&mut self, device_id: Option<&str>, action_id: &str, value: serde_json::Value) {
        let Some(tx) = &self.tx else {
            return;
        };
        let line = serde_json::json!({
            "type": "action",
            "device_id": device_id,
            "id": action_id,
            "value": value,
        })
        .to_string();
        let _ = tx.send(SidecarCmd::RawLine(line));
    }

    fn on_device_visibility(&mut self, device_id: Option<&str>) {
        let Some(tx) = &self.tx else {
            return;
        };
        let line = match device_id {
            Some(id) => serde_json::json!({ "type": "open_device", "device_id": id }).to_string(),
            None => r#"{"type":"close_device"}"#.to_string(),
        };
        let _ = tx.send(SidecarCmd::RawLine(line));
    }

    fn drain_toasts(&mut self) -> Vec<(String, bool)> {
        self.shared
            .lock()
            .map(|mut s| std::mem::take(&mut s.pending_toasts))
            .unwrap_or_default()
    }

    fn ui_revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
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
            *s = SharedState {
                status: PluginStatus::Running("Running".to_string()),
                ..Default::default()
            };
        }
        self.revision.fetch_add(1, Ordering::Relaxed);

        let id = self.manifest.id.clone();
        let shared_read = self.shared.clone();
        let rev_read = self.revision.clone();
        let running_read = self.running.clone();
        let _ = std::thread::Builder::new()
            .name(format!("plugin-read-{id}"))
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    apply_reply(&id, &line, &shared_read, &rev_read);
                }
                if running_read.load(Ordering::Relaxed) {
                    if let Ok(mut s) = shared_read.lock() {
                        s.status = PluginStatus::Error("Exited unexpectedly".to_string());
                        if s.last_error.is_none() {
                            s.last_error = Some("Plugin process exited unexpectedly.".to_string());
                        }
                        s.devices.clear();
                    }
                    rev_read.fetch_add(1, Ordering::Relaxed);
                }
            });

        let (tx, rx) = mpsc::channel::<SidecarCmd>();
        let id_w = self.manifest.id.clone();
        let _ = std::thread::Builder::new()
            .name(format!("plugin-write-{id_w}"))
            .spawn(move || {
                while let Ok(mut msg) = rx.recv() {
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
            *s = SharedState::default();
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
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
    fn parses_sidecar_status_devices_ui_and_meters_replies() {
        let shared = Arc::new(Mutex::new(SharedState::default()));
        let rev = Arc::new(AtomicU64::new(0));
        apply_reply("goxlr", r#"{"type":"status","kind":"running","text":"Connected"}"#, &shared, &rev);
        apply_reply(
            "goxlr",
            r#"{"type":"devices","devices":[{"id":"goxlr-mini","name":"GoXLR Mini","brand":"TC-Helicon","status":"connected","badge":"USB"}]}"#,
            &shared,
            &rev,
        );
        apply_reply(
            "goxlr",
            r#"{"type":"ui","device_id":"goxlr-mini","title":"GoXLR Mini","tabs":[{"id":"mixer","label":"Mixer","sections":[]}]}"#,
            &shared,
            &rev,
        );
        apply_reply("goxlr", r#"{"type":"meters","values":{"mic":0.82,"chat":1.5}}"#, &shared, &rev);
        let s = shared.lock().unwrap();
        assert_eq!(s.status, PluginStatus::Running("Connected".into()));
        assert_eq!(s.devices.len(), 1);
        assert_eq!(s.devices[0].id, "goxlr-mini");
        assert!(s.ui_pages.contains_key("goxlr-mini"));
        assert!((s.meters["mic"] - 0.82).abs() < 0.001);
        assert_eq!(s.meters["chat"], 1.0); // clamped
        assert_eq!(rev.load(Ordering::Relaxed), 4);
    }
}
