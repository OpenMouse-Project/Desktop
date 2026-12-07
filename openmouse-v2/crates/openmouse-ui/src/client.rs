use interprocess::TryClone as _;
use openmouse_core::engine::{EngineCmd, EngineEvent};
use openmouse_core::rpc::{RpcEvent, RpcRequest, RPC_PROTOCOL_VERSION};
use std::collections::VecDeque;
use std::io::{BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_LINE_BYTES: usize = 262_144;

#[allow(clippy::question_mark)]
pub fn read_line_capped<R: std::io::BufRead>(reader: &mut R, buf: &mut String) -> std::io::Result<usize> {
    let mut total = 0;
    loop {
        let avail = match reader.fill_buf() {
            Ok(n) => n,
            Err(e) => return Err(e),
        };
        if avail.is_empty() {
            break;
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let chunk = &avail[..=pos];
            if total + chunk.len() > MAX_LINE_BYTES {
                return Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, "line exceeds MAX_LINE_BYTES"));
            }
            let s = std::str::from_utf8(chunk).unwrap_or("");
            buf.push_str(s);
            total += chunk.len();
            reader.consume(pos + 1);
            break;
        } else {
            if total + avail.len() > MAX_LINE_BYTES {
                return Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, "line exceeds MAX_LINE_BYTES"));
            }
            let chunk_len = avail.len();
            let s = std::str::from_utf8(avail).unwrap_or("");
            buf.push_str(s);
            total += chunk_len;
            reader.consume(chunk_len);
        }
    }
    Ok(total)
}

#[cfg(unix)]
fn daemon_sock_path() -> std::path::PathBuf {
    openmouse_platform::single_instance::default_dir().join("openmouse-daemon.sock")
}

#[cfg(not(unix))]
fn daemon_sock_path() -> std::path::PathBuf {
    std::path::PathBuf::from("openmouse-daemon.sock")
}

