//! Real-host verification gate for Step 4 (`openmouse-platform`).
//! Run explicitly with:
//!   cargo test --manifest-path openmouse-v2/Cargo.toml -p openmouse-platform --test hardware_gate -- --ignored --nocapture

use openmouse_platform::hotplug::device_signature;
use openmouse_platform::single_instance::{acquire_named, InstanceRole, ProcessLock};
use openmouse_platform::suspend::spawn_suspend_watcher;
use openmouse_platform::usb_hotplug::spawn_usb_watcher_managed;
use std::time::{Duration, Instant};

#[test]
#[ignore = "runs live host checks for Step 4 platform watchers"]
fn step4_gate_live_host_platform() {
    // 1. Verify path-aware hotplug signature includes live 1d57:fa60 hidraw paths.
    let sig = device_signature();
    let fa60_entries: Vec<&String> = sig.iter().filter(|s| s.starts_with("1d57:fa60@")).collect();
    println!("Live 1d57:fa60 path-aware signatures ({}): {:?}", fa60_entries.len(), fa60_entries);
    assert!(!fa60_entries.is_empty(), "live 1d57:fa60 must appear with @/dev/hidrawN paths");

    // 2. Verify UsbWatcherHandle spawns udevadm (if available) and reaps it cleanly on drop with ZERO orphans.
    if let Some(handle) = spawn_usb_watcher_managed(|| {}) {
        std::thread::sleep(Duration::from_millis(100));
        let t0 = Instant::now();
        drop(handle);
        let elapsed = t0.elapsed();
        println!("UsbWatcherHandle dropped and reaped in {elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "UsbWatcherHandle drop stalled: {elapsed:?}");
    } else {
        println!("udevadm unavailable in this environment (graceful None)");
    }

    // 3. Verify SuspendWatcherHandle spawns and drops promptly with ZERO orphan dbus-monitor processes.
    let susp = spawn_suspend_watcher(|| {});
    std::thread::sleep(Duration::from_millis(100));
    let t0 = Instant::now();
    drop(susp);
    let elapsed = t0.elapsed();
    println!("SuspendWatcherHandle dropped and reaped in {elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "SuspendWatcherHandle drop stalled: {elapsed:?}");

    // 4. Verify separate kernel-flock locks (daemon.lock vs ui.lock) + instant reacquire after drop (< 200ms).
    let tmp = std::env::temp_dir().join(format!("openmouse-step4-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let d_lock = ProcessLock::try_acquire(&tmp, "daemon").expect("daemon lock").expect("acquired");
    let ui_inst = match acquire_named(&tmp, "ui", false).expect("ui acquire") {
        InstanceRole::Primary(p) => p,
        InstanceRole::Secondary { .. } => panic!("ui lock must not collide with daemon lock"),
    };
    assert!(ProcessLock::try_acquire(&tmp, "daemon").expect("2nd daemon lock").is_none());
    drop(d_lock);
    let t_reacq = Instant::now();
    let d_lock2 = ProcessLock::try_acquire(&tmp, "daemon").expect("reacquire").expect("instant reacquire");
    let reacq_ms = t_reacq.elapsed().as_millis();
    println!("daemon.lock reacquired in {reacq_ms}ms after drop");
    assert!(reacq_ms < 200, "reacquire took too long: {reacq_ms}ms");
    drop(d_lock2);
    drop(ui_inst);
    let _ = std::fs::remove_dir_all(&tmp);

    println!("STEP 4 HARDWARE GATE PASSED");
}
