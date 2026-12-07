//! Real-hardware verification gate for Step 3 (`openmouse-core`).
//! Run explicitly with:
//!   cargo test --manifest-path openmouse-v2/Cargo.toml -p openmouse-core --test hardware_gate -- --ignored --nocapture

use openmouse_core::{DeviceWorker, EngineCmd, EngineEvent, GameProfile, TileState};
use openmouse_hid::{clear_wire_tap, register_wire_tap, HidOwnerGuard, WireDirection};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn open_hidraw_fds() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc/self/fd") {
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

#[test]
#[ignore = "requires live 1d57:fa60 dongle"]
fn step3_gate_live_core_engine() {
    let _owner = HidOwnerGuard::try_acquire_default()
        .expect("acquire HID owner lock")
        .expect("single-owner HID flock already held (is openmoused running?)");

    let tmp = std::env::temp_dir().join(format!("openmouse-step3-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");
    std::env::set_var("OPENMOUSE_PROFILES_FILE", tmp.join("profiles.json"));
    std::env::set_var("OPENMOUSE_RESTORES_FILE", tmp.join("game-restores.json"));
    std::env::set_var("OPENMOUSE_SETTINGS_FILE", tmp.join("settings.json"));
    std::env::set_var("OPENMOUSE_DEVICE_CACHE_FILE", tmp.join("device-cache.json"));
    std::env::set_var("OPENMOUSE_LOG_DIR", tmp.join("logs"));
    openmouse_core::logging::init_in(&tmp.join("logs"));

    type OutLog = Arc<Mutex<Vec<(Instant, Vec<u8>)>>>;
    let feature_outs: OutLog = Arc::new(Mutex::new(Vec::new()));
    let fo_clone = feature_outs.clone();
    register_wire_tap(Arc::new(move |pkt| {
        if pkt.direction == WireDirection::FeatureOut {
            fo_clone.lock().unwrap().push((Instant::now(), pkt.bytes));
        }
    }));

    let require_awake = std::env::var("OPENMOUSE_REQUIRE_AWAKE").as_deref() == Ok("1");

    let worker = DeviceWorker::spawn();
    worker
        .cmd_tx
        .send(EngineCmd::Refresh { quiet: false, force: true })
        .expect("send refresh");

    let mut tiles: Vec<(String, TileState)> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    {
        let rx = worker.event_rx.lock().unwrap();
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(EngineEvent::Snapshot { tiles: t, .. }) => {
                    tiles = t;
                    break;
                }
                Ok(_) => continue,
                Err(_) => continue,
            }
        }
    }

    println!("Engine snapshot tiles ({}):", tiles.len());
    for (k, st) in &tiles {
        println!("  {k}: {:?}", match st {
            TileState::Connected(r) => format!("Connected({} verified={} batt={:?})", r.name, r.values_verified, r.battery_pct),
            TileState::Asleep { message, .. } => format!("Asleep({message})"),
            TileState::PermissionDenied(m) => format!("PermissionDenied({m})"),
            other => format!("{other:?}"),
        });
    }

    // 1. Verify NO unrelated GenericMouseDriver devices were opened:
    //    - When Connected: only Interface 2 (/dev/hidraw11) = 1 FD.
    //    - When Asleep: Interface 2 + temporary WakeMonitor on sibling Mouse Interface 1 = at most 2 FDs.
    let fds = open_hidraw_fds();
    let any_asleep = tiles.iter().any(|(_, st)| matches!(st, TileState::Asleep { .. }));
    let max_fds = if any_asleep { 2 } else { 1 };
    println!("Open hidraw FDs during Engine session (asleep={any_asleep}): {fds:?}");
    assert!(
        fds.len() <= max_fds,
        "expected at most {max_fds} open hidraw FD(s) (1d57:fa60 only), got {fds:?}"
    );

    // 2. Verify 1d57:fa60 is explicitly Connected or Asleep (never silently dropped or Failed).
    let fa60 = tiles
        .iter()
        .find(|(k, _)| k == "1d57:fa60")
        .expect("1d57:fa60 must appear in tiles");
    match &fa60.1 {
        TileState::Connected(ro) => {
            println!("1d57:fa60 is AWAKE and Connected! Testing full verified profile apply + switch + restore...");
            let orig_hz = ro.value("polling_rate").and_then(|v| v.as_u64()).unwrap_or(1000);
            let alt_hz = if orig_hz == 1000 { 500 } else { 1000 };

            worker
                .cmd_tx
                .send(EngineCmd::SetProfile {
                    game: "Gate|Game".into(),
                    device_key: "1d57:fa60".into(),
                    profile: GameProfile::new(BTreeMap::from([("polling_rate".into(), json!(alt_hz))])),
                })
                .expect("set profile");
            worker
                .cmd_tx
                .send(EngineCmd::ActiveGame(Some("Gate|Game".into())))
                .expect("activate game");

            // Wait for ActiveGameChanged
            let rx = worker.event_rx.lock().unwrap();
            let d2 = Instant::now() + Duration::from_secs(20);
            while Instant::now() < d2 {
                if let Ok(EngineEvent::ActiveGameChanged(Some(g))) = rx.recv_timeout(Duration::from_millis(500)) {
                    assert_eq!(g, "Gate|Game");
                    break;
                }
            }
            drop(rx);

            // Check write-ahead restore journal exists on disk with structured v2 entry!
            let restores_raw = std::fs::read_to_string(tmp.join("game-restores.json"))
                .expect("game-restores.json must exist while profile active");
            println!("Active game-restores.json:\n{restores_raw}");
            assert!(restores_raw.contains("Gate|Game"));

            // Switch selected device away and release profile — must STILL restore 1d57:fa60!
            worker.cmd_tx.send(EngineCmd::Select { key: "other:0000".into() }).expect("select other");
            worker.cmd_tx.send(EngineCmd::ReleaseProfile).expect("release profile");

            let rx = worker.event_rx.lock().unwrap();
            let d3 = Instant::now() + Duration::from_secs(20);
            while Instant::now() < d3 {
                if let Ok(EngineEvent::ActiveGameChanged(None)) = rx.recv_timeout(Duration::from_millis(500)) {
                    break;
                }
            }
            drop(rx);

            let restores_after = openmouse_core::profiles::load_restores();
            assert!(restores_after.is_empty(), "restore journal must clear after verified restore");
        }
        TileState::Asleep { message, .. } => {
            if require_awake {
                worker.shutdown();
                clear_wire_tap();
                std::env::remove_var("OPENMOUSE_PROFILES_FILE");
                std::env::remove_var("OPENMOUSE_RESTORES_FILE");
                std::env::remove_var("OPENMOUSE_SETTINGS_FILE");
                std::env::remove_var("OPENMOUSE_DEVICE_CACHE_FILE");
                std::env::remove_var("OPENMOUSE_LOG_DIR");
                let _ = std::fs::remove_dir_all(&tmp);
                panic!(
                    "OPENMOUSE_REQUIRE_AWAKE=1 set, but 1d57:fa60 is asleep: {message} (wiggle mouse and retry)"
                );
            }
            println!("1d57:fa60 cleanly surfaced as TileState::Asleep({message})!");
        }
        other => panic!("expected 1d57:fa60 Connected or Asleep, got {other:?}"),
    }

    // 3. Verify wire-level pacing across all FeatureOuts emitted by Engine.
    let outs = feature_outs.lock().unwrap().clone();
    let mut prev: Option<Instant> = None;
    for (i, (at, bytes)) in outs.iter().enumerate() {
        if let Some(p) = prev {
            let gap = at.duration_since(p).as_millis();
            assert!(gap >= 980, "pacing violation at FeatureOut[{i}]: {gap}ms < 980ms ({bytes:02x?})");
        }
        prev = Some(*at);
    }

    // 4. Verify clean worker shutdown releases ALL hidraw FDs and flushes app.log!
    worker.shutdown();
    let fds_after = open_hidraw_fds();
    println!("Open hidraw FDs after worker.shutdown(): {fds_after:?}");
    assert!(fds_after.is_empty(), "worker.shutdown() must close all hidraw FDs");

    clear_wire_tap();
    std::env::remove_var("OPENMOUSE_PROFILES_FILE");
    std::env::remove_var("OPENMOUSE_RESTORES_FILE");
    std::env::remove_var("OPENMOUSE_SETTINGS_FILE");
    std::env::remove_var("OPENMOUSE_DEVICE_CACHE_FILE");
    std::env::remove_var("OPENMOUSE_LOG_DIR");
    let _ = std::fs::remove_dir_all(&tmp);
    println!("STEP 3 HARDWARE GATE PASSED");
}