fn connect_daemon() -> Option<interprocess::local_socket::Stream> {
    #[cfg(unix)]
    {
        use interprocess::local_socket::{GenericFilePath, ToFsName, prelude::*};
        let path = daemon_sock_path();
        let name = path
            .to_string_lossy()
            .into_owned()
            .as_str()
            .to_fs_name::<GenericFilePath>()
            .ok()?
            .into_owned();
        interprocess::local_socket::Stream::connect(name).ok()
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::{GenericNamespaced, ToNsName, prelude::*};
        let name = "openmouse-daemon"
            .to_ns_name::<GenericNamespaced>()
            .ok()?
            .into_owned();
        interprocess::local_socket::Stream::connect(name).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn try_spawn_daemon() {
    let exe = std::env::current_exe().ok();
    let candidate = std::env::var("OPENMOUSE_DAEMON_BIN").ok().or_else(|| {
        exe.and_then(|e| e.parent().map(|p| p.join("openmoused").to_string_lossy().into_owned()))
    });
    if let Some(bin) = candidate {
        let _ = std::process::Command::new(bin)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

pub fn backoff_ms(attempt: u32) -> u64 {
    match attempt {
        0 => 500,
        1 => 1000,
        2 => 2000,
        _ => 5000,
    }
}

fn cmd_to_rpc(cmd: &EngineCmd) -> Option<RpcRequest> {
    match cmd {
        EngineCmd::Refresh { quiet, force } => Some(RpcRequest::Refresh { quiet: *quiet, force: *force }),
        EngineCmd::Rescan => Some(RpcRequest::Rescan),
        EngineCmd::Select { key } => Some(RpcRequest::Select { device_key: key.clone() }),
        EngineCmd::Write { key, control_id, value, confirmed } => Some(RpcRequest::Write {
            device_key: key.clone(),
            control_id: control_id.clone(),
            value: value.clone(),
            confirmed: *confirmed,
        }),
        EngineCmd::WriteBatch { key, edits, confirmed } => Some(RpcRequest::WriteBatch {
            device_key: key.clone(),
            edits: edits.clone(),
            confirmed: *confirmed,
        }),
        EngineCmd::WriteSync { .. } | EngineCmd::WriteBatchSync { .. } | EngineCmd::DeviceWoke { .. } => None,
        EngineCmd::SaveSettings(settings) => {
            Some(RpcRequest::SaveSettings { settings: settings.clone() })
        }
        EngineCmd::SetProfile { game, device_key, profile } => Some(RpcRequest::SetProfile {
            game: game.clone(),
            device_key: device_key.clone(),
            profile: profile.clone(),
        }),
        EngineCmd::DeleteProfile { game, device_key } => Some(RpcRequest::DeleteProfile {
            game: game.clone(),
            device_key: device_key.clone(),
        }),
        EngineCmd::SetProfileOverride { game, device_key, overridden } => {
            Some(RpcRequest::SetProfileOverride {
                game: game.clone(),
                device_key: device_key.clone(),
                overridden: *overridden,
            })
        }
        EngineCmd::ActiveGame(Some(game)) => Some(RpcRequest::ApplyProfile { game: game.clone() }),
        EngineCmd::ActiveGame(None) | EngineCmd::ReleaseProfile => Some(RpcRequest::ReleaseProfile),
        EngineCmd::FocusActive(_) | EngineCmd::SystemResumed | EngineCmd::Shutdown | EngineCmd::ShutdownAndRestore(_) | EngineCmd::UsbTopologyChanged => None,
    }
}

fn event_to_engine(ev: RpcEvent) -> Option<EngineEvent> {
    match ev {
        RpcEvent::Welcome { .. } | RpcEvent::VersionMismatch { .. } => None,
        RpcEvent::Snapshot { tiles, selected } => Some(EngineEvent::Snapshot { tiles, selected }),
        RpcEvent::Warning { warning } => Some(EngineEvent::Warning(warning)),
        RpcEvent::WriteFinished { key, control_id, ok, message } => {
            Some(EngineEvent::WriteFinished { key, control_id, ok, message })
        }
        RpcEvent::Toast { message } => Some(EngineEvent::Toast(message)),
        RpcEvent::ProfilesChanged { profiles } => Some(EngineEvent::ProfilesChanged(profiles)),
        RpcEvent::OmarchyThemeChanged { seed } => Some(EngineEvent::OmarchyThemeChanged(seed)),
        RpcEvent::ActiveGameChanged { game } => Some(EngineEvent::ActiveGameChanged(game)),
        RpcEvent::PacketDiff { device_key, lines } => {
            Some(EngineEvent::PacketDiff { device_key, lines })
        }
        RpcEvent::LabSample { interval_ms, switch_intervals, motion_counts } => {
            Some(EngineEvent::LabSample { interval_ms, switch_intervals, motion_counts })
        }
        RpcEvent::UsbTopologyChanged => Some(EngineEvent::UsbTopologyChanged),
        RpcEvent::Error { message } => Some(EngineEvent::Toast(message)),
        RpcEvent::Pong { .. } | RpcEvent::Ok | RpcEvent::WriteResult { .. } | RpcEvent::Devices { .. } | RpcEvent::State { .. } => None,
    }
}

fn write_rpc(stream: &interprocess::local_socket::Stream, req: &RpcRequest) -> bool {
    let Ok(line) = serde_json::to_string(req) else { return false };
    let mut w = stream;
    w.write_all(line.as_bytes()).is_ok()
        && w.write_all(b"\n").is_ok()
        && w.flush().is_ok()
}

pub fn spawn_bridge(
    event_queue: Arc<Mutex<VecDeque<EngineEvent>>>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Option<Sender<EngineCmd>> {
    let (cmd_tx, cmd_rx) = channel::<EngineCmd>();
    let cmd_rx = Arc::new(Mutex::new(cmd_rx));
    let wake = Arc::new(wake);
    let shutdown = Arc::new(AtomicBool::new(false));
    let pending_writes: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));

    let shutdown_bridge = shutdown.clone();
    let pending_bridge = pending_writes.clone();
    let event_queue_clone = event_queue.clone();
    let wake_clone = wake.clone();
    let cmd_rx_clone = cmd_rx.clone();

    std::thread::Builder::new()
        .name("openmouse-rpc-bridge".into())
        .spawn(move || {
            let mut stream: Option<interprocess::local_socket::Stream> = None;
            let mut attempt: u32 = 0;

            let check_shutdown_from_rx = |rx_arc: &Arc<Mutex<Receiver<EngineCmd>>>,
                                          pending: &Arc<Mutex<Vec<(String, String)>>>,
                                          eq: &Arc<Mutex<VecDeque<EngineEvent>>>,
                                          shutdown_flag: &AtomicBool|
             -> bool {
                if shutdown_flag.load(Ordering::SeqCst) {
                    return true;
                }
                if let Ok(lock) = rx_arc.lock() {
                    loop {
                        match lock.try_recv() {
                            Ok(EngineCmd::Shutdown) => {
                                shutdown_flag.store(true, Ordering::SeqCst);
                                return true;
                            }
                            Ok(EngineCmd::Write { key, control_id, .. }) => {
                                if let Ok(mut q) = eq.lock() {
                                    q.push_back(EngineEvent::WriteFinished {
                                        key,
                                        control_id,
                                        ok: false,
                                        message: "daemon offline".to_string(),
                                    });
                                }
                            }
                            Ok(EngineCmd::WriteBatch { key, edits, .. }) => {
                                if let Ok(mut q) = eq.lock() {
                                    for (control_id, _) in edits {
                                        q.push_back(EngineEvent::WriteFinished {
                                            key: key.clone(),
                                            control_id,
                                            ok: false,
                                            message: "daemon offline".to_string(),
                                        });
                                    }
                                }
                            }
                            Ok(_) => {}
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                shutdown_flag.store(true, Ordering::SeqCst);
                                return true;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        }
                    }
                }
                let _ = pending;
                false
            };

            while !shutdown_bridge.load(Ordering::SeqCst) {
                if stream.is_none() {
                    match connect_daemon() {
                        Some(s) => {
                            stream = Some(s);
                        }
                        None => {
                            if check_shutdown_from_rx(
                                &cmd_rx_clone,
                                &pending_bridge,
                                &event_queue_clone,
                                &shutdown_bridge,
                            ) {
                                break;
                            }
                            try_spawn_daemon();
                            let mut found = None;
                            for _ in 0..30 {
                                if check_shutdown_from_rx(
                                    &cmd_rx_clone,
                                    &pending_bridge,
                                    &event_queue_clone,
                                    &shutdown_bridge,
                                ) {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(100));
                                if let Some(s) = connect_daemon() {
                                    found = Some(s);
                                    break;
                                }
                            }
                            if shutdown_bridge.load(Ordering::SeqCst) {
                                break;
                            }
                            match found {
                                Some(s) => {
                                    stream = Some(s);
                                }
                                None => {
                                    let wait = Duration::from_millis(backoff_ms(attempt));
                                    let t0 = std::time::Instant::now();
                                    while t0.elapsed() < wait {
                                        if check_shutdown_from_rx(
                                            &cmd_rx_clone,
                                            &pending_bridge,
                                            &event_queue_clone,
                                            &shutdown_bridge,
                                        ) {
                                            break;
                                        }
                                        std::thread::sleep(Duration::from_millis(50));
                                    }
                                    attempt = attempt.saturating_add(1).min(3);
                                    continue;
                                }
                            }
                        }
                    }
                }

                let current = stream.as_ref().unwrap();
                if !write_rpc(current, &RpcRequest::Hello { version: RPC_PROTOCOL_VERSION })
                    || !write_rpc(current, &RpcRequest::Subscribe)
                {
                    stream = None;
                    std::thread::sleep(Duration::from_millis(backoff_ms(attempt)));
                    attempt = attempt.saturating_add(1).min(3);
                    continue;
                }

                // Per-connection alive flag (distinct from permanent `shutdown_bridge`!)
                let conn_alive = Arc::new(AtomicBool::new(true));
                let writer = {
                    let conn_alive_w = conn_alive.clone();
                    let shutdown_w = shutdown_bridge.clone();
                    let cmd_rx = cmd_rx_clone.clone();
                    let pending_writes = pending_bridge.clone();
                    match current.try_clone() {
                        Ok(wstream) => std::thread::Builder::new()
                            .name("openmouse-rpc-write".into())
                            .spawn(move || {
                                let mut w = wstream;
                                while conn_alive_w.load(Ordering::SeqCst)
                                    && !shutdown_w.load(Ordering::SeqCst)
                                {
                                    let msg = {
                                        let lock = cmd_rx.lock().unwrap_or_else(|e| e.into_inner());
                                        lock.recv_timeout(Duration::from_millis(100))
                                    };
                                    match msg {
                                        Ok(cmd) => {
                                            if matches!(cmd, EngineCmd::Shutdown) {
                                                shutdown_w.store(true, Ordering::SeqCst);
                                                conn_alive_w.store(false, Ordering::SeqCst);
                                                break;
                                            }
                                            if let Some(req) = cmd_to_rpc(&cmd) {
                                                match &req {
                                                    RpcRequest::Write { device_key, control_id, .. } => {
                                                        if let Ok(mut pw) = pending_writes.lock() {
                                                            pw.push((device_key.clone(), control_id.clone()));
                                                        }
                                                    }
                                                    RpcRequest::WriteBatch { device_key, edits, .. } => {
                                                        if let Ok(mut pw) = pending_writes.lock() {
                                                            for (control_id, _) in edits {
                                                                pw.push((device_key.clone(), control_id.clone()));
                                                            }
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                                let line = serde_json::to_string(&req).unwrap_or_default();
                                                if w.write_all(line.as_bytes()).is_err()
                                                    || w.write_all(b"\n").is_err()
                                                    || w.flush().is_err()
                                                {
                                                    break;
                                                }
                                            }
                                        }
                                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                            shutdown_w.store(true, Ordering::SeqCst);
                                            conn_alive_w.store(false, Ordering::SeqCst);
                                            break;
                                        }
                                    }
                                }
                            })
                            .ok(),
                        Err(_) => None,
                    }
                };

                let mut reader = BufReader::new(stream.take().unwrap());
                let mut line = String::new();

                while !shutdown_bridge.load(Ordering::SeqCst) {
                    line.clear();
                    match read_line_capped(&mut reader, &mut line) {
                        Ok(0) | Err(_) => {
                            break;
                        }
                        Ok(_) => {}
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<RpcEvent>(trimmed) {
                        Ok(ev) => match ev {
                            RpcEvent::Welcome { .. } => {
                                attempt = 0;
                            }
                            RpcEvent::VersionMismatch { daemon_version, client_version } => {
                                openmouse_core::logging::log_line(&format!(
                                    "openmoused protocol mismatch (daemon v{daemon_version}, ui v{client_version}); please restart daemon"
                                ));
                                if let Ok(mut q) = event_queue_clone.lock() {
                                    q.push_back(EngineEvent::Toast(format!(
                                        "openmoused protocol mismatch (daemon v{daemon_version}, ui v{client_version}); please restart daemon"
                                    )));
                                }
                                wake_clone();
                                break;
                            }
                            RpcEvent::WriteFinished { ref key, ref control_id, .. } => {
                                if let Ok(mut pw) = pending_bridge.lock() {
                                    pw.retain(|(k, c)| !(k == key && c == control_id));
                                }
                                if let Some(engine_ev) = event_to_engine(ev) {
                                    if let Ok(mut q) = event_queue_clone.lock() {
                                        q.push_back(engine_ev);
                                    }
                                    wake_clone();
                                }
                            }
                            RpcEvent::Warning { ref warning } => {
                                if let Ok(mut pw) = pending_bridge.lock() {
                                    pw.retain(|(k, c)| !(k == &warning.key && c == &warning.control_id));
                                }
                                if let Some(engine_ev) = event_to_engine(ev) {
                                    if let Ok(mut q) = event_queue_clone.lock() {
                                        q.push_back(engine_ev);
                                    }
                                    wake_clone();
                                }
                            }
                            RpcEvent::WriteResult { ref status, ref message } => {
                                if status == "failed" || status == "rejected" {
                                    let msg = message.clone().unwrap_or_else(|| "write failed".to_string());
                                    if let Ok(mut pw) = pending_bridge.lock() {
                                        if let Some((key, control_id)) = pw.pop() {
                                            if let Ok(mut q) = event_queue_clone.lock() {
                                                q.push_back(EngineEvent::WriteFinished {
                                                    key,
                                                    control_id,
                                                    ok: false,
                                                    message: msg,
                                                });
                                            }
                                            wake_clone();
                                        }
                                    }
                                }
                            }
                            RpcEvent::Error { ref message } => {
                                openmouse_core::logging::log_line(&format!("rpc error event: {message}"));
                                if let Ok(mut q) = event_queue_clone.lock() {
                                    q.push_back(EngineEvent::Toast(message.clone()));
                                }
                                wake_clone();
                                if let Ok(mut pw) = pending_bridge.lock() {
                                    let items: Vec<(String, String)> = pw.drain(..).collect();
                                    drop(pw);
                                    for (key, control_id) in items {
                                        if let Ok(mut q) = event_queue_clone.lock() {
                                            q.push_back(EngineEvent::WriteFinished {
                                                key,
                                                control_id,
                                                ok: false,
                                                message: message.clone(),
                                            });
                                        }
                                    }
                                    wake_clone();
                                }
                            }
                            other => {
                                if let Some(engine_ev) = event_to_engine(other) {
                                    if let Ok(mut q) = event_queue_clone.lock() {
                                        q.push_back(engine_ev);
                                    }
                                    wake_clone();
                                }
                            }
                        },
                        Err(e) => {
                            openmouse_core::logging::log_line(&format!("rpc bridge parse error: {e}"));
                        }
                    }
                }

                // Stop ONLY the writer for this dead connection (preserve `shutdown_bridge` for reconnect!).
                conn_alive.store(false, Ordering::SeqCst);
                if let Some(handle) = writer {
                    let _ = handle.join();
                }

                // Drain pending writes and queued unsent Write commands
                {
                    if let Ok(mut pw) = pending_bridge.lock() {
                        let items: Vec<(String, String)> = pw.drain(..).collect();
                        drop(pw);
                        for (key, control_id) in items {
                            if let Ok(mut q) = event_queue_clone.lock() {
                                q.push_back(EngineEvent::WriteFinished {
                                    key,
                                    control_id,
                                    ok: false,
                                    message: "daemon disconnected".to_string(),
                                });
                            }
                        }
                    }
                    if let Ok(lock) = cmd_rx_clone.lock() {
                        while let Ok(cmd) = lock.try_recv() {
                            match cmd {
                                EngineCmd::Shutdown => {
                                    shutdown_bridge.store(true, Ordering::SeqCst);
                                }
                                EngineCmd::Write { key, control_id, .. } => {
                                    if let Ok(mut q) = event_queue_clone.lock() {
                                        q.push_back(EngineEvent::WriteFinished {
                                            key,
                                            control_id,
                                            ok: false,
                                            message: "daemon disconnected".to_string(),
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }

                if let Ok(mut q) = event_queue_clone.lock() {
                    q.push_back(EngineEvent::DaemonDisconnected);
                }
                wake_clone();

                if shutdown_bridge.load(Ordering::SeqCst) {
                    break;
                }

                let wait = Duration::from_millis(backoff_ms(attempt));
                let t0 = std::time::Instant::now();
                while t0.elapsed() < wait {
                    if check_shutdown_from_rx(
                        &cmd_rx_clone,
                        &pending_bridge,
                        &event_queue_clone,
                        &shutdown_bridge,
                    ) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                attempt = attempt.saturating_add(1).min(3);
            }
        })
        .ok()?;

    Some(cmd_tx)
}

pub type BridgeReceiver = Receiver<EngineEvent>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Write};
    use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName, prelude::*};
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    fn serve_once(sock: &std::path::Path, snap_after_ms: u64) -> std::thread::JoinHandle<()> {
        let owned = sock.to_path_buf();
        std::thread::spawn(move || {
            let name = owned
                .to_string_lossy()
                .into_owned()
                .as_str()
                .to_fs_name::<GenericFilePath>()
                .expect("name")
                .into_owned();
            let listener = ListenerOptions::new()
                .name(name)
                .try_overwrite(true)
                .create_sync()
                .expect("bind fake daemon");
            if let Some(conn) = listener.incoming().next() {
                let Ok(mut stream) = conn else { return };
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if line.contains("subscribe") {
                                break;
                            }
                        }
                    }
                }
                let welcome = RpcEvent::Welcome { version: RPC_PROTOCOL_VERSION };
                let _ = stream.write_all(welcome.to_line().as_bytes());
                let _ = stream.write_all(b"\n");
                std::thread::sleep(Duration::from_millis(snap_after_ms));
                let snap = RpcEvent::Snapshot { tiles: vec![], selected: None };
                let _ = stream.write_all(snap.to_line().as_bytes());
                let _ = stream.write_all(b"\n");
                let _ = stream.flush();
                // Keep connection open briefly or close immediately depending on test
                // For disconnect test, we want server to drop/close so client detects EOF
                drop(reader);
                drop(stream);
                drop(listener);
            }
        })
    }

    fn wait_for_snapshot(queue: &Arc<Mutex<VecDeque<EngineEvent>>>, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            {
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                let mut found = false;
                let mut rest = VecDeque::new();
                while let Some(ev) = q.pop_front() {
                    if !found && matches!(ev, EngineEvent::Snapshot { .. }) {
                        found = true;
                        continue;
                    }
                    rest.push_back(ev);
                }
                *q = rest;
                if found {
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn client_reconnects_after_daemon_restart() {
        let base = std::env::temp_dir().join(format!("openmouse-bridge-test-{}", std::process::id()));
        let runtime = base.join("run");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(runtime.join("openmouse")).expect("mkdir runtime");
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        std::env::set_var("OPENMOUSE_DAEMON_BIN", "/nonexistent/openmoused");
        let sock = runtime.join("openmouse/openmouse-daemon.sock");

        let server1 = serve_once(&sock, 100);
        // Wait briefly for fake server to bind socket.
        for _ in 0..40 {
            if sock.exists() { break; }
            std::thread::sleep(Duration::from_millis(25));
        }
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes2 = wakes.clone();
        let tx = spawn_bridge(queue.clone(), move || {
            wakes2.fetch_add(1, Ordering::SeqCst);
        })
        .expect("bridge spawns successfully");
        assert!(wait_for_snapshot(&queue, Duration::from_secs(10)), "first snapshot received");
        let _ = server1.join();

        let server2 = serve_once(&sock, 50);
        assert!(
            wait_for_snapshot(&queue, Duration::from_secs(15)),
            "client reconnected and received fresh snapshot after restart"
        );
        let _ = tx.send(EngineCmd::Shutdown);
        let _ = server2.join();
        std::env::remove_var("OPENMOUSE_DAEMON_BIN");
        std::env::remove_var("XDG_RUNTIME_DIR");
    }

    #[test]
    fn bridge_backoff_caps() {
        assert_eq!(backoff_ms(0), 500);
        assert_eq!(backoff_ms(1), 1000);
        assert_eq!(backoff_ms(2), 2000);
        assert_eq!(backoff_ms(3), 5000);
        assert_eq!(backoff_ms(42), 5000);
    }

    #[test]
    fn bridge_spawn_is_non_blocking_when_daemon_offline() {
        let base = std::env::temp_dir().join(format!("openmouse-bridge-nonblock-{}", std::process::id()));
        let runtime = base.join("run");
        std::fs::create_dir_all(runtime.join("openmouse")).expect("mkdir runtime");
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);

        let start = Instant::now();
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let tx = spawn_bridge(queue.clone(), || {}).expect("spawn bridge");
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_millis(100), "spawn_bridge must be non-blocking when daemon is offline, took {:?}", elapsed);

        let _ = tx.send(EngineCmd::Shutdown);
        std::thread::sleep(Duration::from_millis(50));
        std::env::remove_var("XDG_RUNTIME_DIR");
    }

    #[test]
    fn bridge_fails_inflight_writes_on_disconnect() {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let base = std::env::temp_dir().join(format!("openmouse-bridge-inflight-{}", std::process::id()));
        let runtime = base.join("run");
        std::fs::create_dir_all(runtime.join("openmouse")).expect("mkdir");
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        let sock = runtime.join("openmouse/openmouse-daemon.sock");

        let server = serve_once(&sock, 50);
        let tx = spawn_bridge(queue.clone(), || {}).expect("spawn");
        // Send Write immediately while connecting/running
        let _ = tx.send(EngineCmd::Write {
            key: "dev1".into(),
            control_id: "dpi".into(),
            value: serde_json::json!(800),
            confirmed: false,
        });
        let _ = server.join();
        let _ = tx.send(EngineCmd::Shutdown);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_failure = false;
        while Instant::now() < deadline {
            let mut q = queue.lock().unwrap();
            while let Some(ev) = q.pop_front() {
                if let EngineEvent::WriteFinished { ok: false, .. } = ev {
                    got_failure = true;
                }
            }
            if got_failure {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(got_failure, "should emit WriteFinished ok: false on disconnect");
        std::env::remove_var("XDG_RUNTIME_DIR");
    }
}
