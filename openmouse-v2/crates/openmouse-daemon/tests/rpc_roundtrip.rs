use interprocess::TryClone as _;
use interprocess::local_socket::{GenericFilePath, Stream, ToFsName, prelude::*};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct DaemonGuard(Child);
impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn connect(sock: &std::path::Path) -> Stream {
    let name = sock
        .to_string_lossy()
        .into_owned()
        .as_str()
        .to_fs_name::<GenericFilePath>()
        .expect("socket name")
        .into_owned();
    Stream::connect(name).expect("connect daemon socket")
}

#[test]
fn rpc_roundtrip_ping_list_subscribe() {
    let base = std::env::temp_dir().join(format!("openmoused-rpc-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("mkdir");
    let child = Command::new(env!("CARGO_BIN_EXE_openmoused"))
        .env("XDG_RUNTIME_DIR", &base)
        .env("OPENMOUSE_MOCK", "slx")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn openmoused");
    let _guard = DaemonGuard(child);
    let sock = base.join("openmouse/openmouse-daemon.sock");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !sock.exists() {
        assert!(Instant::now() < deadline, "daemon socket never appeared");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(300));

    let mut stream = connect(&sock);
    stream.write_all(b"{\"op\":\"ping\"}\n").expect("write ping");
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut line = String::new();
    reader.read_line(&mut line).expect("read pong");
    assert!(line.contains("\"pong\""), "ping reply: {line}");

    stream.write_all(b"{\"op\":\"get_state\"}\n").expect("write get_state");
    line.clear();
    reader.read_line(&mut line).expect("read state");
    assert!(line.contains("\"state\""), "state reply: {line}");

    stream.write_all(b"status\n").expect("write status");
    line.clear();
    reader.read_line(&mut line).expect("read legacy status");
    assert!(line.contains("\"connected\""), "legacy status: {line}");

    stream.write_all(b"{\"op\":\"subscribe\"}\n").expect("write subscribe");
    line.clear();
    reader.read_line(&mut line).expect("read subscribe state");
    assert!(line.contains("\"state\""), "subscribe initial: {line}");

    stream.write_all(b"{\"op\":\"rescan\"}\n").expect("write rescan");
    line.clear();
    let mut got_broadcast = false;
    for _ in 0..6 {
        line.clear();
        reader.read_line(&mut line).expect("read subscribe next");
        if line.contains("snapshot") || line.contains("state") || line.contains("devices") { got_broadcast = true; break; }
    }
    assert!(got_broadcast, "subscribe streamed a following line");
}

fn spawn_daemon(tag: &str) -> (DaemonGuard, PathBuf) {
    let base = std::env::temp_dir().join(format!("openmoused-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("mkdir");
    let child = Command::new(env!("CARGO_BIN_EXE_openmoused"))
        .env("XDG_RUNTIME_DIR", &base)
        .env("OPENMOUSE_MOCK", "slx")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn openmoused");
    let guard = DaemonGuard(child);
    let sock = base.join("openmouse/openmouse-daemon.sock");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !sock.exists() {
        assert!(Instant::now() < deadline, "daemon socket never appeared");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(200));
    (guard, sock)
}

fn line_source(sock: &std::path::Path) -> (Stream, std::sync::mpsc::Receiver<String>) {
    let stream = connect(sock);
    let clone = stream.try_clone().expect("clone stream");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(clone);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    (stream, rx)
}

fn next_line(rx: &std::sync::mpsc::Receiver<String>, dur: Duration) -> Option<String> {
    rx.recv_timeout(dur).ok()
}

fn wait_for(rx: &std::sync::mpsc::Receiver<String>, needle: &str, dur: Duration) -> Option<String> {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if let Some(line) = next_line(rx, Duration::from_millis(200)) {
            if line.contains(needle) {
                return Some(line);
            }
        } else {
            break;
        }
    }
    None
}

#[test]
fn daemon_rejects_oversized_rpc_line() {
    let (_guard, sock) = spawn_daemon("oversized");
    let (mut stream, rx) = line_source(&sock);
    let big = "x".repeat(16 * 1024 + 64);
    stream.write_all(big.as_bytes()).expect("write big");
    stream.write_all(b"\n").expect("write newline");
    let line = next_line(&rx, Duration::from_secs(3)).expect("error reply");
    assert!(line.contains("request too large"), "oversized rejected: {line}");
    let (mut stream2, rx2) = line_source(&sock);
    stream2.write_all(b"{\"op\":\"ping\"}\n").expect("ping");
    let pong = next_line(&rx2, Duration::from_secs(3)).expect("pong after oversized");
    assert!(pong.contains("pong"), "{pong}");
}

#[test]
fn daemon_confirmed_write_succeeds() {
    let (_guard, sock) = spawn_daemon("confirmed");
    let (mut stream, rx) = line_source(&sock);
    stream.write_all(b"{\"op\":\"subscribe\"}\n").expect("subscribe");
    let _ = next_line(&rx, Duration::from_secs(3));
    stream
        .write_all(b"{\"op\":\"write\",\"device_key\":\"046d:c547\",\"control_id\":\"button.0\",\"value\":\"Right click\",\"confirmed\":false}\n")
        .expect("write unconfirmed");
    let warn = wait_for(&rx, "\"warning\"", Duration::from_secs(4)).expect("warning event");
    assert!(warn.contains("button.0"), "{warn}");
    stream
        .write_all(b"{\"op\":\"write\",\"device_key\":\"046d:c547\",\"control_id\":\"button.0\",\"value\":\"Right click\",\"confirmed\":true}\n")
        .expect("write confirmed");
    let done = wait_for(&rx, "write_finished", Duration::from_secs(4)).expect("write finished");
    assert!(done.contains("\"ok\":true"), "{done}");
}

#[test]
fn daemon_slow_subscriber_does_not_block_broadcast() {
    let (_guard, sock) = spawn_daemon("slow");
    let (mut slow, _slow_rx) = line_source(&sock);
    slow.write_all(b"{\"op\":\"subscribe\"}\n").expect("slow subscribe");
    let (mut fast, fast_rx) = line_source(&sock);
    fast.write_all(b"{\"op\":\"subscribe\"}\n").expect("fast subscribe");
    let _ = next_line(&fast_rx, Duration::from_secs(3));
    for _ in 0..30 {
        let _ = fast.write_all(b"{\"op\":\"rescan\"}\n");
    }
    let snap = wait_for(&fast_rx, "\"snapshot\"", Duration::from_secs(5))
        .expect("fast subscriber received broadcast despite slow peer");
    assert!(snap.contains("046d:c547") || snap.contains("snapshot"), "{snap}");
    let (mut probe, probe_rx) = line_source(&sock);
    probe.write_all(b"{\"op\":\"ping\"}\n").expect("ping");
    let pong = next_line(&probe_rx, Duration::from_secs(3)).expect("pong");
    assert!(pong.contains("pong"), "{pong}");
}

#[test]
fn daemon_hello_version_gate_and_mismatch() {
    let (_guard, sock) = spawn_daemon("hello");
    let (mut s1, rx1) = line_source(&sock);
    s1.write_all(b"{\"op\":\"hello\",\"version\":3}\n").expect("hello v3");
    let w = next_line(&rx1, Duration::from_secs(3)).expect("welcome");
    assert!(w.contains("\"welcome\"") && w.contains("\"version\":3"), "{w}");

    let (mut s2, rx2) = line_source(&sock);
    s2.write_all(b"{\"op\":\"hello\",\"version\":999}\n").expect("hello bad");
    let mm = next_line(&rx2, Duration::from_secs(3)).expect("mismatch");
    assert!(mm.contains("version_mismatch"), "{mm}");
}

#[test]
fn daemon_truthful_write_result_rejects_unselected_device() {
    let (_guard, sock) = spawn_daemon("truthful");
    let (mut s, rx) = line_source(&sock);
    // Writing to a non-existent/unselected device must return truthful rejected/failed, NOT "written"!
    s.write_all(b"{\"op\":\"write\",\"device_key\":\"9999:9999\",\"control_id\":\"dpi\",\"value\":800,\"confirmed\":true}\n")
        .expect("write bogus");
    let reply = next_line(&rx, Duration::from_secs(5)).expect("write_result");
    assert!(
        reply.contains("\"rejected\"") || reply.contains("\"failed\"") || reply.contains("\"error\""),
        "must never claim written for non-existent device: {reply}"
    );
    assert!(!reply.contains("\"written\""), "must not lie: {reply}");
}
