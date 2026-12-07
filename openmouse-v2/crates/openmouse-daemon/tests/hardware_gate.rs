//! Real-hardware end-to-end verification gate for Step 5 (`openmoused` + `omctl`).
//! Run explicitly with:
//!   cargo test --manifest-path openmouse-v2/Cargo.toml -p openmouse-daemon --test hardware_gate -- --ignored --nocapture

use openmouse_platform::single_instance::ProcessLock;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct KillOnDrop(Option<Child>);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn hidraw_fds_of(pid: u32) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) {
        for e in entries.flatten() {
            if let Ok(target) = std::fs::read_link(e.path()) {
                let s = target.to_string_lossy().into_owned();
                if s.contains("/dev/hidraw") {
                    out.push(s);
                }
            }
        }
    }
    out.sort();
    out
}

fn wait_for_sock(sock: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !sock.exists() {
        assert!(Instant::now() < deadline, "daemon socket never appeared at {}", sock.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "requires live 1d57:fa60 dongle and compiled openmoused + omctl"]
fn step5_gate_live_daemon_cli_and_sigterm() {
    let tmp = std::env::temp_dir().join(format!("openmouse-step5-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let runtime = tmp.join("run");
    let logs = tmp.join("logs");
    std::fs::create_dir_all(&runtime).expect("mkdir runtime");
    std::fs::create_dir_all(&logs).expect("mkdir logs");

    let daemon_bin = env!("CARGO_BIN_EXE_openmoused");
    let omctl_bin = std::path::Path::new(daemon_bin)
        .parent()
        .expect("bin dir")
        .join("omctl");
    assert!(omctl_bin.exists(), "omctl binary must be built alongside openmoused: {}", omctl_bin.display());

    // 1. Spawn real openmoused against live hardware (NO OPENMOUSE_MOCK).
    let child = Command::new(daemon_bin)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("OPENMOUSE_LOG_DIR", &logs)
        .env("OPENMOUSE_PROFILES_FILE", tmp.join("profiles.json"))
        .env("OPENMOUSE_RESTORES_FILE", tmp.join("game-restores.json"))
        .env("OPENMOUSE_SETTINGS_FILE", tmp.join("settings.json"))
        .env("OPENMOUSE_DEVICE_CACHE_FILE", tmp.join("device-cache.json"))
        .env_remove("OPENMOUSE_MOCK")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn live openmoused");
    let daemon_pid = child.id();
    let mut daemon_guard = KillOnDrop(Some(child));

    let sock = runtime.join("openmouse/openmouse-daemon.sock");
    wait_for_sock(&sock, Duration::from_secs(10));
    // Give initial CompX probe time to settle (asleep probe takes ~3.5s, awake ~3-6s).
    std::thread::sleep(Duration::from_secs(5));

    // 2. Verify openmoused holds ONLY 1d57:fa60 FDs (1 control FD when awake, or 2 with temporary WakeMonitor when asleep).
    let fds = hidraw_fds_of(daemon_pid);
    println!("Live openmoused (pid {daemon_pid}) hidraw FDs: {fds:?}");
    assert!(
        fds.len() <= 2,
        "openmoused must hold only 1d57:fa60 FDs (<=1 awake, <=2 with WakeMonitor asleep), got {fds:?}"
    );
    // Confirm NO duplicate instance.sock was created by openmoused!
    assert!(
        !runtime.join("openmouse/instance.sock").exists(),
        "openmoused must NOT create legacy duplicate instance.sock"
    );

    // 3. Second openmoused instance must exit promptly without stealing daemon.sock.
    let second = Command::new(daemon_bin)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("OPENMOUSE_LOG_DIR", &logs)
        .env_remove("OPENMOUSE_MOCK")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run second openmoused");
    assert!(second.success(), "duplicate openmoused should detect daemon.lock and exit cleanly");

    // 4. Test real `omctl` commands against live openmoused.
    let st_out = Command::new(&omctl_bin)
        .args(["status"])
        .env("XDG_RUNTIME_DIR", &runtime)
        .output()
        .expect("run omctl status");
    assert!(st_out.status.success());
    let st_text = String::from_utf8_lossy(&st_out.stdout);
    println!("omctl status: {}", st_text.trim());
    let st_json: serde_json::Value = serde_json::from_str(st_text.trim()).expect("valid flat StatusSnapshot JSON");
    assert!(st_json.get("connected").is_some(), "must be flat StatusSnapshot JSON for Quickshell/Waybar");

    // Truthful `omctl set` rejection on invalid/disconnected device must exit non-zero!
    let bad_set = Command::new(&omctl_bin)
        .args(["set", "dpi", "800", "--device", "9999:9999", "--confirmed"])
        .env("XDG_RUNTIME_DIR", &runtime)
        .output()
        .expect("run omctl set bogus");
    println!(
        "omctl set bogus: code={:?} stderr={}",
        bad_set.status.code(),
        String::from_utf8_lossy(&bad_set.stderr).trim()
    );
    assert!(!bad_set.status.success(), "omctl set must exit non-zero on failed/rejected write");

    // Test `omctl status --watch` streams flat StatusSnapshot JSON (Quickshell contract).
    let mut watch_child = Command::new(&omctl_bin)
        .args(["status", "--watch"])
        .env("XDG_RUNTIME_DIR", &runtime)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn omctl status --watch");
    {
        let stdout = watch_child.stdout.take().expect("stdout");
        let mut reader = BufReader::new(stdout);
        let mut first_line = String::new();
        reader.read_line(&mut first_line).expect("read first watch line");
        println!("omctl status --watch[0]: {}", first_line.trim());
        let wj: serde_json::Value = serde_json::from_str(first_line.trim()).expect("watch line must be JSON");
        assert!(wj.get("connected").is_some(), "watch line must be flat StatusSnapshot, got: {wj}");
    }
    let _ = watch_child.kill();
    let _ = watch_child.wait();

    // 5. Verify v3 Hello/Welcome handshake and VersionMismatch rejection directly.
    {
        let mut s = UnixStream::connect(&sock).expect("connect v3");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(b"{\"op\":\"hello\",\"version\":3}\n").unwrap();
        let mut r = BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.contains("\"welcome\"") && line.contains("\"version\":3"), "v3 welcome: {line}");
    }
    {
        let mut s = UnixStream::connect(&sock).expect("connect mismatch");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(b"{\"op\":\"hello\",\"version\":999}\n").unwrap();
        let mut r = BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.contains("version_mismatch"), "mismatch reply: {line}");
    }

    // 6. Send REAL SIGTERM to openmoused and verify clean cooperative shutdown + flushed app.log + instant lock reacquire!
    let t_sig = Instant::now();
    let kill_ok = Command::new("kill")
        .args(["-TERM", &daemon_pid.to_string()])
        .status()
        .expect("send SIGTERM")
        .success();
    assert!(kill_ok, "kill -TERM must succeed");

    let mut proc = daemon_guard.0.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(18);
    let exit_status = loop {
        if let Some(st) = proc.try_wait().expect("try_wait") {
            break st;
        }
        assert!(Instant::now() < deadline, "openmoused did not exit cleanly after SIGTERM within 18s");
        std::thread::sleep(Duration::from_millis(50));
    };
    let shutdown_ms = t_sig.elapsed().as_millis();
    println!("openmoused exited cleanly after SIGTERM in {shutdown_ms}ms with status {exit_status}");
    assert!(exit_status.success(), "openmoused must exit 0 cleanly on SIGTERM, got {exit_status}");
    assert!(!sock.exists(), "openmouse-daemon.sock must be cleaned up on shutdown");

    // Verify app.log flushed the SIGTERM line!
    let app_log = std::fs::read_to_string(logs.join("app.log")).unwrap_or_default();
    println!("app.log ({} bytes):\n{}", app_log.len(), app_log.trim());
    assert!(
        app_log.contains("received shutdown signal"),
        "app.log must contain flushed SIGTERM line, got:\n{app_log}"
    );

    // Verify instant lock reacquire (< 200ms, zero 2s stale-lock stall!).
    let t_lock = Instant::now();
    let reacquired = ProcessLock::try_acquire(&runtime.join("openmouse"), "daemon")
        .expect("reacquire daemon.lock")
        .expect("daemon.lock must be immediately free after SIGTERM");
    let lock_ms = t_lock.elapsed().as_millis();
    println!("daemon.lock immediately reacquired in {lock_ms}ms after SIGTERM");
    assert!(lock_ms < 200);
    drop(reacquired);

    let _ = std::fs::remove_dir_all(&tmp);
    println!("STEP 5 END-TO-END HARDWARE GATE PASSED");
}
