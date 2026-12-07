#[cfg(not(unix))]
use interprocess::TryClone as _;
#[cfg(not(unix))]
use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};
#[cfg(windows)]
use interprocess::local_socket::{GenericNamespaced, ToNsName};
use openmouse_core::engine::{DeviceWorker, EngineCmd, EngineEvent, SharedStatus, TileState};
use openmouse_core::logging;
use openmouse_core::profiles::Profiles;
use openmouse_core::rpc::{DeviceSummary, RPC_PROTOCOL_VERSION, RpcEvent, RpcRequest};
use openmouse_platform::single_instance::{HidOwnerLock, ProcessLock, default_dir};
use std::io::{BufRead, BufReader, Write};
#[cfg(not(unix))]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_LINE_BYTES: usize = 8192;
pub const MAX_CLIENTS: usize = 32;
pub const SUB_CHANNEL_CAP: usize = 64;

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Single-writer handle for one connected client. Every direct reply AND every
/// broadcast event flows through this single bounded channel, preventing
/// concurrent fd write interleaving and enabling explicit disconnect on overflow.
#[derive(Clone)]
struct ClientSink {
    tx: SyncSender<String>,
    close: Arc<dyn Fn() + Send + Sync>,
}

impl ClientSink {
    fn send_line(&self, line: &str) -> bool {
        let mut framed = line.to_string();
        if !framed.ends_with('\n') {
            framed.push('\n');
        }
        if self.tx.try_send(framed).is_ok() {
            true
        } else {
            (self.close)();
            false
        }
    }

    fn close_conn(&self) {
        (self.close)();
    }
}

#[derive(Default)]
struct Hub {
    rpc_subscribers: Mutex<Vec<ClientSink>>,
    status_subscribers: Mutex<Vec<ClientSink>>,
    sniff_clients: Mutex<Vec<(String, ClientSink)>>,
    tiles: Mutex<Vec<(String, TileState)>>,
    selected: Mutex<Option<String>>,
    profiles: Mutex<Profiles>,
}

impl Hub {
    fn broadcast(&self, line: &str) {
        let mut subs = self.rpc_subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|c| c.send_line(line));
    }

    fn broadcast_status(&self, line: &str) {
        let mut subs = self.status_subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|c| c.send_line(line));
    }

    fn sniff(&self, device_key: &str, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let event = RpcEvent::PacketDiff {
            device_key: device_key.to_string(),
            lines: lines.to_vec(),
        };
        let text = event.to_line();
        let mut clients = self.sniff_clients.lock().unwrap_or_else(|e| e.into_inner());
        // Preserve sniff clients watching OTHER devices; only drop overflowing/closed clients for this key.
        clients.retain(|(k, c)| if k == device_key { c.send_line(&text) } else { true });
    }
}

