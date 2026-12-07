//! Settings -> "Updates & System Health" card: self-update state machine
//! actions plus on-demand doctor checks. All I/O runs on worker threads
//! writing shared slots synced in `poll_events` (0 ms main-thread I/O).

use crate::state::AppState;
use crate::state_extras::{AppUpdateState, ToastSeverity};
use crate::theme::META;
use crate::view::{micro, surface_card};
use openmouse_platform::doctor::CheckStatus;
use rune::{El, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, Callout, Kit, Progress};
use std::collections::BTreeMap;

fn set_update(state: AppUpdateState) {
    if let Ok(mut g) = crate::state::update_slot().lock() { *g = state; }
    crate::state::wake_from_anywhere();
}

fn toast_bg(message: String) {
    if let Some(q) = crate::state::shared_event_queue() {
        if let Ok(mut guard) = q.lock() {
            guard.push_back(openmouse_core::EngineEvent::Toast(message));
        }
    }
    crate::state::wake_from_anywhere();
}

fn work_dir() -> std::path::PathBuf {
    let base = std::env::var("XDG_STATE_HOME").ok().filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/state"));
    base.join("openmouse/update")
}

fn spawn_check() {
    set_update(AppUpdateState::Checking);
    std::thread::spawn(move || {
        let current = env!("CARGO_PKG_VERSION").to_string();
        let agent = openmouse_platform::http::agent();
        let next = match openmouse_platform::updater::check_for_update(&agent, &current) {
            Ok(Some(info)) => {
                let key = openmouse_platform::updater::current_platform_key();
                match info.platforms.get(key) {
                    Some(a) => AppUpdateState::Available {
                        version: info.version.clone(),
                        notes: info.notes.clone().unwrap_or_default(),
                        url: a.url.clone(),
                        sha256: a.sha256.clone(),
                        size: a.size,
                    },
                    None => AppUpdateState::Failed { message: format!("No release asset for platform {key}") },
                }
            }
            Ok(None) => AppUpdateState::UpToDate { version: current.clone() },
            Err(e) => AppUpdateState::Failed { message: format!("Update check failed: {e}") },
        };
        let msg = match &next {
            AppUpdateState::Available { version, .. } => format!("Update available: v{version} (you have v{current})"),
            AppUpdateState::UpToDate { .. } => format!("You are up to date (v{current})."),
            AppUpdateState::Failed { message } => message.clone(),
            _ => String::new(),
        };
        set_update(next);
        if !msg.is_empty() { toast_bg(msg); }
    });
}

fn spawn_install(st: &mut AppState) {
    let AppUpdateState::Available { version, notes, url, sha256, size } = st.update_state.clone() else { return };
    if st.install_kind.is_system_package() {
        st.push_toast(ToastSeverity::Warn, st.install_kind.package_hint());
        return;
    }
    let target = st.install_kind.bin_dir().to_path_buf();
    set_update(AppUpdateState::Downloading { version: version.clone() });
    st.update_state = AppUpdateState::Downloading { version: version.clone() };
    std::thread::spawn(move || {
        set_update(AppUpdateState::Applying { version: version.clone() });
        let key = openmouse_platform::updater::current_platform_key();
        let mut platforms = BTreeMap::new();
        platforms.insert(key.to_string(), openmouse_platform::updater::PlatformAsset { url, sha256, size });
        let info = openmouse_platform::updater::UpdateInfo { version: version.clone(), notes: Some(notes), platforms };
        let work = work_dir();
        let _ = std::fs::create_dir_all(&work);
        match openmouse_platform::updater::download_and_apply_update(
            &openmouse_platform::http::agent(), &info, &work, &target, true,
        ) {
            Ok(_) => {
                set_update(AppUpdateState::RestartReady { version: version.clone() });
                toast_bg(format!("Updated to v{version}; restart OpenMouse to finish"));
            }
            Err(e) => {
                set_update(AppUpdateState::Failed { message: e.clone() });
                toast_bg(format!("Update failed: {e}"));
            }
        }
    });
}

