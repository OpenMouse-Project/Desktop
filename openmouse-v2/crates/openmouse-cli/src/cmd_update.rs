//! `omctl update`: self-update via openmouse-platform (verify SHA-256,
//! safe-extract, atomic swap, daemon restart, auto-rollback). Refuses to
//! overwrite pacman/AUR-owned installs.

use openmouse_platform::updater::{
    InstallKind, fetch_latest, is_newer_version, resolve_update_url, rollback_update,
};
use std::path::PathBuf;
use std::process::Command;

fn release_url_for_tag(tag: &str) -> String {
    format!("https://github.com/OpenMouse-Project/Desktop/releases/download/{tag}/latest.json")
}

fn target_bin_dir(kind: &InstallKind) -> PathBuf { kind.bin_dir().to_path_buf() }

fn restart_daemon() {
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).status();
    let _ = Command::new("systemctl").args(["--user", "restart", "openmoused.service"]).status();
}

fn work_dir() -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME").ok().filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state"));
    base.join("openmouse/update")
}

pub(crate) fn run(check_only: bool, json: bool, force: bool, rollback: bool, version_tag: Option<String>) -> i32 {
    let kind = openmouse_platform::updater::detect_install_kind();

    if rollback {
        if kind.is_system_package() {
            eprintln!("omctl update: {}", kind.package_hint());
            return 1;
        }
        let target = target_bin_dir(&kind);
        return match rollback_update(&target) {
            Ok(()) => { restart_daemon(); println!("Rolled back binaries in {}", target.display()); 0 }
            Err(e) => { eprintln!("omctl update: rollback failed: {e}"); 1 }
        };
    }

    let url = match &version_tag {
        Some(tag) => release_url_for_tag(tag),
        None => resolve_update_url(),
    };
    let agent = openmouse_platform::http::agent();
    let info = match fetch_latest(&agent, &url) {
        Ok(i) => i,
        Err(e) => { eprintln!("omctl update: failed to fetch update info: {e}"); return 1; }
    };
    let current = env!("CARGO_PKG_VERSION");
    let available = is_newer_version(&info.version, current);
    let key = openmouse_platform::updater::current_platform_key();
    let asset = info.platforms.get(key);

    if check_only || !available && !force {
        if json {
            println!("{}", serde_json::json!({
                "current_version": current,
                "latest_version": info.version,
                "update_available": available,
                "notes": info.notes,
                "platform": key,
                "install_type": kind.manager_name(),
                "asset": asset.map(|a| serde_json::json!({"url": a.url, "sha256": a.sha256, "size": a.size})),
            }));
        } else if available {
            println!("Update available: v{} (you have v{current})", info.version);
            if let Some(n) = &info.notes { println!("{n}"); }
            if let Some(a) = asset {
                if let Some(size) = a.size { println!("Download size: {size} bytes"); }
            }
        } else {
            println!("You are up to date (v{current}).");
        }
        return 0;
    }

    if kind.is_system_package() {
        eprintln!("omctl update: {}", kind.package_hint());
        return 1;
    }
    let target = target_bin_dir(&kind);
    let work = work_dir();
    if let Err(e) = std::fs::create_dir_all(&work) {
        eprintln!("omctl update: cannot create {}: {e}", work.display());
        return 1;
    }
    match openmouse_platform::updater::download_and_apply_update(&agent, &info, &work, &target, true) {
        Ok(applied) => {
            println!("Updated to v{} ({} binaries installed{})", info.version, applied.installed.len(),
                if applied.restarted { ", daemon restarted" } else { "" });
            0
        }
        Err(e) => { eprintln!("omctl update: failed: {e}"); 1 }
    }
}