#[cfg(unix)]
fn spawn_client_writer(stream: std::os::unix::net::UnixStream) -> ClientSink {
    let close_stream = stream.try_clone().ok();
    let close: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if let Some(ref s) = close_stream {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    let (tx, rx) = sync_channel::<String>(SUB_CHANNEL_CAP);
    let close_on_err = close.clone();
    std::thread::Builder::new()
        .name("openmoused-writer".into())
        .spawn(move || {
            let mut w = stream;
            let _ = w.set_write_timeout(Some(Duration::from_secs(5)));
            while let Ok(line) = rx.recv() {
                if w.write_all(line.as_bytes()).is_err() || w.flush().is_err() {
                    close_on_err();
                    break;
                }
            }
        })
        .ok();
    ClientSink { tx, close }
}

#[cfg(not(unix))]
fn spawn_client_writer(stream: Stream) -> ClientSink {
    let close: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (tx, rx) = sync_channel::<String>(SUB_CHANNEL_CAP);
    std::thread::Builder::new()
        .name("openmoused-writer".into())
        .spawn(move || {
            let mut w = stream;
            while let Ok(line) = rx.recv() {
                if w.write_all(line.as_bytes()).is_err() || w.flush().is_err() {
                    break;
                }
            }
        })
        .ok();
    ClientSink { tx, close }
}

enum LineRead {
    Line(String),
    TooLarge,
    Eof,
}

fn read_line_capped<R: BufRead>(reader: &mut R, cap: usize) -> LineRead {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let Ok(buf) = reader.fill_buf() else {
            return LineRead::Eof;
        };
        if buf.is_empty() {
            return if out.is_empty() {
                LineRead::Eof
            } else {
                LineRead::Line(String::from_utf8_lossy(&out).into_owned())
            };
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

#[cfg(not(unix))]
fn daemon_socket_name(dir: &Path) -> Result<Name<'static>, String> {
    #[cfg(windows)]
    {
        let _ = dir;
        "openmouse-daemon"
            .to_ns_name::<GenericNamespaced>()
            .map(|n| n.into_owned())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err("local sockets unsupported on this platform".into())
    }
}

/// Returns `false` if the connection should be closed immediately (e.g. version mismatch).
fn handle_rpc(
    req: RpcRequest,
    sink: &ClientSink,
    cmd_tx: &std::sync::mpsc::Sender<EngineCmd>,
    shared: &SharedStatus,
    hub: &Arc<Hub>,
    is_subscribed: &mut bool,
) -> bool {
    match req {
        RpcRequest::Hello { version } => {
            if version == RPC_PROTOCOL_VERSION {
                sink.send_line(&RpcEvent::Welcome { version: RPC_PROTOCOL_VERSION }.to_line());
                true
            } else {
                sink.send_line(
                    &RpcEvent::VersionMismatch {
                        daemon_version: RPC_PROTOCOL_VERSION,
                        client_version: version,
                    }
                    .to_line(),
                );
                false
            }
        }
        RpcRequest::Ping => {
            sink.send_line(&RpcEvent::Pong { version: RPC_PROTOCOL_VERSION }.to_line());
            true
        }
        RpcRequest::ListDevices => {
            let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sink.send_line(&RpcEvent::Devices { devices: summaries(&tiles) }.to_line());
            true
        }
        RpcRequest::GetState => {
            let snap = shared.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sink.send_line(&RpcEvent::State { snapshot: snap }.to_line());
            true
        }
        RpcRequest::Write { device_key, control_id, value, confirmed } => {
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                sink.send_line(&RpcEvent::Error { message: "daemon shutting down".into() }.to_line());
                return true;
            }
            if *is_subscribed {
                // Interactive subscribed GUI clients use non-blocking coalesced writes
                // (instant ~15 ms hardware apply + optimistic Snapshot + deferred WriteFinished).
                if cmd_tx
                    .send(EngineCmd::Write {
                        key: device_key,
                        control_id,
                        value,
                        confirmed,
                    })
                    .is_err()
                {
                    sink.send_line(&RpcEvent::Error { message: "engine unavailable".into() }.to_line());
                } else {
                    sink.send_line(
                        &RpcEvent::WriteResult {
                            status: "queued".into(),
                            message: None,
                        }
                        .to_line(),
                    );
                }
                return true;
            }
            let (rtx, rrx) = sync_channel(1);
            if cmd_tx
                .send(EngineCmd::WriteSync {
                    key: device_key,
                    control_id,
                    value,
                    confirmed,
                    reply: rtx,
                })
                .is_err()
            {
                sink.send_line(&RpcEvent::Error { message: "engine unavailable".into() }.to_line());
                return true;
            }
            match rrx.recv_timeout(Duration::from_secs(30)) {
                Ok(outcome) => {
                    sink.send_line(
                        &RpcEvent::WriteResult {
                            status: outcome.status,
                            message: Some(outcome.message),
                        }
                        .to_line(),
                    );
                }
                Err(_) => {
                    sink.send_line(
                        &RpcEvent::Error {
                            message: "write timed out waiting for hardware verification".into(),
                        }
                        .to_line(),
                    );
                }
            }
            true
        }
        RpcRequest::WriteBatch { device_key, edits, confirmed } => {
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                sink.send_line(&RpcEvent::Error { message: "daemon shutting down".into() }.to_line());
                return true;
            }
            if *is_subscribed {
                if cmd_tx
                    .send(EngineCmd::WriteBatch {
                        key: device_key,
                        edits,
                        confirmed,
                    })
                    .is_err()
                {
                    sink.send_line(&RpcEvent::Error { message: "engine unavailable".into() }.to_line());
                } else {
                    sink.send_line(
                        &RpcEvent::WriteResult {
                            status: "queued".into(),
                            message: None,
                        }
                        .to_line(),
                    );
                }
                return true;
            }
            let (rtx, rrx) = sync_channel(1);
            if cmd_tx
                .send(EngineCmd::WriteBatchSync {
                    key: device_key,
                    edits,
                    confirmed,
                    reply: rtx,
                })
                .is_err()
            {
                sink.send_line(&RpcEvent::Error { message: "engine unavailable".into() }.to_line());
                return true;
            }
            match rrx.recv_timeout(Duration::from_secs(30)) {
                Ok(outcome) => {
                    sink.send_line(
                        &RpcEvent::WriteResult {
                            status: outcome.status,
                            message: Some(outcome.message),
                        }
                        .to_line(),
                    );
                }
                Err(_) => {
                    sink.send_line(
                        &RpcEvent::Error {
                            message: "batch write timed out waiting for hardware verification".into(),
                        }
                        .to_line(),
                    );
                }
            }
            true
        }
        RpcRequest::Refresh { quiet, force } => {
            let _ = cmd_tx.send(EngineCmd::Refresh { quiet, force });
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::Rescan => {
            let _ = cmd_tx.send(EngineCmd::Rescan);
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::ApplyProfile { game } => {
            let _ = cmd_tx.send(EngineCmd::ActiveGame(Some(game)));
            sink.send_line(&RpcEvent::Ok.to_line());
            true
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
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::SaveSettings { settings } => {
            let _ = cmd_tx.send(EngineCmd::SaveSettings(settings));
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::Select { device_key } => {
            let _ = cmd_tx.send(EngineCmd::Select { key: device_key });
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::SetProfile { game, device_key, profile } => {
            let _ = cmd_tx.send(EngineCmd::SetProfile { game, device_key, profile });
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::DeleteProfile { game, device_key } => {
            let _ = cmd_tx.send(EngineCmd::DeleteProfile { game, device_key });
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::SetProfileOverride { game, device_key, overridden } => {
            let _ = cmd_tx.send(EngineCmd::SetProfileOverride { game, device_key, overridden });
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::ReleaseProfile => {
            let _ = cmd_tx.send(EngineCmd::ReleaseProfile);
            sink.send_line(&RpcEvent::Ok.to_line());
            true
        }
        RpcRequest::Subscribe => {
            *is_subscribed = true;
            // Enqueue initial state/snapshot/profiles through the SAME single writer channel
            // BEFORE pushing to hub.rpc_subscribers so order is guaranteed and zero interleaving occurs.
            let snap = shared.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sink.send_line(&RpcEvent::State { snapshot: snap }.to_line());
            let tiles = hub.tiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let selected = hub.selected.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sink.send_line(&RpcEvent::Snapshot { tiles, selected }.to_line());
            let profiles = hub.profiles.lock().unwrap_or_else(|e| e.into_inner()).clone();
            sink.send_line(&RpcEvent::ProfilesChanged { profiles }.to_line());
            hub.rpc_subscribers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(sink.clone());
            true
        }
        RpcRequest::SubscribeStatus => {
            sink.send_line(&snapshot_json(shared));
            hub.status_subscribers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(sink.clone());
            true
        }
        RpcRequest::Sniff { device_key } => {
            sink.send_line(&RpcEvent::Ok.to_line());
            hub.sniff_clients
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((device_key, sink.clone()));
            true
        }
    }
}

fn handle_client_reader<R: std::io::Read>(
    reader_stream: R,
    sink: ClientSink,
    cmd_tx: std::sync::mpsc::Sender<EngineCmd>,
    shared: SharedStatus,
    hub: Arc<Hub>,
) {
    let mut reader = BufReader::new(reader_stream);
    let mut is_subscribed = false;
    loop {
        let line = match read_line_capped(&mut reader, MAX_LINE_BYTES) {
            LineRead::Line(l) => l,
            LineRead::TooLarge => {
                sink.send_line("{\"op\":\"error\",\"message\":\"request too large\"}");
                // Allow writer thread a brief moment to flush the error before shutdown.
                std::thread::sleep(Duration::from_millis(20));
                sink.close_conn();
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
                Ok(req) => {
                    if !handle_rpc(req, &sink, &cmd_tx, &shared, &hub, &mut is_subscribed) {
                        std::thread::sleep(Duration::from_millis(20));
                        sink.close_conn();
                        break;
                    }
                }
                Err(e) => {
                    sink.send_line(&RpcEvent::Error { message: e.to_string() }.to_line());
                }
            }
        } else {
            match trimmed {
                "status" => {
                    sink.send_line(&snapshot_json(&shared));
                }
                "subscribe" => {
                    sink.send_line(&snapshot_json(&shared));
                    hub.status_subscribers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(sink.clone());
                }
                _ => {
                    sink.send_line("{\"op\":\"error\",\"message\":\"invalid json\"}");
                }
            }
        }
    }
}

fn sleep_interruptible(total: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < total {
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return true;
        }
        let rem = total.saturating_sub(start.elapsed());
        std::thread::sleep(rem.min(Duration::from_millis(200)));
    }
    SHUTTING_DOWN.load(Ordering::SeqCst)
}

fn main() {
    logging::init();
    let runtime_dir = default_dir();

    // 1. Daemon-specific kernel flock (never collides with UI lock, never unlinked).
    let _daemon_lock = match ProcessLock::try_acquire(&runtime_dir, "daemon") {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            let holder = ProcessLock::describe_holder(&runtime_dir, "daemon")
                .unwrap_or_else(|| "running instance".to_string());
            logging::log_line(&format!(
                "openmoused: daemon.lock already held by {holder}; exiting"
            ));
            logging::flush_global();
            return;
        }
        Err(e) => {
            logging::log_line(&format!("openmoused: daemon lock failed: {e}"));
            eprintln!("openmoused: daemon lock failed: {e}");
            logging::flush_global();
            std::process::exit(1);
        }
    };

    // 2. Exclusive cross-process HID ownership flock.
    let _hid_owner_lock = match HidOwnerLock::try_acquire(&runtime_dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            let holder_suffix = HidOwnerLock::describe_holder(&runtime_dir)
                .map(|h| format!(" by {h}"))
                .unwrap_or_default();
            let msg = format!(
                "openmoused: another process owns HID devices (hid-owner.lock held{holder_suffix}); exiting"
            );
            logging::log_line(&msg);
            eprintln!("{msg}");
            logging::flush_global();
            std::process::exit(1);
        }
        Err(e) => {
            logging::log_line(&format!("openmoused: failed to acquire HID owner lock: {e}"));
            eprintln!("openmoused: failed to acquire HID owner lock: {e}");
            logging::flush_global();
            std::process::exit(1);
        }
    };

    let worker = DeviceWorker::spawn();
    let shared = worker.status.clone();
    let hub = Arc::new(Hub::default());

    // Wire tap -> Lab sample telemetry + Sniff stream.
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
                    if SHUTTING_DOWN.load(Ordering::SeqCst) {
                        break;
                    }
                    match lab_rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(pkt) => {
                            if pkt.direction == openmouse_hid::WireDirection::In {
                                let (motion, buttons_now) = lab_motion_and_buttons(&pkt.device_key, &pkt.bytes);
                                if motion == 0 && buttons_now.is_none() {
                                    continue;
                                }
                                if let Some(prev) = last_in.insert(pkt.device_key.clone(), pkt.timestamp_ms) {
                                    let iv = pkt.timestamp_ms.saturating_sub(prev) as f64;
                                    if iv > 0.0 && iv < 100.0 {
                                        intervals.push(iv);
                                    }
                                }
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
                                let ev = RpcEvent::LabSample {
                                    interval_ms: mean,
                                    switch_intervals: std::mem::take(&mut switches),
                                    motion_counts: counts,
                                };
                                counts = 0;
                                intervals.clear();
                                hub_lab.broadcast(&ev.to_line());
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok();
        openmouse_hid::register_wire_tap(Arc::new(move |pkt| {
            let _ = lab_tx.send(pkt.clone());
            if matches!(
                pkt.direction,
                openmouse_hid::WireDirection::FeatureOut
                    | openmouse_hid::WireDirection::FeatureIn
                    | openmouse_hid::WireDirection::Out
            ) {
                let hex: Vec<String> = pkt.bytes.iter().map(|b| format!("{b:02x}")).collect();
                hub_tap.sniff(&pkt.device_key, &[format!("{:?} {}", pkt.direction, hex.join(" "))]);
            }
        }));
    }

    let cmd_tx = worker.cmd_tx.clone();
    let active_game_shared: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // EngineEvent -> Hub broadcaster.
    {
        let hub2 = hub.clone();
        let shared2 = shared.clone();
        let event_rx = worker.event_rx.clone();
        let active_game_ev = active_game_shared.clone();
        std::thread::Builder::new()
            .name("openmoused-events".into())
            .spawn(move || {
                let lock = match event_rx.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                let mut last_status = String::new();
                while let Ok(ev) = lock.recv() {
                    let rpc: Option<RpcEvent> = match &ev {
                        EngineEvent::Snapshot { tiles, selected } => {
                            hub2.tiles
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clone_from(tiles);
                            *hub2.selected.lock().unwrap_or_else(|e| e.into_inner()) = selected.clone();
                            Some(RpcEvent::Snapshot {
                                tiles: tiles.clone(),
                                selected: selected.clone(),
                            })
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
                            *active_game_ev.lock().unwrap_or_else(|e| e.into_inner()) = game.clone();
                            Some(RpcEvent::ActiveGameChanged { game: game.clone() })
                        }
                        EngineEvent::PacketDiff { device_key, lines } => Some(RpcEvent::PacketDiff {
                            device_key: device_key.clone(),
                            lines: lines.clone(),
                        }),
                        EngineEvent::DaemonDisconnected
                        | EngineEvent::LabSample { .. }
                        | EngineEvent::ConflictsChanged(_) => None,
                        EngineEvent::UsbTopologyChanged => Some(RpcEvent::UsbTopologyChanged),
                    };
                    if let Some(event) = rpc {
                        hub2.broadcast(&event.to_line());
                    }
                    let status = snapshot_json(&shared2);
                    if status != last_status {
                        hub2.broadcast_status(&status);
                        last_status = status;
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
                let mut games = openmouse_platform::install_scan::scan_all(&steam, &epic, &riot, &custom);
                *games_shared.lock().unwrap_or_else(|e| e.into_inner()) = games.clone();
                let mut last_rescan = Instant::now();
                let mut watcher = openmouse_platform::game_watcher::GameWatcher::new();
                loop {
                    if sleep_interruptible(openmouse_platform::game_watcher::POLL_INTERVAL) {
                        break;
                    }
                    if last_rescan.elapsed() >= Duration::from_secs(60) {
                        games = openmouse_platform::install_scan::scan_all(&steam, &epic, &riot, &custom);
                        *games_shared.lock().unwrap_or_else(|e| e.into_inner()) = games.clone();
                        last_rescan = Instant::now();
                    }
                    let events = watcher.poll(&games);
                    if !events.is_empty() {
                        // Compute resulting active game from BTreeSet so exiting Game A while
                        // Game B still runs keeps Game B active instead of wiping to None.
                        let next_active = watcher.active_game();
                        if cmd_tx.send(EngineCmd::ActiveGame(next_active)).is_err() {
                            return;
                        }
                    }
                }
            })
            .ok();
    }

    // Debounced Hyprland focus watcher with strict game-class matching and boolean transition dedup.
    {
        let cmd_tx = worker.cmd_tx.clone();
        let games_shared = games_shared.clone();
        let active_game_f = active_game_shared.clone();
        let last_is_game: Arc<Mutex<Option<bool>>> = Arc::new(Mutex::new(None));
        let _focus = openmouse_platform::focus::spawn_focus_watcher(move |ev| {
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                return;
            }
            let active = active_game_f.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let is_game = match active {
                Some(ref g) => {
                    let games = games_shared.lock().unwrap_or_else(|e| e.into_inner());
                    openmouse_platform::focus::window_matches_game(&ev, g, &games)
                }
                None => false,
            };
            let mut prev = last_is_game.lock().unwrap_or_else(|e| e.into_inner());
            if *prev != Some(is_game) {
                *prev = Some(is_game);
                let _ = cmd_tx.send(EngineCmd::FocusActive(is_game));
            }
        });
    }

    // Event-driven managed USB/hidraw watcher (owned RAII child — zero orphan udevadm on shutdown!).
    let usb_watcher = {
        let cmd_tx = worker.cmd_tx.clone();
        openmouse_platform::usb_hotplug::spawn_usb_watcher_managed(move || {
            if !SHUTTING_DOWN.load(Ordering::SeqCst) {
                let _ = cmd_tx.send(EngineCmd::UsbTopologyChanged);
                let _ = cmd_tx.send(EngineCmd::Refresh { quiet: true, force: false });
            }
        })
    };

    // Fallback slow hotplug poll ONLY if udevadm watcher isn't available.
    if usb_watcher.is_none() {
        let cmd_tx = worker.cmd_tx.clone();
        std::thread::Builder::new()
            .name("openmoused-hotplug-fallback".into())
            .spawn(move || {
                let mut monitor = openmouse_platform::hotplug::HotplugMonitor::new();
                loop {
                    if sleep_interruptible(openmouse_platform::hotplug::poll_interval(false)) {
                        break;
                    }
                    if monitor.poll().is_some()
                        && cmd_tx
                            .send(EngineCmd::Refresh { quiet: true, force: false })
                            .is_err()
                    {
                        break;
                    }
                }
            })
            .ok();
    }

    // Linux suspend/resume detector -> SystemResumed closes stale HID handles and forces fresh probe.
    let suspend_watcher = {
        let cmd_tx = worker.cmd_tx.clone();
        openmouse_platform::suspend::spawn_suspend_watcher(move || {
            if !SHUTTING_DOWN.load(Ordering::SeqCst) {
                logging::log_line("system resume detected; resetting HID handles and rescanning");
                let _ = cmd_tx.send(EngineCmd::SystemResumed);
            }
        })
    };

    // Cooperative SIGTERM / SIGINT signal listener (NO mid-stack std::process::exit(0)!).
    {
        std::thread::Builder::new()
            .name("openmoused-signals".into())
            .spawn(move || {
                let Ok(mut signals) = signal_hook::iterator::Signals::new([
                    signal_hook::consts::SIGTERM,
                    signal_hook::consts::SIGINT,
                ]) else {
                    return;
                };
                if signals.forever().next().is_some() {
                    logging::log_line("received shutdown signal, restoring profiles and shutting down");
                    eprintln!("openmoused: received shutdown signal, restoring profiles and shutting down");
                    SHUTTING_DOWN.store(true, Ordering::SeqCst);
                    // Interrupt any in-progress wireless scan immediately; ShutdownAndRestore
                    // re-enables pacing for safe hardware restoration.
                    openmouse_protocol::set_pacing_cancelled(true);
                }
            })
            .ok();
    }

    let active_clients = Arc::new(AtomicUsize::new(0));

    #[cfg(unix)]
    {
        let sock_path = runtime_dir.join("openmouse-daemon.sock");
        let _ = std::fs::remove_file(&sock_path);
        let listener = match std::os::unix::net::UnixListener::bind(&sock_path) {
            Ok(l) => l,
            Err(e) => {
                logging::log_line(&format!("openmoused: bind {}: {e}", sock_path.display()));
                eprintln!("openmoused: bind daemon socket: {e}");
                logging::flush_global();
                std::process::exit(1);
            }
        };
        if let Err(e) = listener.set_nonblocking(true) {
            logging::log_line(&format!("openmoused: nonblocking listener: {e}"));
        }

        while !SHUTTING_DOWN.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if active_clients.load(Ordering::SeqCst) >= MAX_CLIENTS {
                        let mut s = stream;
                        let _ = s.write_all(b"{\"op\":\"error\",\"message\":\"too many clients\"}\n");
                        let _ = s.flush();
                        continue;
                    }
                    active_clients.fetch_add(1, Ordering::SeqCst);
                    let guard = ClientGuard(active_clients.clone());
                    let Ok(reader_stream) = stream.try_clone() else {
                        continue;
                    };
                    let sink = spawn_client_writer(stream);
                    let cmd_tx = cmd_tx.clone();
                    let shared = shared.clone();
                    let hub = hub.clone();
                    let _ = std::thread::Builder::new()
                        .name("openmoused-client".into())
                        .spawn(move || {
                            let _guard = guard;
                            handle_client_reader(reader_stream, sink, cmd_tx, shared, hub);
                        });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    if SHUTTING_DOWN.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        drop(listener);
        let _ = std::fs::remove_file(&sock_path);
    }

    #[cfg(not(unix))]
    {
        let name = match daemon_socket_name(&runtime_dir) {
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
        for conn in listener.incoming() {
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                break;
            }
            let Ok(stream) = conn else { continue };
            if active_clients.load(Ordering::SeqCst) >= MAX_CLIENTS {
                let mut s = stream;
                let _ = s.write_all(b"{\"op\":\"error\",\"message\":\"too many clients\"}\n");
                continue;
            }
            active_clients.fetch_add(1, Ordering::SeqCst);
            let guard = ClientGuard(active_clients.clone());
            let Ok(reader_stream) = stream.try_clone() else {
                continue;
            };
            let sink = spawn_client_writer(stream);
            let cmd_tx = cmd_tx.clone();
            let shared = shared.clone();
            let hub = hub.clone();
            let _ = std::thread::Builder::new()
                .name("openmoused-client".into())
                .spawn(move || {
                    let _guard = guard;
                    handle_client_reader(reader_stream, sink, cmd_tx, shared, hub);
                });
        }
    }

    // Cooperative shutdown sequence: restore active game profiles with realistic 15 s budget,
    // reap child watchers (udevadm, dbus-monitor), close HID handles, and flush logs cleanly!
    let (done_tx, done_rx) = sync_channel::<()>(1);
    let _ = cmd_tx.send(EngineCmd::ShutdownAndRestore(done_tx));
    if done_rx.recv_timeout(Duration::from_secs(15)).is_err() {
        logging::log_line("openmoused: shutdown restore exceeded 15s budget; proceeding with cleanup");
    }
    openmouse_hid::clear_wire_tap();
    drop(usb_watcher);
    drop(suspend_watcher);
    worker.shutdown();
    drop(_hid_owner_lock);
    drop(_daemon_lock);
    logging::flush_global();
}

fn lab_motion_and_buttons(device_key: &str, bytes: &[u8]) -> (u32, Option<u8>) {
    // 1d57 receiver report 0x03 carries battery/model/write-ack frames (NOT cursor motion/buttons!).
    if device_key.starts_with("1d57:") {
        if bytes.first() == Some(&0x03) || bytes.len() < 5 {
            return (0, None);
        }
        let dx = i16::from_le_bytes([bytes[1], bytes[2]]);
        let dy = i16::from_le_bytes([bytes[3], bytes[4]]);
        return (
            dx.unsigned_abs() as u32 + dy.unsigned_abs() as u32,
            Some(bytes[0] & 0x07),
        );
    }
    if bytes.len() < 4 {
        return (0, None);
    }
    let motion =
        (bytes[2] as i8).unsigned_abs() as u32 + (bytes[3] as i8).unsigned_abs() as u32;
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
    fn lab_ignores_1d57_battery_report_0x03() {
        // Live Attack Shark R1 battery packet [03 10 40 01 0a] and Delux M600 Pro [03 20 40 01 64]
        assert_eq!(lab_motion_and_buttons("1d57:fa60", &[0x03, 0x10, 0x40, 0x01, 0x0a]), (0, None));
        assert_eq!(lab_motion_and_buttons("1d57:fa60", &[0x03, 0x20, 0x40, 0x01, 0x64]), (0, None));
        assert_eq!(lab_motion_and_buttons("1d57:fa60", &[0x03, 0x20, 0x50, 0x00, 0x06]), (0, None));
    }

    #[test]
    fn lab_parse_boot_layout() {
        assert_eq!(lab_motion_and_buttons("046d:c547", &[0x01, 0x03, 0xFE, 0x05]), (7, Some(3)));
        assert_eq!(lab_motion_and_buttons("046d:c547", &[0x01, 0x03]), (0, None));
    }
}