fn spawn_doctor() {
    std::thread::spawn(move || {
        let checks = openmouse_platform::doctor::run_doctor();
        let (mut ok, mut warn, mut fail) = (0usize, 0usize, 0usize);
        for c in &checks {
            match c.status { CheckStatus::Ok => ok += 1, CheckStatus::Warn => warn += 1, CheckStatus::Fail => fail += 1 }
        }
        if let Ok(mut g) = crate::state::doctor_slot().lock() { *g = checks; }
        crate::state::wake_from_anywhere();
        toast_bg(format!("Health check: {ok} OK, {warn} warnings, {fail} failures"));
    });
}

fn badge_variant(state: &AppUpdateState) -> BadgeVariant {
    match state {
        AppUpdateState::UpToDate { .. } | AppUpdateState::RestartReady { .. } => BadgeVariant::Success,
        AppUpdateState::Available { .. } => BadgeVariant::Accent,
        AppUpdateState::Downloading { .. } | AppUpdateState::Applying { .. } => BadgeVariant::Warning,
        AppUpdateState::Failed { .. } => BadgeVariant::Danger,
        _ => BadgeVariant::Neutral,
    }
}

pub fn updates_card(s: &AppState, kit: &Kit) -> El {
    let state = &s.update_state;
    let system_pkg = s.install_kind.is_system_package();
    let has_backup = openmouse_platform::updater::has_rollback_backup(s.install_kind.bin_dir());
    let busy = state.is_busy();

    let badge = Badge::new(state.badge_label(system_pkg))
        .variant(badge_variant(state))
        .build(kit)
        .key("om/settings_updates/badge");

    let mut inner = col()
        .key("om/settings_updates/inner")
        .w_full()
        .gap(8.0)
        .child(col().pb(8.0).child(micro(kit, "Updates & System Health")))
        .child(
            row()
                .key("om/settings_updates/status_row")
                .w_full()
                .items_center()
                .gap(12.0)
                .child(text("App updates").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
                .child(el().grow(1.0))
                .child(badge),
        );

    let detail = match state {
        AppUpdateState::Available { notes, .. } if !notes.trim().is_empty() => Some(notes.clone()),
        AppUpdateState::Failed { message } => Some(message.clone()),
        AppUpdateState::RestartReady { version } => Some(format!("OpenMouse v{version} is installed; restart the app to finish.")),
        _ => None,
    };
    if let Some(d) = detail {
        inner = inner.child(text(d).key("om/settings_updates/detail").font(META).color(kit.c.text_muted).wrap().w_full());
    }
    if busy {
        inner = inner.child(
            Progress::new(None).label("Updating").build(kit).key("om/settings_updates/progress"),
        );
    }

    let check_btn = Button::new("Check for Updates")
        .disabled(busy)
        .on_press(|st: &mut AppState| {
            st.update_state = AppUpdateState::Checking;
            spawn_check();
        })
        .build(kit)
        .key("om/settings_updates/check");
    let install_btn = Button::new("Download & Install")
        .disabled(busy || system_pkg || !matches!(state, AppUpdateState::Available { .. }))
        .on_press(|st: &mut AppState| spawn_install(st))
        .build(kit)
        .key("om/settings_updates/install");
    let mut actions = row().key("om/settings_updates/actions").w_full().gap(8.0).child(check_btn).child(install_btn);
    if matches!(state, AppUpdateState::RestartReady { .. }) {
        actions = actions.child(
            Button::new("Restart OpenMouse")
                .on_press(|_st: &mut AppState| {
                    let exe = std::env::current_exe().unwrap_or_default();
                    let sibling = exe.parent().map(|p| p.join("openmouse")).unwrap_or_else(|| exe.clone());
                    let next = if sibling.exists() { sibling } else { exe };
                    let _ = std::process::Command::new(&next).spawn();
                    std::process::exit(0);
                })
                .build(kit)
                .key("om/settings_updates/restart"),
        );
    }
    if has_backup && !busy {
        actions = actions.child(
            Button::new("Rollback")
                .on_press(|st: &mut AppState| {
                    let target = st.install_kind.bin_dir().to_path_buf();
                    std::thread::spawn(move || {
                        match openmouse_platform::updater::rollback_update(&target) {
                            Ok(()) => {
                                let _ = std::process::Command::new("systemctl").args(["--user", "restart", "openmoused.service"]).status();
                                set_update(AppUpdateState::Idle);
                                toast_bg("Rolled back to the previous OpenMouse binaries".to_string());
                            }
                            Err(e) => toast_bg(format!("Rollback failed: {e}")),
                        }
                    });
                })
                .build(kit)
                .key("om/settings_updates/rollback"),
        );
    }
    inner = inner.child(actions);

    if system_pkg {
        // shortcut: shows the command in a toast; upgrade to real clipboard when rune Tx exposes it here.
        let copy_cmd = Button::new("Copy update command")
            .on_press(|st: &mut AppState| st.push_toast(ToastSeverity::Info, "sudo pacman -Syu"))
            .build(kit)
            .key("om/settings_updates/copy_cmd");
        inner = inner.child(
            Callout::info()
                .title("Managed by your package manager")
                .description(s.install_kind.package_hint())
                .action(copy_cmd)
                .build(kit),
        );
    }

    inner = inner.child(el().key("om/settings_updates/divider").h(1.0).w_full().fill(kit.c.border_weak));

    let health_line = if s.doctor_loaded {
        let (mut ok, mut warn, mut fail) = (0usize, 0usize, 0usize);
        for c in &s.doctor_checks {
            match c.status { CheckStatus::Ok => ok += 1, CheckStatus::Warn => warn += 1, CheckStatus::Fail => fail += 1 }
        }
        format!("{ok} OK \u{00B7} {warn} warnings \u{00B7} {fail} failures")
    } else {
        "Not checked yet".to_string()
    };
    inner = inner.child(
        row()
            .key("om/settings_updates/health_row")
            .w_full()
            .items_center()
            .gap(12.0)
            .child(text("System health").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
            .child(el().grow(1.0))
            .child(text(health_line).key("om/settings_updates/health").font(META).color(kit.c.text_muted)),
    );

    if let Some(u) = s.doctor_checks.iter().find(|c| c.id == "udev") {
        if u.status != CheckStatus::Ok {
            inner = inner.child(
                Callout::warning()
                    .title("HID permissions need attention")
                    .description(u.detail.clone())
                    .build(kit),
            );
        }
    }

    let doctor_btn = Button::new("Run Health Check")
        .on_press(|_st: &mut AppState| spawn_doctor())
        .build(kit)
        .key("om/settings_updates/doctor");
    let fix_btn = Button::new("Fix HID Permissions")
        .on_press(|_st: &mut AppState| {
            std::thread::spawn(move || {
                match openmouse_platform::doctor::run_fix_udev_elevated() {
                    Ok(()) => toast_bg("uDEV rules installed and reloaded".to_string()),
                    Err(e) => toast_bg(format!("Fixing permissions failed: {e}")),
                }
                spawn_doctor();
            });
        })
        .build(kit)
        .key("om/settings_updates/fix_udev");
    let restart_daemon_btn = Button::new("Restart Daemon")
        .on_press(|_st: &mut AppState| {
            std::thread::spawn(move || {
                let ok = std::process::Command::new("systemctl").args(["--user", "restart", "openmoused.service"]).status()
                    .map(|s| s.success()).unwrap_or(false);
                toast_bg(if ok { "Daemon restarted".to_string() } else { "Daemon restart failed (see journalctl)".to_string() });
            });
        })
        .build(kit)
        .key("om/settings_updates/restart_daemon");
    inner = inner.child(
        row().key("om/settings_updates/health_actions").w_full().gap(8.0)
            .child(doctor_btn).child(fix_btn).child(restart_daemon_btn),
    );

    surface_card(kit).key("om/settings_updates").child(inner)
}