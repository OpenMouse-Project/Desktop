use interprocess::TryClone as _;
use interprocess::local_socket::{
    GenericFilePath, ListenerOptions, Name, Stream, ToFsName, prelude::*,
};
#[cfg(windows)]
use interprocess::local_socket::{GenericNamespaced, ToNsName};
use openmouse_core::engine::{DeviceWorker, EngineCmd, EngineEvent, SharedStatus, TileState};
use openmouse_core::logging;
use openmouse_core::profiles::Profiles;
use openmouse_core::rpc::{DeviceSummary, RpcEvent, RpcRequest, RPC_PROTOCOL_VERSION};
use openmouse_core::write_safety::PendingWarning;
use openmouse_platform::single_instance::{
    InstanceRole, acquire, default_dir, set_status_provider,
};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_LINE_BYTES: usize = 8192;
pub const MAX_CLIENTS: usize = 32;
pub const SUB_CHANNEL_CAP: usize = 64;

#[derive(Default)]
struct Hub {
    rpc_subscribers: Mutex<Vec<SyncSender<String>>>,
    legacy_subscribers: Mutex<Vec<SyncSender<String>>>,
    sniff_clients: Mutex<Vec<(String, SyncSender<String>)>>,
    tiles: Mutex<Vec<(String, TileState)>>,
    selected: Mutex<Option<String>>,
    profiles: Mutex<Profiles>,
}

impl Hub {
    fn broadcast(&self, line: &str) {
        let mut subs = self.rpc_subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|tx| tx.try_send(line.to_string()).is_ok());
    }
    fn broadcast_legacy(&self, line: &str) {
        let mut subs = self.legacy_subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|tx| tx.try_send(line.to_string()).is_ok());
    }
    fn sniff(&self, device_key: &str, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let event = RpcEvent::PacketDiff {
            device_key: device_key.to_string(),
            lines: lines.to_vec(),
        };
        let text = format!("{}\n", event.to_line());
        let mut clients = self.sniff_clients.lock().unwrap_or_else(|e| e.into_inner());
        clients.retain(|(k, tx)| k == device_key && tx.try_send(text.clone()).is_ok());
    }
}

fn spawn_writer(stream: Stream) -> SyncSender<String> {
    let (tx, rx) = sync_channel::<String>(SUB_CHANNEL_CAP);
    std::thread::Builder::new()
        .name("openmoused-writer".into())
        .spawn(move || {
            let mut w = stream;
            while let Ok(line) = rx.recv() {
                let _ = w.write_all(line.as_bytes());
                if w.flush().is_err() {
                    break;
                }
            }
        })
        .ok();
    tx
}

enum LineRead {
    Line(String),
    TooLarge,
    Eof,
}

fn read_line_capped<R: BufRead>(reader: &mut R, cap: usize) -> LineRead {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let Ok(buf) = reader.fill_buf() else { return LineRead::Eof };
        if buf.is_empty() {
            return if out.is_empty() { LineRead::Eof } else { LineRead::Line(String::from_utf8_lossy(&out).into_owned()) };
        }
        let consumed = buf.len();
        if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            out.extend_from_slice(&buf[..=pos]);
            reader.consume(pos + 1);
            if out.len() > cap {
                return LineRead::TooLarge;
            }
            return LineRead::Line(String::from_utf8_lossy(&out).into_owned());
        }
        out.extend_from_slice(buf);
        reader.consume(consumed);
        if out.len() > cap {
            return LineRead::TooLarge;
        }
    }
}

fn snapshot_json(shared: &SharedStatus) -> String {
    let snap = shared.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    serde_json::to_string(&snap).unwrap_or_else(|_| "{\"connected\":false}".to_string())
}

fn summaries(tiles: &[(String, TileState)]) -> Vec<DeviceSummary> {
    tiles
        .iter()
        .filter_map(|(_, t)| t.readout().map(DeviceSummary::from_readout))
        .collect()
}

fn daemon_socket_name(dir: &Path) -> Result<Name<'static>, String> {
    #[cfg(unix)]
    {
        let path = dir.join("openmouse-daemon.sock").to_string_lossy().into_owned();
        path.as_str()
            .to_fs_name::<GenericFilePath>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        "openmouse-daemon"
            .to_ns_name::<GenericNamespaced>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = dir;
        Err("local sockets unsupported on this platform".into())
    }
}

fn write_line(stream: &Stream, line: &str) -> bool {
    let mut w = stream;
    w.write_all(line.as_bytes()).is_ok()
        && w.write_all(b"\n").is_ok()
        && w.flush().is_ok()
}

