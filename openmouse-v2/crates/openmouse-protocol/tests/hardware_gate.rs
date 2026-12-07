//! Real-hardware verification gate for Step 2 (`openmouse-protocol`).
//! Run explicitly with:
//!   cargo test --manifest-path openmouse-v2/Cargo.toml -p openmouse-protocol --test hardware_gate -- --ignored --nocapture

use openmouse_hid::{
    clear_wire_tap, enumerate_devices, hid_close, hid_open_with_filter, register_wire_tap,
    HidOwnerGuard, InterfaceFilter, WireDirection,
};
use openmouse_protocol::engines::compx::CompxEngine;
use openmouse_protocol::types::ProtocolError;
use openmouse_protocol::{DeviceDriver, GroupTransport};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
struct StampedPacket {
    at: Instant,
    dir: WireDirection,
    bytes: Vec<u8>,
}

#[test]
#[ignore = "requires live 1d57:fa60 dongle"]
fn step2_gate_live_1d57_fa60() {
    let _owner = HidOwnerGuard::try_acquire_default()
        .expect("acquire HID owner lock")
        .expect("single-owner HID flock already held (is openmoused running?)");

    let dev_info = enumerate_devices()
        .into_iter()
        .find(|d| d.vid == 0x1D57 && d.pid == 0xFA60)
        .expect("live 1d57:fa60 dongle must be connected");

    let log: Arc<Mutex<Vec<StampedPacket>>> = Arc::new(Mutex::new(Vec::new()));
    let log_clone = log.clone();
    register_wire_tap(Arc::new(move |pkt| {
        log_clone.lock().unwrap().push(StampedPacket {
            at: Instant::now(),
            dir: pkt.direction,
            bytes: pkt.bytes,
        });
    }));

    let group = hid_open_with_filter(0x1D57, 0xFA60, InterfaceFilter::Auto)
        .expect("open live 1d57:fa60");
    let mut transport = GroupTransport(group);
    let mut engine = CompxEngine::default();

    let require_awake = std::env::var("OPENMOUSE_REQUIRE_AWAKE").as_deref() == Ok("1");

    // 1. Run connect_and_read (listens for 0x03 model/battery first, configures Compx wireless pacing).
    let readout_res = engine.connect_and_read(&mut transport, &dev_info);
    match readout_res {
        Ok(readout) => {
            println!(
                "CONNECTED: brand={:?} name={:?} wireless={} verified={} model={:?} battery={:?}% stale={}",
                readout.brand,
                readout.name,
                readout.is_wireless,
                readout.values_verified,
                engine.receiver_model().map(|m| format!("{m:#04x}")),
                readout.battery_pct,
                readout.battery_stale
            );
            assert!(readout.is_wireless, "1d57:fa60 must be marked is_wireless");
            assert!(readout.read_at_ms.is_some(), "read_at_ms must be set");
            for c in &readout.controls {
                println!("  control {}: {:?}", c.id, c.current);
            }

            // 2. Reversible polling-rate write pair (500 Hz -> 1000 Hz, restoring original)
            //    proves wire-level >= 1000 ms pacing and zero USB STALLs on live 1d57:fa60.
            let orig_hz = readout
                .value("polling_rate")
                .and_then(|v| v.as_u64())
                .unwrap_or(1000);
            let alt_hz = if orig_hz == 1000 { 500 } else { 1000 };
            println!("Testing paced reversible polling_rate writes: {orig_hz} -> {alt_hz} -> {orig_hz}");
            engine
                .write_control(&mut transport, "polling_rate", &json!(alt_hz))
                .expect("write alt polling rate");
            let after_alt = engine
                .read_control_back(&mut transport, "polling_rate", &readout)
                .expect("read back alt polling rate");
            assert_eq!(
                after_alt.value("polling_rate").and_then(|v| v.as_u64()),
                Some(alt_hz),
                "polling_rate readback must reflect written value"
            );

            engine
                .write_control(&mut transport, "polling_rate", &json!(orig_hz))
                .expect("restore original polling rate");
            let restored = engine
                .read_control_back(&mut transport, "polling_rate", &after_alt)
                .expect("read back restored polling rate");
            assert_eq!(
                restored.value("polling_rate").and_then(|v| v.as_u64()),
                Some(orig_hz),
                "polling_rate must restore to original {orig_hz}"
            );

            if readout.values_verified {
                // 3a. Readback-capable CompX unit (e.g. Attack Shark X11): also test
                //     reversible DPI write and assert 0x3A base bytes 25..49 preserved.
                if let Some(orig_dpi) = readout.value("dpi").and_then(|v| v.as_u64()) {
                    let alt_dpi = if orig_dpi >= 850 { orig_dpi - 50 } else { orig_dpi + 50 };
                    println!("Testing reversible DPI write: {orig_dpi} -> {alt_dpi} -> {orig_dpi}");
                    let before_idx = log.lock().unwrap().len();
                    engine
                        .write_control(&mut transport, "dpi", &json!(alt_dpi))
                        .expect("write alt dpi");
                    let after_alt = engine
                        .read_control_back(&mut transport, "dpi", &readout)
                        .expect("read back alt dpi");
                    assert_eq!(after_alt.value("dpi").and_then(|v| v.as_u64()), Some(alt_dpi));

                    engine
                        .write_control(&mut transport, "dpi", &json!(orig_dpi))
                        .expect("restore original dpi");
                    let restored = engine
                        .read_control_back(&mut transport, "dpi", &after_alt)
                        .expect("read back restored dpi");
                    assert_eq!(restored.value("dpi").and_then(|v| v.as_u64()), Some(orig_dpi));

                    let pkts = log.lock().unwrap();
                    let first_in_04 = pkts
                        .iter()
                        .find(|p| p.dir == WireDirection::FeatureIn && p.bytes.first() == Some(&0x04))
                        .expect("must have initial 0x04 FeatureIn");
                    for pkt in pkts[before_idx..]
                        .iter()
                        .filter(|p| p.dir == WireDirection::FeatureOut && p.bytes.first() == Some(&0x04))
                    {
                        assert_eq!(
                            &pkt.bytes[25..49],
                            &first_in_04.bytes[25..49],
                            "0x04 write must preserve unknown base bytes 25..49 verbatim"
                        );
                    }
                }
            } else {
                // 3b. Write-only CompX unit (Delux M600 Pro): verify zero 0xA0 packets
                //     were transmitted (preventing EPIPE USB STALL).
                let pkts = log.lock().unwrap();
                let a0_sent = pkts
                    .iter()
                    .filter(|p| p.dir == WireDirection::FeatureOut && p.bytes.first() == Some(&0xA0))
                    .count();
                assert_eq!(
                    a0_sent, 0,
                    "write-only Delux M600 Pro must never transmit 0xA0 (causes EPIPE STALL)"
                );
                println!("Confirmed zero 0xA0 packets on write-only Delux M600 Pro (no EPIPE STALL).");
            }
        }
        Err(ProtocolError::Asleep(msg)) => {
            if require_awake {
                hid_close("1d57:fa60");
                clear_wire_tap();
                panic!(
                    "OPENMOUSE_REQUIRE_AWAKE=1 set, but 1d57:fa60 is asleep: {msg} (wiggle mouse and retry)"
                );
            }
            println!("MOUSE ASLEEP (clean handling verified): {msg}");
            let pkts = log.lock().unwrap();
            let staged_a0 = pkts
                .iter()
                .filter(|p| p.dir == WireDirection::FeatureOut && p.bytes.first() == Some(&0xA0))
                .count();
            assert!(
                staged_a0 >= 2,
                "asleep connect_and_read should have attempted 2x 0xA0 retries, saw {staged_a0}"
            );
            println!("Verified {staged_a0}x paced 0xA0 probes with clean Asleep state and zero lockup.");
        }
        Err(other) => panic!("unexpected connect_and_read error on live 1d57:fa60: {other:?}"),
    }

    // 4. Universal wire-level pacing invariant: EVERY consecutive FeatureOut packet on 1d57:fa60
    //    must be separated by >= 980 ms (enforcing >= 1000 ms post-transfer pacing).
    let pkts = log.lock().unwrap().clone();
    let feature_outs: Vec<&StampedPacket> = pkts
        .iter()
        .filter(|p| p.dir == WireDirection::FeatureOut)
        .collect();
    let inputs: Vec<&StampedPacket> = pkts
        .iter()
        .filter(|p| p.dir == WireDirection::In)
        .collect();
    println!(
        "Captured {} total wire packets ({} FeatureOut, {} In):",
        pkts.len(),
        feature_outs.len(),
        inputs.len()
    );
    for (i, p) in inputs.iter().take(5).enumerate() {
        println!("  In[{i}]: {:02x?}", p.bytes);
    }
    assert!(
        feature_outs.len() >= 2,
        "gate must exercise at least 2 FeatureOut writes to verify wire pacing"
    );
    let mut prev: Option<Instant> = None;
    for (i, p) in feature_outs.iter().enumerate() {
        let gap_ms = prev.map(|t| p.at.duration_since(t).as_millis());
        println!(
            "  FeatureOut[{i}]: report={:#04x} len={} bytes={:02x?} gap_since_prev={:?}ms",
            p.bytes.first().copied().unwrap_or(0),
            p.bytes.len(),
            p.bytes,
            gap_ms
        );
        if let Some(ms) = gap_ms {
            assert!(
                ms >= 980,
                "WIRE PACING VIOLATION between FeatureOut[{}] and [{}]: {}ms < 980ms!",
                i - 1,
                i,
                ms
            );
        }
        prev = Some(p.at);
    }

    // 5. Verify no undeclared feature reports ever hit the wire.
    for p in &pkts {
        if matches!(p.dir, WireDirection::FeatureOut | WireDirection::FeatureIn) {
            let rid = p.bytes[0];
            assert!(
                matches!(rid, 0x04 | 0x05 | 0x06 | 0x0B | 0xA0 | 0x23),
                "undeclared feature report {rid:#04x} hit the wire!"
            );
        }
    }

    hid_close("1d57:fa60");
    clear_wire_tap();
    println!("STEP 2 HARDWARE GATE PASSED");
}
