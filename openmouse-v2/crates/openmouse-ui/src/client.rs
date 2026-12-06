use interprocess::TryClone as _;
use openmouse_core::engine::{EngineCmd, EngineEvent};
use openmouse_core::rpc::{RpcEvent, RpcRequest, RPC_PROTOCOL_VERSION};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(unix)]
fn daemon_sock_path() -> std::path::PathBuf {
    if let Ok(x) = std::env::var("XDG_RUNTIME_DIR") {
        if !x.is_empty() {
            return std::path::PathBuf::from(x).join("openmouse/openmouse-daemon.sock");
        }
    }
    std::env::temp_dir().join("openmouse/openmouse-daemon.sock")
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

fn connect_or_spawn() -> Option<interprocess::local_socket::Stream> {
    if let Some(s) = connect_daemon() {
        return Some(s);
    }
    try_spawn_daemon();
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(s) = connect_daemon() {
            return Some(s);
        }
    }
    None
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
        EngineCmd::Refresh { .. } | EngineCmd::Rescan => Some(RpcRequest::Rescan),
        EngineCmd::Select { key } => Some(RpcRequest::Select { device_key: key.clone() }),
        EngineCmd::Write { key, control_id, value, confirmed } => Some(RpcRequest::Write {
            device_key: key.clone(),
            control_id: control_id.clone(),
            value: value.clone(),
            confirmed: *confirmed,
        }),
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
        EngineCmd::ActiveGame(None) => Some(RpcRequest::ReleaseProfile),
        EngineCmd::FocusActive(_) | EngineCmd::Shutdown | EngineCmd::ShutdownAndRestore(_) | EngineCmd::UsbTopologyChanged => None,
    }
}

fn event_to_engine(ev: RpcEvent) -> Option<EngineEvent> {
    match ev {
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
    let initial = connect_or_spawn()?;
    let (cmd_tx, cmd_rx) = channel::<EngineCmd>();
    let cmd_rx = Arc::new(Mutex::new(cmd_rx));
    let wake = Arc::new(wake);
    std::thread::Builder::new()
        .name("openmouse-rpc-bridge".into())
        .spawn(move || {
            let mut stream = Some(initial);
            let mut attempt: u32 = 0;
            loop {
                if stream.is_none() {
                    match connect_daemon() {
                        Some(s) => stream = Some(s),
                        None => {
                            try_spawn_daemon();
                            match connect_or_spawn() {
                                Some(s) => stream = Some(s),
                                None => {
                                    std::thread::sleep(Duration::from_millis(backoff_ms(attempt)));
                                    attempt = attempt.saturating_add(1).min(3);
                                    continue;
                                }
                            }
                        }
                    }
                }
                let current = stream.as_ref().expect("stream present at loop top");
                let _ = write_rpc(current, &RpcRequest::GetState);
                let _ = write_rpc(current, &RpcRequest::Ping);
                if write_rpc(current, &RpcRequest::Subscribe) {
                    attempt = 0;
                }

                let alive = Arc::new(AtomicBool::new(true));
                let writer = {
                    let alive = alive.clone();
                    let cmd_rx = cmd_rx.clone();
                    match current.try_clone() {
                        Ok(wstream) =>
                            std::thread::Builder::new()
                                .name("openmouse-rpc-write".into())
                                .spawn(move || {
                                    let mut w = wstream;
                                    while alive.load(Ordering::SeqCst) {
                                        let msg = {
                                            let lock = cmd_rx.lock().unwrap_or_else(|e| e.into_inner());
                                            lock.recv_timeout(Duration::from_millis(100))
                                        };
                                        match msg {
                                            Ok(cmd) => {
                                                if matches!(cmd, EngineCmd::Shutdown) {
                                                    break;
                                                }
                                                if let Some(req) = cmd_to_rpc(&cmd) {
                                                    let line = serde_json::to_string(&req).unwrap_or_default();
                                                    if w.write_all(line.as_bytes()).is_err()
                                                        || w.write_all(b"\n").is_err()
                                                    {
                                                        break;
                                                    }
                                                    let _ = w.flush();
                                                }
                                            }
                                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                                        }
                                    }
                                })
                                .ok(),
                        Err(_) => None,
                    }
                };

                let mut reader = BufReader::new(stream.take().expect("stream present at loop top"));
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(ev) = serde_json::from_str::<RpcEvent>(trimmed) {
                        if let RpcEvent::Pong { version } = ev {
                            if version != RPC_PROTOCOL_VERSION {
                                eprintln!("openmouse: openmoused protocol mismatch (daemon v{version}, ui v{RPC_PROTOCOL_VERSION}); please restart daemon");
                                if let Ok(mut q) = event_queue.lock() {
                                    q.push_back(EngineEvent::Toast("openmoused protocol mismatch; please restart daemon".to_string()));
                                }
                                wake();
                            }
                            continue;
                        }
                        if let Some(engine_ev) = event_to_engine(ev) {
                            if let Ok(mut q) = event_queue.lock() {
                                q.push_back(engine_ev);
                            }
                            wake();
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                if let Some(handle) = writer {
                    let _ = handle.join();
                }
                if let Ok(mut q) = event_queue.lock() {
                    q.push_back(EngineEvent::DaemonDisconnected);
                }
                wake();

                std::thread::sleep(Duration::from_millis(backoff_ms(attempt)));
                attempt = attempt.saturating_add(1).min(3);
                match connect_daemon() {
                    Some(s) => stream = Some(s),
                    None => {
                        try_spawn_daemon();
                        match connect_or_spawn() {
                            Some(s) => stream = Some(s),
                            None => {
                                std::thread::sleep(Duration::from_millis(backoff_ms(attempt)));
                                attempt = attempt.saturating_add(1).min(3);
                                continue;
                            }
                        }
                    }
                }
            }
        })
        .ok()?;
    Some(cmd_tx)
}

pub type BridgeReceiver = Receiver<EngineEvent>;

#[cfg(test)]
mod tests {
    use super::*;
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
            for conn in listener.incoming() {
                let Ok(mut stream) = conn else { continue };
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
                std::thread::sleep(Duration::from_millis(snap_after_ms));
                let snap = RpcEvent::Snapshot { tiles: vec![], selected: None };
                let _ = stream.write_all(snap.to_line().as_bytes());
                let _ = stream.write_all(b"\n");
                let _ = stream.flush();
                drop(reader);
                drop(stream);
                drop(listener);
                return;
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
                    if matches!(ev, EngineEvent::Snapshot { .. }) {
                        found = true;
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
        std::fs::create_dir_all(runtime.join("openmouse")).expect("mkdir runtime");
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        let sock = runtime.join("openmouse/openmouse-daemon.sock");

        let server1 = serve_once(&sock, 100);
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes2 = wakes.clone();
        let tx = spawn_bridge(queue.clone(), move || {
            wakes2.fetch_add(1, Ordering::SeqCst);
        })
        .expect("bridge connects to fake daemon");
        let _ = tx;
        assert!(wait_for_snapshot(&queue, Duration::from_secs(10)), "first snapshot received");
        let _ = server1.join();

        let server2 = serve_once(&sock, 50);
        assert!(
            wait_for_snapshot(&queue, Duration::from_secs(15)),
            "client reconnected and received fresh snapshot after restart"
        );
        let _ = server2.join();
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
}
