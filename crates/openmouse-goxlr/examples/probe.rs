//! Live check against a connected GoXLR: starts the engine, prints what it
//! sees, reads the mic level, and nudges then restores the mic monitor volume.
//! Run with GoXLR Utility closed: `cargo run --manifest-path crates/openmouse-goxlr/Cargo.toml --example probe`.

use openmouse_goxlr::ipc::{DaemonRequest, DaemonResponse, GoXLRCommand};
use openmouse_goxlr::types::ChannelName;
use std::time::{Duration, Instant};

fn main() {
    openmouse_goxlr::start();
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        let snap = openmouse_goxlr::snapshot();
        if let Some(status) = snap.status.filter(|s| !s.mixers.is_empty()) {
            break status;
        }
        assert!(Instant::now() < deadline, "no mixer after 20 s, reason {:?}", snap.reason);
        std::thread::sleep(Duration::from_millis(200));
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (serial, mixer) in &status.mixers {
        println!("{serial}: {:?} firmware {} profile {:?} mic profile {:?}", mixer.hardware.device_type,
            mixer.hardware.versions.firmware, mixer.profile_name, mixer.mic_profile_name);
        let level = rt.block_on(openmouse_goxlr::request(DaemonRequest::GetMicLevel(serial.clone())));
        println!("mic level: {level:?}");
        let before = mixer.levels.volumes[ChannelName::MicMonitor];
        let nudged = if before > 10 { before - 5 } else { before + 5 };
        let set = |v: u8| rt.block_on(openmouse_goxlr::request(DaemonRequest::Command(serial.clone(), GoXLRCommand::SetVolume(ChannelName::MicMonitor, v))));
        assert!(matches!(set(nudged), Ok(DaemonResponse::Ok)));
        std::thread::sleep(Duration::from_millis(300));
        let seen = openmouse_goxlr::snapshot().status.unwrap().mixers[serial].levels.volumes[ChannelName::MicMonitor];
        println!("mic monitor {before} -> {seen} (asked {nudged})");
        assert!(matches!(set(before), Ok(DaemonResponse::Ok)));
        assert_eq!(seen, nudged, "status did not follow the command");
    }
    openmouse_goxlr::shutdown();
    println!("released the device");
}
