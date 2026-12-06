//! Real-hardware verification gate for Step 1 (`openmouse-hid`).
//! Run explicitly with:
//!   cargo test -p openmouse-hid --test hardware_gate -- --ignored --nocapture

use openmouse_hid::{
    hid_close, hid_open_with_filter, register_wire_tap, clear_wire_tap, HidError, InterfaceFilter,
    WirePacket,
};
use std::sync::{Arc, Mutex};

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
fn step1_gate_live_1d57_fa60() {
    let captured: Arc<Mutex<Vec<WirePacket>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = captured.clone();
    register_wire_tap(Arc::new(move |pkt| {
        cap_clone.lock().unwrap().push(pkt);
    }));

    // 1. Open 1d57:fa60 — must open ONLY Interface 2 (declaring feature reports).
    let g1 = hid_open_with_filter(0x1D57, 0xFA60, InterfaceFilter::Auto)
        .expect("open live 1d57:fa60");
    let splits = g1.split_infos();
    println!("Opened splits ({}): {:?}", splits.len(), splits.iter().map(|s| &s.id).collect::<Vec<_>>());
    assert_eq!(splits.len(), 1, "must open ONLY the single declaring interface (Interface 2)");

    let fds = open_hidraw_fds();
    println!("Open /proc/self/fd hidraw handles: {fds:?}");
    assert_eq!(fds.len(), 1, "must hold exactly 1 hidraw FD (no boot mouse/keyboard opens)");
    assert_eq!(fds[0], splits[0].id);

    // 2. Verify exact per-report-ID descriptor lengths (no .max() 262B inflation).
    assert_eq!(g1.declared_feature_len(0x04), Some(52));
    assert_eq!(g1.declared_feature_len(0x05), Some(13));
    assert_eq!(g1.declared_feature_len(0x06), Some(9));
    assert_eq!(g1.declared_feature_len(0xA0), Some(8));
    assert_eq!(g1.declared_feature_len(0x23), Some(262));

    // 3. Reject oversized (56B for 52B report 0x04) and undeclared (0x99) BEFORE wire transfer.
    let err_over = g1.set_feature_checked(&[0x04; 56]).unwrap_err();
    assert!(matches!(err_over, HidError::InvalidReportSize(_)), "got {err_over:?}");
    let err_undef = g1.set_feature_checked(&[0x99, 0x00]).unwrap_err();
    assert!(matches!(err_undef, HidError::UndeclaredReport(_)), "got {err_undef:?}");
    assert!(captured.lock().unwrap().is_empty(), "rejected transfers must emit zero wire packets");

    // 4. Read-only GET_FEATURE 0xA0 — must allocate 8 bytes (not 262B) and accept [0xA0, 0, ...] verbatim.
    let reply = g1.get_feature_checked(0xA0, 8).expect("GET_FEATURE 0xA0 must succeed verbatim");
    println!("GET_FEATURE 0xA0 ({} bytes): {:02x?}", reply.len(), reply);
    assert_eq!(reply.len(), 8, "GET_FEATURE 0xA0 must return exact 8-byte declared report, not 262B");
    assert_eq!(reply[0], 0xA0);

    // Second GET_FEATURE 0xA0 must still succeed (no silent-split poisoning!).
    let reply2 = g1.get_feature_checked(0xA0, 8).expect("second GET_FEATURE 0xA0 must not be poisoned");
    assert_eq!(reply2.len(), 8);

    // 5. Verify close releases OS FD and reopen bumps monotonic generation.
    let gen1 = g1.generation();
    hid_close("1d57:fa60");
    assert!(g1.is_invalidated());
    drop(g1);
    let fds_after_close = open_hidraw_fds();
    println!("FDs after hid_close + drop: {fds_after_close:?}");
    assert!(fds_after_close.is_empty(), "all hidraw FDs must close cleanly on hid_close + drop");

    let g2 = hid_open_with_filter(0x1D57, 0xFA60, InterfaceFilter::Auto)
        .expect("reopen live 1d57:fa60");
    assert!(g2.generation() > gen1, "reopen must advance generation ({} > {})", g2.generation(), gen1);
    hid_close("1d57:fa60");
    drop(g2);

    // 6. Verify root-only hidraw (if 1d6b:a4a7 is present) surfaces PermissionDenied cleanly.
    if openmouse_hid::enumerate_devices().iter().any(|d| d.vid == 0x1D6B && d.pid == 0xA4A7) {
        let perm = hid_open_with_filter(0x1D6B, 0xA4A7, InterfaceFilter::Auto).err();
        println!("Root-only device open error: {perm:?}");
        assert!(matches!(perm, Some(HidError::PermissionDenied(_))), "expected PermissionDenied, got {perm:?}");
    }

    clear_wire_tap();
    println!("STEP 1 HARDWARE GATE PASSED");
}