/// Structured synchronous write outcome for one-shot RPC callers (omctl):
/// `{"op":"write_result","status":"written"|"warning_required",...}`.
fn write_result_line(status: &str, message: Option<&str>) -> String {
    let mut v = serde_json::json!({ "op": "write_result", "status": status });
    if let Some(m) = message {
        v["message"] = serde_json::json!(m);
    }
    v.to_string()
}

/// Pre-flight safety check against the daemon's cached tiles, mirroring the engine's
/// `plan_write` gate so one-shot callers get a synchronous decision instead of a
/// fire-and-forget `ok`. The engine re-checks on receipt (defense in depth); blocked
/// writes are ALSO broadcast as Warning events so subscriber UIs still get the
/// confirmation dialog flow.
fn warning_for(hub: &Hub, device_key: &str, control_id: &str, value: &serde_json::Value) -> Option<PendingWarning> {
    let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner());
    let ro = tiles.iter().find(|(k, _)| k == device_key).and_then(|(_, t)| t.readout())?;
    let current = ro.value(control_id).cloned().unwrap_or(serde_json::Value::Null);
    openmouse_core::write_safety::warning(control_id, value, &current, &ro.brand)
        .map(|message| PendingWarning { key: device_key.into(), control_id: control_id.into(), value: value.clone(), message })
}

/// Fail-closed mirror of the engine gate for one-shot callers: a device whose values
/// are not verified gets a synchronous error instead of a speculative `written`.
fn unverified_error(hub: &Hub, device_key: &str) -> Option<String> {
    if std::env::var("OPENMOUSE_ALLOW_UNVERIFIED").as_deref() == Ok("1") {
        return None;
    }
    let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner());
    let Some(ro) = tiles.iter().find(|(k, _)| k == device_key).and_then(|(_, t)| t.readout()) else {
        return Some(format!("UnverifiedDevice: device {device_key} not connected (override OPENMOUSE_ALLOW_UNVERIFIED=1)"));
    };
    if ro.values_verified {
        None
    } else {
        Some(format!(
            "UnverifiedDevice: writes disabled for {device_key} until device values are verified (override OPENMOUSE_ALLOW_UNVERIFIED=1)"
        ))
    }
}

