//! Fast, deterministic end-to-end tests exercising the real compiled `openmoused`
//! and `omctl` binaries against `OPENMOUSE_MOCK` in isolated temp runtime/config dirs.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct KillOnDrop(Option<Child>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn daemon_and_cli_bins() -> (&'static str, PathBuf) {
    let daemon_bin = env!("CARGO_BIN_EXE_openmoused");
    let omctl_bin = Path::new(daemon_bin)
        .parent()
        .expect("daemon bin parent dir")
        .join("omctl");
    assert!(
        omctl_bin.exists(),
        "omctl binary must be built alongside openmoused (build with `cargo build --bin omctl --bin openmoused`): {}",
        omctl_bin.display()
    );
    (daemon_bin, omctl_bin)
}

fn wait_for_sock(sock: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !sock.exists() {
        assert!(
            Instant::now() < deadline,
            "daemon socket never appeared at {}",
            sock.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn spawn_mock_daemon(tag: &str, mock_env: &str) -> (PathBuf, PathBuf, KillOnDrop) {
    let (daemon_bin, _) = daemon_and_cli_bins();
    let tmp = std::env::temp_dir().join(format!("openmouse-cli-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let runtime = tmp.join("run");
    let logs = tmp.join("logs");
    std::fs::create_dir_all(&runtime).expect("mkdir runtime");
    std::fs::create_dir_all(&logs).expect("mkdir logs");

    let child = Command::new(daemon_bin)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("OPENMOUSE_LOG_DIR", &logs)
        .env("OPENMOUSE_PROFILES_FILE", tmp.join("profiles.json"))
        .env("OPENMOUSE_RESTORES_FILE", tmp.join("game-restores.json"))
        .env("OPENMOUSE_SETTINGS_FILE", tmp.join("settings.json"))
        .env("OPENMOUSE_DEVICE_CACHE_FILE", tmp.join("device-cache.json"))
        .env("OPENMOUSE_MOCK", mock_env)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mock openmoused");
    let guard = KillOnDrop(Some(child));

    let sock = runtime.join("openmouse/openmouse-daemon.sock");
    wait_for_sock(&sock, Duration::from_secs(10));
    // Give initial refresh time to populate engine snapshot.
    std::thread::sleep(Duration::from_millis(250));

    (tmp, runtime, guard)
}

fn run_omctl(omctl_bin: &Path, runtime: &Path, args: &[&str]) -> std::process::Output {
    Command::new(omctl_bin)
        .args(args)
        .env("XDG_RUNTIME_DIR", runtime)
        .output()
        .unwrap_or_else(|e| panic!("failed to run omctl {args:?}: {e}"))
}

fn read_first_watch_json(omctl_bin: &Path, runtime: &Path, timeout: Duration) -> serde_json::Value {
    let mut watch_child = Command::new(omctl_bin)
        .args(["status", "--watch"])
        .env("XDG_RUNTIME_DIR", runtime)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn omctl status --watch");

    let stdout = watch_child.stdout.take().expect("watch stdout");
    let mut watch_guard = KillOnDrop(Some(watch_child));

    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let res = match reader.read_line(&mut line) {
            Ok(0) => Err("omctl status --watch exited before emitting a line".to_string()),
            Ok(_) => Ok(line),
            Err(e) => Err(format!("read error from omctl status --watch: {e}")),
        };
        let _ = tx.send(res);
    });

    let first_line = rx
        .recv_timeout(timeout)
        .unwrap_or_else(|_| panic!("omctl status --watch did not emit a line within {timeout:?}"))
        .expect("first line from omctl status --watch");

    if let Some(mut child) = watch_guard.0.take() {
        let _ = child.kill();
        let _ = child.wait();
    }

    serde_json::from_str(first_line.trim())
        .unwrap_or_else(|e| panic!("invalid JSON from omctl status --watch ({e}): {first_line}"))
}

fn terminate_and_assert_clean(guard: &mut KillOnDrop) {
    let mut proc = guard.0.take().expect("daemon child present");
    let pid = proc.id();
    let kill_ok = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .expect("send SIGTERM")
        .success();
    assert!(kill_ok, "kill -TERM {pid} must succeed");

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(st) = proc.try_wait().expect("try_wait openmoused") {
            break st;
        }
        assert!(
            Instant::now() < deadline,
            "openmoused (pid {pid}) did not exit cleanly within 5s after SIGTERM"
        );
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "openmoused must exit 0 on SIGTERM, got {status}"
    );
}

#[test]
fn cli_e2e_mock_connected_status_watch_dpi_and_set() {
    let (_, omctl_bin) = daemon_and_cli_bins();
    let (tmp, runtime, mut daemon_guard) = spawn_mock_daemon("connected", "slx!");

    let list_out = run_omctl(&omctl_bin, &runtime, &["list"]);
    assert!(list_out.status.success(), "omctl list failed: {list_out:?}");
    let list_stdout = String::from_utf8_lossy(&list_out.stdout);
    assert!(
        list_stdout.contains("046d:c547"),
        "omctl list should contain mock SLX 046d:c547, got:\n{list_stdout}"
    );

    let status_out = run_omctl(&omctl_bin, &runtime, &["status"]);
    assert!(status_out.status.success(), "omctl status failed: {status_out:?}");
    let status_json: serde_json::Value =
        serde_json::from_slice(&status_out.stdout).expect("valid status JSON");
    assert_eq!(
        status_json.get("connected").and_then(|v| v.as_bool()),
        Some(true),
        "status JSON must have connected=true: {status_json}"
    );
    assert!(
        status_json.get("dpi").is_some_and(|v| v.is_number()),
        "status JSON must have numeric dpi: {status_json}"
    );

    let watch_json = read_first_watch_json(&omctl_bin, &runtime, Duration::from_secs(3));
    assert_eq!(
        watch_json.get("connected").and_then(|v| v.as_bool()),
        Some(true),
        "watch JSON must have connected=true: {watch_json}"
    );

    let dpi_show = run_omctl(&omctl_bin, &runtime, &["dpi"]);
    assert!(dpi_show.status.success(), "omctl dpi failed: {dpi_show:?}");
    let dpi_show_stdout = String::from_utf8_lossy(&dpi_show.stdout);
    assert!(
        dpi_show_stdout.contains("Stage ") && dpi_show_stdout.contains("DPI"),
        "unexpected omctl dpi output: {dpi_show_stdout}"
    );

    let dpi_next = run_omctl(&omctl_bin, &runtime, &["dpi", "next"]);
    assert!(dpi_next.status.success(), "omctl dpi next failed: {dpi_next:?}");
    assert!(
        String::from_utf8_lossy(&dpi_next.stdout).contains("Stage "),
        "unexpected omctl dpi next output: {}",
        String::from_utf8_lossy(&dpi_next.stdout)
    );

    let dpi_prev = run_omctl(&omctl_bin, &runtime, &["dpi", "prev"]);
    assert!(dpi_prev.status.success(), "omctl dpi prev failed: {dpi_prev:?}");
    assert!(
        String::from_utf8_lossy(&dpi_prev.stdout).contains("Stage "),
        "unexpected omctl dpi prev output: {}",
        String::from_utf8_lossy(&dpi_prev.stdout)
    );

    let dpi_stage1 = run_omctl(&omctl_bin, &runtime, &["dpi", "stage", "1"]);
    assert!(
        dpi_stage1.status.success(),
        "omctl dpi stage 1 failed: {dpi_stage1:?}"
    );
    assert!(
        String::from_utf8_lossy(&dpi_stage1.stdout).contains("Stage 1/"),
        "unexpected omctl dpi stage 1 output: {}",
        String::from_utf8_lossy(&dpi_stage1.stdout)
    );

    let dpi_1600 = run_omctl(&omctl_bin, &runtime, &["dpi", "1600"]);
    assert!(dpi_1600.status.success(), "omctl dpi 1600 failed: {dpi_1600:?}");
    assert!(
        String::from_utf8_lossy(&dpi_1600.stdout).contains("1600 DPI"),
        "unexpected omctl dpi 1600 output: {}",
        String::from_utf8_lossy(&dpi_1600.stdout)
    );

    let bad_set = run_omctl(
        &omctl_bin,
        &runtime,
        &["set", "dpi", "800", "--device", "9999:9999", "--confirmed"],
    );
    assert!(
        !bad_set.status.success(),
        "omctl set on non-existent device 9999:9999 must exit non-zero"
    );

    terminate_and_assert_clean(&mut daemon_guard);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cli_e2e_mock_empty_offline_status_watch_emits_connected_false() {
    let (_, omctl_bin) = daemon_and_cli_bins();
    let (tmp, runtime, mut daemon_guard) = spawn_mock_daemon("offline", "!");

    let status_out = run_omctl(&omctl_bin, &runtime, &["status"]);
    assert!(status_out.status.success(), "omctl status failed: {status_out:?}");
    let status_json: serde_json::Value =
        serde_json::from_slice(&status_out.stdout).expect("valid offline status JSON");
    assert_eq!(
        status_json.get("connected").and_then(|v| v.as_bool()),
        Some(false),
        "offline status JSON must have connected=false: {status_json}"
    );

    let watch_json = read_first_watch_json(&omctl_bin, &runtime, Duration::from_secs(3));
    assert_eq!(
        watch_json.get("connected").and_then(|v| v.as_bool()),
        Some(false),
        "offline watch JSON must emit connected=false: {watch_json}"
    );

    let dpi_out = run_omctl(&omctl_bin, &runtime, &["dpi"]);
    assert!(
        !dpi_out.status.success(),
        "omctl dpi must exit non-zero when no devices are connected"
    );

    terminate_and_assert_clean(&mut daemon_guard);
    let _ = std::fs::remove_dir_all(&tmp);
}
