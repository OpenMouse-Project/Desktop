use openmouse_core::engine::{DeviceWorker, EngineCmd, EngineEvent, OmarchyThemeSeed, StatusSnapshot};
use openmouse_core::logging;
use openmouse_platform::game_watcher::{GameEvent, GameWatcher, POLL_INTERVAL};
use openmouse_platform::hotplug::{HotplugMonitor, poll_interval};
use openmouse_platform::single_instance::{
    InstanceRole, acquire, default_dir, query_status, set_status_provider, stream_status,
};
use openmouse_platform::{autostart, install_scan};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn list_supported(path: &PathBuf) -> Result<(), String> {
    let mut out = String::from("driver\tbrand\n");
    for (name, brand) in [
        ("logitech", "Logitech"),
        ("razer", "Razer"),
        ("via-keyboard", "Generic"),
        ("mchose-keyboard", "MCHOSE"),
        ("wuque-keyboard", "Wuque"),
        ("generic", "Generic"),
    ] {
        out.push_str(&format!("{name}\t{brand}\n"));
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

pub fn waybar_format(snapshot_json: &str) -> String {
    let snap: StatusSnapshot = serde_json::from_str(snapshot_json)
        .unwrap_or_default();
    if !snap.connected {
        return "{\"text\":\"\",\"class\":\"offline\"}".to_string();
    }
    let mut obj = serde_json::Map::new();
    let class = match snap.battery_pct {
        Some(pct) => {
            obj.insert("text".into(), serde_json::json!(format!("\u{100F9D} {pct}%")));
            obj.insert("percentage".into(), serde_json::json!(pct));
            if pct <= snap.low_battery_threshold { "warning" } else { "connected" }
        }
        None => {
            obj.insert("text".into(), serde_json::json!("\u{100F9D} Wired"));
            "connected"
        }
    };
    obj.insert("class".into(), serde_json::json!(class));
    let mut tooltip_lines: Vec<String> = vec![
        snap.device_name.clone().unwrap_or_else(|| "OpenMouse device".to_string()),
    ];
    let mut telemetry: Vec<String> = Vec::new();
    if let Some(dpi) = snap.dpi {
        telemetry.push(format!("{dpi} DPI"));
    }
    if let Some(hz) = snap.polling_hz {
        telemetry.push(format!("{hz} Hz"));
    }
    if !telemetry.is_empty() {
        tooltip_lines.push(telemetry.join(" \u{00B7} "));
    }
    if let Some(game) = &snap.active_game {
        tooltip_lines.push(format!("Profile: {game}"));
    }
    obj.insert("tooltip".into(), serde_json::json!(tooltip_lines.join("\n")));
    serde_json::Value::Object(obj).to_string()
}

fn run_status_watch() -> ! {
    let mut printed_offline = false;
    loop {
        let _ = stream_status(|line| {
            println!("{line}");
            let _ = std::io::stdout().flush();
            printed_offline = false;
        });
        if !printed_offline {
            println!("{{\"connected\":false}}");
            let _ = std::io::stdout().flush();
            printed_offline = true;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn handle_status_cli(args: &[String]) -> Option<i32> {
    if args.get(1).map(|s| s.as_str()) != Some("status") {
        return None;
    }
    if args.iter().any(|a| a == "--watch") {
        run_status_watch();
    }
    if args.iter().any(|a| a == "--waybar") {
        match query_status(Duration::from_millis(500)) {
            Some(json) => println!("{}", waybar_format(&json)),
            None => println!("{{\"text\":\"\",\"class\":\"offline\"}}"),
        }
        return Some(0);
    }
    match query_status(Duration::from_millis(500)) {
        Some(json) => println!("{json}"),
        None => println!("{{\"connected\":false}}"),
    }
    Some(0)
}

fn main() {
    logging::init();
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = handle_status_cli(&args) {
        std::process::exit(code);
    }
    if let Some(pos) = args.iter().position(|a| a == "--list-supported") {
        let Some(path) = args.get(pos + 1) else {
            eprintln!("--list-supported requires a path argument");
            std::process::exit(2);
        };
        match list_supported(&PathBuf::from(path)) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("list-supported failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let mock_mode = std::env::var("OPENMOUSE_MOCK").map(|v| !v.is_empty()).unwrap_or(false);
    let autostart_flag = autostart::is_autostart_arg(&args[1..]);

    let mut worker_keepalive: Option<Arc<Mutex<DeviceWorker>>> = None;
    let mut _hid_owner_lock: Option<openmouse_platform::single_instance::HidOwnerLock> = None;
    let bridge_tx = if !mock_mode {
        openmouse_ui::client::spawn_bridge(
            openmouse_ui::state::ensure_event_queue(),
            openmouse_ui::state::wake_from_anywhere,
        )
    } else {
        None
    };
    let cmd_tx = match bridge_tx {
        Some(tx) => {
            openmouse_ui::state::attach_cmd_tx(tx.clone());
            tx
        }
        None => {
            let instance = match acquire(&default_dir(), autostart_flag) {
                Ok(InstanceRole::Primary(p)) => p,
                Ok(InstanceRole::Secondary { .. }) => {
                    return;
                }
                Err(e) => {
                    logging::log_line(&format!("single-instance acquire failed: {e}"));
                    eprintln!("openmouse: {e}");
                    std::process::exit(1);
                }
            };
            let _instance = instance;
            let worker_opt: Option<DeviceWorker> = if mock_mode {
                Some(DeviceWorker::spawn())
            } else {
                match openmouse_platform::single_instance::HidOwnerLock::try_acquire(&default_dir()) {
                    Ok(Some(lock)) => {
                        _hid_owner_lock = Some(lock);
                        Some(DeviceWorker::spawn())
                    }
                    Ok(None) => {
                        eprintln!("openmouse: another process owns HID devices; starting read-only (no HID access)");
                        None
                    }
                    Err(e) => {
                        eprintln!("openmouse: HID owner lock failed ({e}); starting read-only (no HID access)");
                        None
                    }
                }
            };
            if let Some(worker) = worker_opt {
            let tx = worker.cmd_tx.clone();
            openmouse_ui::state::attach_cmd_tx(tx.clone());
            {
                let shared = worker.status.clone();
                set_status_provider(Arc::new(move || {
                    let snap = shared
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    serde_json::to_string(&snap)
                        .unwrap_or_else(|_| "{\"connected\":false}".to_string())
                }));
            }
            let event_rx = worker.event_rx.clone();
            std::thread::Builder::new().name("openmouse-event-forward".into()).spawn(move || {
                let lock = match event_rx.lock() { Ok(g) => g, Err(p) => p.into_inner() };
                while let Ok(ev) = lock.recv() {
                    if let Some(q) = openmouse_ui::state::shared_event_queue() {
                        if let Ok(mut guard) = q.lock() { guard.push_back(ev); }
                    }
                    openmouse_ui::state::wake_from_anywhere();
                }
            }).ok();
            worker_keepalive = Some(Arc::new(Mutex::new(worker)));
            tx
            } else {
                // Read-only: a detached channel whose sends fail harmlessly.
                let (tx, rx) = std::sync::mpsc::channel::<EngineCmd>();
                drop(rx);
                openmouse_ui::state::attach_cmd_tx(tx.clone());
                tx
            }
        }
    };
    let embedded = worker_keepalive.is_some();

    if embedded {
        cmd_tx.send(EngineCmd::Refresh { quiet: false, force: true }).ok();
    }

    #[cfg(target_os = "linux")]
    let _omarchy_watch = openmouse_platform::omarchy::spawn_omarchy_watcher(|seed| {
        if let Some(q) = openmouse_ui::state::shared_event_queue() {
            let core_seed = seed.map(|s| OmarchyThemeSeed {
                theme_name: s.theme_name,
                bg: s.bg,
                fg: s.fg,
                accent: s.accent,
                is_light: s.is_light,
            });
            if let Ok(mut guard) = q.lock() {
                guard.push_back(EngineEvent::OmarchyThemeChanged(core_seed));
            }
        }
        openmouse_ui::state::wake_from_anywhere();
    });

    if embedded {
        // Event-driven USB topology for the embedded worker (daemon mode gets it over RPC).
        {
            let cmd_tx_u = cmd_tx.clone();
            let _ = openmouse_platform::usb_hotplug::spawn_usb_watcher(move || {
                let _ = cmd_tx_u.send(EngineCmd::UsbTopologyChanged);
            });
        }

        let cmd_tx_h = cmd_tx.clone();
        std::thread::Builder::new().name("openmouse-hotplug".into()).spawn(move || {
            let mut monitor = HotplugMonitor::new();
            loop {
                std::thread::sleep(poll_interval(true));
                if let Some(ev) = monitor.poll() {
                    logging::log_line(&format!("hotplug: +{:?} -{:?}", ev.added, ev.removed));
                    if cmd_tx_h.send(EngineCmd::Refresh { quiet: true, force: false }).is_err() { break; }
                }
            }
        }).ok();

        let cmd_tx_g = cmd_tx.clone();
        std::thread::Builder::new().name("openmouse-game-watch".into()).spawn(move || {
            let steam = install_scan::steam_default_root();
            let home = std::env::var("HOME").unwrap_or_default();
            let epic = PathBuf::from(&home).join(".config/epic");
            let riot = PathBuf::from(&home).join("Riot Games");
            let custom = PathBuf::from(&home).join(".config/openmouse/custom-games.json");
            let games = install_scan::scan_all(&steam, &epic, &riot, &custom);
            logging::log_line(&format!("scanned {} installed games", games.len()));
            let mut watcher = GameWatcher::new();
            let mut prev_conflicts: Vec<String> = Vec::new();
            loop {
                std::thread::sleep(POLL_INTERVAL);
                let procs = openmouse_platform::game_watcher::list_processes();
                let names = openmouse_platform::game_watcher::friendly_conflict_names(
                    &openmouse_platform::game_watcher::conflicting_apps(&procs),
                );
                if names != prev_conflicts {
                    prev_conflicts = names.clone();
                    if let Some(q) = openmouse_ui::state::shared_event_queue() {
                        if let Ok(mut guard) = q.lock() {
                            guard.push_back(EngineEvent::ConflictsChanged(names));
                        }
                    }
                    openmouse_ui::state::wake_from_anywhere();
                }
                for ev in watcher.poll(&games) {
                    logging::log_line(&format!("game event: {ev:?}"));
                    match &ev {
                        GameEvent::Launched(name) => {
                            let _ = cmd_tx_g.send(EngineCmd::ActiveGame(Some(name.clone())));
                        }
                        GameEvent::Exited(_) => {
                            let _ = cmd_tx_g.send(EngineCmd::ActiveGame(None));
                        }
                    }
                    if cmd_tx_g.send(EngineCmd::Refresh { quiet: true, force: false }).is_err() { return; }
                }
            }
        }).ok();
    }

    let _keepalive = worker_keepalive;
    let spec = openmouse_ui::app_spec();
    let app = rune::App::new(spec);
    let handle = std::sync::Arc::new(app.handle());
    let _tray = {
        let show = handle.clone();
        let quit = handle.clone();
        openmouse_platform::tray::TrayController::new(
            "OpenMouse",
            move || show.open(),
            move || quit.quit(),
        )
        .map_err(|e| logging::log_line(&format!("tray unavailable: {e}")))
        .ok()
    };
    // Launch with the persisted font-smoothing mode (Settings can switch it live after).
    let startup_smoothing = openmouse_ui::theme::font_smoothing_mode(
        &openmouse_core::settings::load_settings().font_smoothing,
    );
    rune::run_windows(move |_displays| {
        vec![rune::WindowSpec::from_app("openmouse", app)
            .app_id("openmouse")
            .font_smoothing(startup_smoothing)]
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap_json(snap: &StatusSnapshot) -> String {
        serde_json::to_string(snap).expect("snapshot json")
    }

    #[test]
    fn waybar_format_connected_wired_warning_offline() {
        let snap = StatusSnapshot {
            connected: true,
            device_name: Some("Superlight 2".into()),
            battery_pct: Some(84),
            charging: false,
            dpi: Some(1600),
            polling_hz: Some(1000),
            active_game: Some("VALORANT".into()),
            low_battery_threshold: 20,
            event: None,
        };
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&snap_json(&snap))).expect("waybar json");
        assert_eq!(out["class"], "connected");
        assert_eq!(out["percentage"], 84);
        assert!(out["text"].as_str().expect("text").contains("84%"));
        let tip = out["tooltip"].as_str().expect("tooltip");
        assert!(tip.contains("Superlight 2"), "{tip}");
        assert!(tip.contains("1600 DPI"), "{tip}");
        assert!(tip.contains("1000 Hz"), "{tip}");
        assert!(tip.contains("Profile: VALORANT"), "{tip}");

        let wired = StatusSnapshot { battery_pct: None, ..snap.clone() };
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&snap_json(&wired))).expect("wired json");
        assert!(out["text"].as_str().expect("text").contains("Wired"));
        assert!(out.get("percentage").is_none());

        let low = StatusSnapshot { battery_pct: Some(15), ..snap.clone() };
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&snap_json(&low))).expect("low json");
        assert_eq!(out["class"], "warning");

        let off = StatusSnapshot::default();
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&snap_json(&off))).expect("offline json");
        assert_eq!(out["class"], "offline");
        assert_eq!(out["text"], "");
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format("not json")).expect("garbage json");
        assert_eq!(out["class"], "offline");
    }
}