fn handle_rpc(
    req: RpcRequest,
    writer: &Stream,
    reader_stream: &Stream,
    cmd_tx: &std::sync::mpsc::Sender<EngineCmd>,
    shared: &SharedStatus,
    hub: &Arc<Hub>,
) {
    match req {
        RpcRequest::Ping => {
            write_line(writer, &RpcEvent::Pong { version: RPC_PROTOCOL_VERSION }.to_line());
        }
        RpcRequest::ListDevices => {
            let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_line(writer, &RpcEvent::Devices { devices: summaries(&tiles) }.to_line());
        }
        RpcRequest::GetState => {
            let snap = shared.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_line(writer, &RpcEvent::State { snapshot: snap }.to_line());
        }
        RpcRequest::Write { device_key, control_id, value, confirmed } => {
            if let Some(err) = unverified_error(hub, &device_key) {
                write_line(writer, &RpcEvent::Error { message: err }.to_line());
                return;
            }
            if !confirmed {
                if let Some(w) = warning_for(hub, &device_key, &control_id, &value) {
                    hub.broadcast(&format!("{}
", RpcEvent::Warning { warning: w.clone() }.to_line()));
                    write_line(writer, &write_result_line("warning_required", Some(&w.message)));
                    return;
                }
            }
            if cmd_tx.send(EngineCmd::Write { key: device_key, control_id, value, confirmed }).is_ok() {
                write_line(writer, &write_result_line("written", None));
            } else {
                write_line(writer, &RpcEvent::Error { message: "engine unavailable".into() }.to_line());
            }
        }
        RpcRequest::WriteBatch { device_key, edits, confirmed } => {
            if let Some(err) = unverified_error(hub, &device_key) {
                write_line(writer, &RpcEvent::Error { message: err }.to_line());
                return;
            }
            if !confirmed {
                let mut blocked: Option<PendingWarning> = None;
                for (control_id, value) in &edits {
                    if let Some(w) = warning_for(hub, &device_key, control_id, value) {
                        blocked = Some(w);
                        break;
                    }
                }
                if let Some(w) = blocked {
                    hub.broadcast(&format!("{}
", RpcEvent::Warning { warning: w.clone() }.to_line()));
                    write_line(writer, &write_result_line("warning_required", Some(&w.message)));
                    return;
                }
            }
            let mut sent = true;
            for (control_id, value) in edits {
                if cmd_tx.send(EngineCmd::Write {
                    key: device_key.clone(),
                    control_id,
                    value,
                    confirmed,
                }).is_err() {
                    sent = false;
                    break;
                }
            }
            if sent {
                write_line(writer, &write_result_line("written", None));
            } else {
                write_line(writer, &RpcEvent::Error { message: "engine unavailable".into() }.to_line());
            }
        }
        RpcRequest::Rescan => {
            let _ = cmd_tx.send(EngineCmd::Rescan);
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::ApplyProfile { game } => {
            let _ = cmd_tx.send(EngineCmd::ActiveGame(Some(game)));
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::SetOverride { device_key, game } => {
            match game {
                Some(g) => {
                    let _ = cmd_tx.send(EngineCmd::SetProfileOverride {
                        game: g,
                        device_key,
                        overridden: true,
                    });
                }
                None => {
                    let games: Vec<String> = hub
                        .profiles
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .store
                        .keys()
                        .cloned()
                        .collect();
                    for g in games {
                        let _ = cmd_tx.send(EngineCmd::SetProfileOverride {
                            game: g,
                            device_key: device_key.clone(),
                            overridden: false,
                        });
                    }
                }
            }
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::SaveSettings { settings } => {
            let _ = cmd_tx.send(EngineCmd::SaveSettings(settings));
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::Select { device_key } => {
            let _ = cmd_tx.send(EngineCmd::Select { key: device_key });
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::SetProfile { game, device_key, profile } => {
            let _ = cmd_tx.send(EngineCmd::SetProfile { game, device_key, profile });
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::DeleteProfile { game, device_key } => {
            let _ = cmd_tx.send(EngineCmd::DeleteProfile { game, device_key });
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::SetProfileOverride { game, device_key, overridden } => {
            let _ = cmd_tx.send(EngineCmd::SetProfileOverride { game, device_key, overridden });
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::ReleaseProfile => {
            let _ = cmd_tx.send(EngineCmd::ActiveGame(None));
            write_line(writer, &RpcEvent::Ok.to_line());
        }
        RpcRequest::Subscribe => {
            if let Ok(clone) = reader_stream.try_clone() {
                let tx = spawn_writer(clone);
                hub.rpc_subscribers.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
            }
            let snap = shared.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_line(writer, &RpcEvent::State { snapshot: snap }.to_line());
            let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let selected = hub.selected.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_line(writer, &RpcEvent::Snapshot { tiles, selected }.to_line());
            let profiles = hub.profiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_line(writer, &RpcEvent::ProfilesChanged { profiles }.to_line());
        }
        RpcRequest::Sniff { device_key } => {
            if let Ok(clone) = reader_stream.try_clone() {
                let tx = spawn_writer(clone);
                hub.sniff_clients.lock().unwrap_or_else(|e| e.into_inner()).push((device_key, tx));
            }
            write_line(writer, &RpcEvent::Ok.to_line());
        }
    }
}

fn handle_client(
    stream: Stream,
    cmd_tx: std::sync::mpsc::Sender<EngineCmd>,
    shared: SharedStatus,
    hub: Arc<Hub>,
) {
    let Ok(reader_clone) = stream.try_clone() else { return };
    let mut reader = BufReader::new(reader_clone);
    let writer = stream;
    loop {
        let line = match read_line_capped(&mut reader, MAX_LINE_BYTES) {
            LineRead::Line(l) => l,
            LineRead::TooLarge => {
                write_line(&writer, "{\"op\":\"error\",\"message\":\"request too large\"}");
                break;
            }
            LineRead::Eof => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('{') {
            match serde_json::from_str::<RpcRequest>(trimmed) {
                Ok(req) => handle_rpc(req, &writer, &writer, &cmd_tx, &shared, &hub),
                Err(e) => {
                    write_line(&writer, &RpcEvent::Error { message: e.to_string() }.to_line());
                }
            }
        } else {
            match trimmed {
                "show" => {
                    write_line(&writer, &format!("ok {}", std::process::id()));
                    write_line(&writer, "ready");
                }
                "status" => {
                    write_line(&writer, &snapshot_json(&shared));
                }
                "subscribe" => {
                    if let Ok(clone) = writer.try_clone() {
                        let tx = spawn_writer(clone);
                        hub.legacy_subscribers.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
                    }
                    write_line(&writer, &snapshot_json(&shared));
                }
                _ => {
                    write_line(&writer, "{\"op\":\"error\",\"message\":\"invalid json\"}");
                }
            }
        }
    }
}

fn main() {
    logging::init();
    let _primary = match acquire(&default_dir(), false) {
        Ok(InstanceRole::Primary(p)) => p,
        Ok(InstanceRole::Secondary { .. }) => return,
        Err(e) => {
            eprintln!("openmoused: single-instance acquire failed: {e}");
            return;
        }
    };
    let _hid_owner_lock = match openmouse_platform::single_instance::HidOwnerLock::try_acquire(&default_dir()) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("openmoused: another process owns HID devices (hid-owner.lock held); exiting");
            return;
        }
        Err(e) => {
            eprintln!("openmoused: failed to acquire HID owner lock: {e}");
            return;
        }
    };
    let worker = DeviceWorker::spawn();
    let shared = worker.status.clone();
    {
        let shared2 = shared.clone();
        set_status_provider(Arc::new(move || snapshot_json(&shared2)));
    }

    let hub = Arc::new(Hub::default());
    {
        let hub_tap = hub.clone();
        let (lab_tx, lab_rx) = std::sync::mpsc::channel::<openmouse_hid::WirePacket>();
        let hub_lab = hub.clone();
        std::thread::Builder::new()
            .name("openmoused-lab".into())
            .spawn(move || {
                let mut last_in: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
                let mut last_buttons: std::collections::BTreeMap<String, (u8, u64)> = std::collections::BTreeMap::new();
                let mut intervals: Vec<f64> = Vec::new();
                let mut switches: Vec<f64> = Vec::new();
                let mut counts: u32 = 0;
                loop {
                    match lab_rx.recv_timeout(std::time::Duration::from_millis(100)) {
                        Ok(pkt) => {
                            if pkt.direction == openmouse_hid::WireDirection::In {
                                if let Some(prev) = last_in.insert(pkt.device_key.clone(), pkt.timestamp_ms) {
                                    let iv = pkt.timestamp_ms.saturating_sub(prev) as f64;
                                    if iv > 0.0 && iv < 100.0 {
                                        intervals.push(iv);
                                    }
                                }
                                let (motion, buttons_now) = lab_motion_and_buttons(&pkt.device_key, &pkt.bytes);
                                counts += motion;
                                if let Some(buttons) = buttons_now {
                                    let entry = last_buttons
                                        .entry(pkt.device_key.clone())
                                        .or_insert((buttons, pkt.timestamp_ms));
                                    if entry.0 != buttons {
                                        let iv = pkt.timestamp_ms.saturating_sub(entry.1) as f64;
                                        if iv > 0.0 {
                                            switches.push(iv);
                                        }
                                        *entry = (buttons, pkt.timestamp_ms);
                                    }
                                }
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if !intervals.is_empty() || !switches.is_empty() || counts > 0 {
                                let mean = intervals.iter().sum::<f64>() / intervals.len().max(1) as f64;
                                let ev = openmouse_core::rpc::RpcEvent::LabSample {
                                    interval_ms: mean,
                                    switch_intervals: std::mem::take(&mut switches),
                                    motion_counts: counts,
                                };
                                counts = 0;
                                intervals.clear();
                                hub_lab.broadcast(&format!("{}\n", ev.to_line()));
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok();
        openmouse_hid::register_wire_tap(Arc::new(move |pkt| {
            let _ = lab_tx.send(pkt.clone());
            if matches!(pkt.direction, openmouse_hid::WireDirection::FeatureOut | openmouse_hid::WireDirection::FeatureIn | openmouse_hid::WireDirection::Out) {
                let hex: Vec<String> = pkt.bytes.iter().map(|b| format!("{b:02x}")).collect();
                hub_tap.sniff(&pkt.device_key, &[format!("{:?} {}", pkt.direction, hex.join(" "))]);
            }
        }));
    }

    let cmd_tx = worker.cmd_tx.clone();

    {
        let hub2 = hub.clone();
        let shared2 = shared.clone();
        let event_rx = worker.event_rx.clone();
        std::thread::Builder::new()
            .name("openmoused-events".into())
            .spawn(move || {
                let lock = match event_rx.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                let mut last_legacy = String::new();
                while let Ok(ev) = lock.recv() {
                    let rpc: Option<RpcEvent> = match &ev {
                        EngineEvent::Snapshot { tiles, selected } => {
                            hub2.tiles
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clone_from(tiles);
                            *hub2.selected.lock().unwrap_or_else(|e| e.into_inner()) = selected.clone();
                            Some(RpcEvent::Snapshot { tiles: tiles.clone(), selected: selected.clone() })
                        }
                        EngineEvent::Warning(w) => Some(RpcEvent::Warning { warning: w.clone() }),
                        EngineEvent::WriteFinished { key, control_id, ok, message } => {
                            Some(RpcEvent::WriteFinished {
                                key: key.clone(),
                                control_id: control_id.clone(),
                                ok: *ok,
                                message: message.clone(),
                            })
                        }
                        EngineEvent::Toast(t) => Some(RpcEvent::Toast { message: t.clone() }),
                        EngineEvent::ProfilesChanged(p) => {
                            hub2.profiles
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clone_from(p);
                            Some(RpcEvent::ProfilesChanged { profiles: p.clone() })
                        }
                        EngineEvent::OmarchyThemeChanged(seed) => {
                            Some(RpcEvent::OmarchyThemeChanged { seed: seed.clone() })
                        }
                        EngineEvent::ActiveGameChanged(game) => {
                            Some(RpcEvent::ActiveGameChanged { game: game.clone() })
                        }
                        EngineEvent::PacketDiff { device_key, lines } => {
                            Some(RpcEvent::PacketDiff { device_key: device_key.clone(), lines: lines.clone() })
                        }
                        EngineEvent::DaemonDisconnected => None,
                        EngineEvent::LabSample { .. } => None,
                        // Conflict detection lives in the embedded UI watcher;
                        // the daemon engine never emits this.
                        EngineEvent::ConflictsChanged(_) => None,
                        EngineEvent::UsbTopologyChanged => Some(RpcEvent::UsbTopologyChanged),
                    };
                    if let Some(event) = rpc {
                        hub2.broadcast(&format!("{}\n", event.to_line()));
                    }
                    let legacy = snapshot_json(&shared2);
                    if legacy != last_legacy {
                        hub2.broadcast_legacy(&format!("{legacy}\n"));
                        last_legacy = legacy;
                    }
                }
            })
            .ok();
    }

    worker.cmd_tx.send(EngineCmd::Refresh { quiet: false, force: false }).ok();

    let games_shared: Arc<Mutex<Vec<openmouse_platform::install_scan::InstalledGame>>> =
        Arc::new(Mutex::new(Vec::new()));
    {
        let cmd_tx = worker.cmd_tx.clone();
        let games_shared = games_shared.clone();
        std::thread::Builder::new()
            .name("openmoused-game-watch".into())
            .spawn(move || {
                let steam = openmouse_platform::install_scan::steam_default_root();
                let home = std::env::var("HOME").unwrap_or_default();
                let epic = std::path::PathBuf::from(&home).join(".config/epic");
                let riot = std::path::PathBuf::from(&home).join("Riot Games");
                let custom = std::path::PathBuf::from(&home).join(".config/openmouse/custom-games.json");
                let games = openmouse_platform::install_scan::scan_all(&steam, &epic, &riot, &custom);
                *games_shared.lock().unwrap_or_else(|e| e.into_inner()) = games.clone();
                let mut watcher = openmouse_platform::game_watcher::GameWatcher::new();
                loop {
                    std::thread::sleep(openmouse_platform::game_watcher::POLL_INTERVAL);
                    for ev in watcher.poll(&games) {
                        match &ev {
                            openmouse_platform::game_watcher::GameEvent::Launched(name) => {
                                let _ = cmd_tx.send(EngineCmd::ActiveGame(Some(name.clone())));
                            }
                            openmouse_platform::game_watcher::GameEvent::Exited(_) => {
                                let _ = cmd_tx.send(EngineCmd::ActiveGame(None));
                            }
                        }
                        if cmd_tx.send(EngineCmd::Refresh { quiet: true, force: false }).is_err() { return; }
                    }
                }
            })
            .ok();
    }

    {
        let cmd_tx = worker.cmd_tx.clone();
        let games_shared = games_shared.clone();
        let _focus = openmouse_platform::focus::spawn_focus_watcher(move |ev| {
            let is_game = games_shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|g| {
                    let exe = g.exe_rel.as_deref().unwrap_or("");
                    (!exe.is_empty() && ev.app_class.to_lowercase().contains(&exe.to_lowercase()))
                        || ev.title.to_lowercase().contains(&g.name.to_lowercase())
                });
            let _ = cmd_tx.send(EngineCmd::FocusActive(is_game));
        });
    }

    {
        let cmd_tx = worker.cmd_tx.clone();
        std::thread::Builder::new()
            .name("openmoused-hotplug".into())
            .spawn(move || {
                let mut monitor = openmouse_platform::hotplug::HotplugMonitor::new();
                loop {
                    std::thread::sleep(openmouse_platform::hotplug::poll_interval(true));
                    if monitor.poll().is_some() && cmd_tx.send(EngineCmd::Refresh { quiet: true, force: false }).is_err() { break; }
                }
            })
            .ok();
    }

    {
        // Event-driven USB topology: udev kernel events -> debounced EngineCmd (S-Class §4.1).
        let cmd_tx = worker.cmd_tx.clone();
        let _ = openmouse_platform::usb_hotplug::spawn_usb_watcher(move || {
            let _ = cmd_tx.send(EngineCmd::UsbTopologyChanged);
        });
    }

    {
        let cmd_tx2 = cmd_tx.clone();
        std::thread::spawn(move || {
            let mut signals = signal_hook::iterator::Signals::new([
                signal_hook::consts::SIGTERM,
                signal_hook::consts::SIGINT,
            ])
            .expect("signal iterator");
            if signals.forever().next().is_some() {
                logging::log_line("received SIGTERM, restoring profiles and shutting down");
                eprintln!("openmoused: received SIGTERM, restoring profiles and shutting down");
                let (done_tx, done_rx) = sync_channel::<()>(0);
                let _ = cmd_tx2.send(EngineCmd::ShutdownAndRestore(done_tx));
                let _ = done_rx.recv_timeout(Duration::from_secs(2));
                std::process::exit(0);
            }
        });
    }

    let name = match daemon_socket_name(&default_dir()) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("openmoused: socket name: {e}");
            std::process::exit(1);
        }
    };
    let listener = match ListenerOptions::new().name(name).try_overwrite(true).create_sync() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("openmoused: bind daemon socket: {e}");
            std::process::exit(1);
        }
    };
    let _keep_worker = worker;
    let active_clients = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        if active_clients.load(Ordering::SeqCst) >= MAX_CLIENTS {
            let _ = write_line(&stream, "{\"op\":\"error\",\"message\":\"too many clients\"}");
            continue;
        }
        active_clients.fetch_add(1, Ordering::SeqCst);
        let cmd_tx = cmd_tx.clone();
        let shared = shared.clone();
        let hub = hub.clone();
        let counter = active_clients.clone();
        std::thread::Builder::new()
            .name("openmoused-client".into())
            .spawn(move || {
                handle_client(stream, cmd_tx, shared, hub);
                counter.fetch_sub(1, Ordering::SeqCst);
            })
            .ok();
    }
}
fn lab_motion_and_buttons(device_key: &str, bytes: &[u8]) -> (u32, Option<u8>) {
    // 1d57: [buttons, dx i16 LE, dy i16 LE]; boot: [id, buttons, dx i8, dy i8].
    if device_key.starts_with("1d57:") {
        if bytes.len() < 5 {
            return (0, None);
        }
        let dx = i16::from_le_bytes([bytes[1], bytes[2]]);
        let dy = i16::from_le_bytes([bytes[3], bytes[4]]);
        return (dx.unsigned_abs() as u32 + dy.unsigned_abs() as u32, Some(bytes[0] & 0x07));
    }
    if bytes.len() < 4 {
        return (0, None);
    }
    let motion = (bytes[2] as i8).unsigned_abs() as u32 + (bytes[3] as i8).unsigned_abs() as u32;
    (motion, Some(bytes[1] & 0x07))
}

#[cfg(test)]
mod tests {
    use super::lab_motion_and_buttons;

    #[test]
    fn lab_parse_compx_layout() {
        assert_eq!(lab_motion_and_buttons("1d57:fa60", &[0x01, 0xFF, 0xFF, 0x02, 0x00, 0, 0]), (3, Some(1)));
        assert_eq!(lab_motion_and_buttons("1d57:fa60", &[0x02, 0, 0, 0, 0, 0, 0]), (0, Some(2)));
    }

    #[test]
    fn lab_parse_boot_layout() {
        assert_eq!(lab_motion_and_buttons("046d:c547", &[0x01, 0x03, 0xFE, 0x05]), (7, Some(3)));
        assert_eq!(lab_motion_and_buttons("046d:c547", &[0x01, 0x03]), (0, None));
    }
}
