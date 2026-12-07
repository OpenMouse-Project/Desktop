//! `omctl doctor` / `omctl version`: wraps openmouse-platform diagnostics
//! plus a live daemon protocol check (Ping/Pong) for version-skew detection.

use openmouse_core::rpc::{RPC_PROTOCOL_VERSION, RpcEvent, RpcRequest};
use openmouse_platform::doctor::{CheckStatus, DoctorCheck, has_fail, run_doctor};

pub(crate) fn daemon_protocol() -> Option<u32> {
    let line = crate::send_request(&RpcRequest::Ping)?;
    match serde_json::from_str::<RpcEvent>(&line) {
        Ok(RpcEvent::Pong { version }) => Some(version),
        Ok(RpcEvent::Welcome { version }) => Some(version),
        _ => None,
    }
}

fn protocol_check() -> DoctorCheck {
    match daemon_protocol() {
        Some(v) if v == RPC_PROTOCOL_VERSION => DoctorCheck {
            id: "protocol",
            label: "Daemon protocol".to_string(),
            status: CheckStatus::Ok,
            detail: format!("daemon protocol v{v} matches omctl"),
            fix_hint: None,
        },
        Some(v) => DoctorCheck {
            id: "protocol",
            label: "Daemon protocol".to_string(),
            status: CheckStatus::Warn,
            detail: format!("protocol skew: daemon v{v}, omctl v{RPC_PROTOCOL_VERSION}"),
            fix_hint: Some("Update omctl and openmoused together: omctl update".to_string()),
        },
        None => DoctorCheck {
            id: "protocol",
            label: "Daemon protocol".to_string(),
            status: CheckStatus::Warn,
            detail: "daemon unreachable (protocol check skipped)".to_string(),
            fix_hint: Some("systemctl --user enable --now openmoused.service".to_string()),
        },
    }
}

pub(crate) fn run(json: bool, fix_udev: bool) -> i32 {
    if fix_udev {
        match openmouse_platform::doctor::run_fix_udev_elevated() {
            Ok(()) => println!("udev rules installed and reloaded"),
            Err(e) => eprintln!("omctl doctor: udev fix failed: {e}"),
        }
    }
    let mut checks = run_doctor();
    checks.push(protocol_check());
    if json {
        println!("{}", serde_json::to_string(&checks).unwrap_or_else(|_| "[]".to_string()));
    } else {
        for c in &checks {
            let tag = match c.status { CheckStatus::Ok => "OK", CheckStatus::Warn => "WARN", CheckStatus::Fail => "FAIL" };
            println!("{tag:<5} {:<18} {} - {}", c.id, c.label, c.detail);
            if let Some(h) = &c.fix_hint { println!("      fix: {h}"); }
        }
    }
    if has_fail(&checks) { 1 } else { 0 }
}

pub(crate) fn run_version(json: bool) -> i32 {
    let kind = openmouse_platform::updater::detect_install_kind();
    let version = env!("CARGO_PKG_VERSION");
    let protocol = daemon_protocol();
    if json {
        println!("{}", serde_json::json!({
            "omctl_version": version,
            "install_type": kind.manager_name(),
            "bin_dir": kind.bin_dir().display().to_string(),
            "daemon_reachable": protocol.is_some(),
            "daemon_protocol": protocol,
        }));
    } else {
        println!("omctl {version} ({} install, {})", kind.manager_name(), kind.bin_dir().display());
        match protocol {
            Some(v) => println!("daemon: reachable (protocol v{v})"),
            None => println!("daemon: unreachable"),
        }
    }
    0
}