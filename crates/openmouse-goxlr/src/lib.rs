//! The GoXLR plugin's engine: GoXLR and GoXLR Mini control, ported from
//! goxlr-utility (see daemon/). Runs on its own tokio runtime thread while the
//! plugin is on, and stays idle while GoXLR Utility's goxlr-daemon (or the
//! official GoXLR App) owns the device. The UI reads [`snapshot`] and sends
//! requests with [`request`].

mod daemon;
pub mod files;
mod home;

pub use goxlr_ipc as ipc;
pub use goxlr_types as types;
pub use strum::IntoEnumIterator;
pub use xmltree;
#[cfg(windows)]
mod power_windows;

use std::{
    sync::{LazyLock, Mutex},
    time::Duration,
};

use anyhow::{Context, Result};
use goxlr_ipc::{DaemonRequest, DaemonResponse, DaemonStatus, HttpSettings};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::{mpsc, oneshot, watch};

use daemon::{
    FileManager, SettingsHandle, Shutdown,
    events::{DaemonState, EventTriggers, spawn_event_handler},
    files::{FilePaths, spawn_file_notification_service},
    primary_worker::{DeviceSender, spawn_usb_handler},
};

pub const REASON_STARTING: &str = "starting";
pub const REASON_NO_DEVICE: &str = "no-device";
pub const REASON_UTILITY: &str = "utility-running";
pub const REASON_OFFICIAL_APP: &str = "official-app-running";
pub const REASON_ERROR: &str = "error";
pub const REASON_DRIVER_MISSING: &str = "driver-missing";

const CHECK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Worker {
    usb_tx: DeviceSender,
    events: mpsc::Sender<EventTriggers>,
    paths: FilePaths,
}

struct State {
    reason: &'static str,
    worker: Option<Worker>,
    stopping: bool,
    wanted: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    reason: REASON_STARTING,
    worker: None,
    stopping: false,
    wanted: false,
});

static REVISION: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0).0);

pub(crate) fn status_changed() {
    REVISION.send_modify(|revision| *revision += 1);
}

static STATUS: Mutex<Option<std::sync::Arc<DaemonStatus>>> = Mutex::new(None);

pub(crate) fn set_status(status: &DaemonStatus) {
    *STATUS.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(std::sync::Arc::new(status.clone()));
}

#[derive(Clone)]
pub struct Snapshot {
    pub reason: Option<&'static str>,
    pub status: Option<std::sync::Arc<DaemonStatus>>,
    pub revision: u64,
}

pub fn snapshot() -> Snapshot {
    let revision = *REVISION.borrow();
    let (reason, running) = {
        let state = state();
        (state.reason, state.worker.is_some())
    };
    let status = if running {
        STATUS.lock().unwrap_or_else(|poison| poison.into_inner()).clone()
    } else {
        None
    };
    let has_mixer = status.as_ref().is_some_and(|s| !s.mixers.is_empty());
    Snapshot {
        reason: (!has_mixer).then_some(if running && status.is_some() { REASON_NO_DEVICE } else { reason }),
        status,
        revision,
    }
}

pub fn revision() -> u64 {
    *REVISION.borrow()
}

pub async fn request(request: DaemonRequest) -> Result<DaemonResponse, String> {
    // goxlr-utility reads this path after its own firmware upload endpoint;
    // only TC-Helicon's published firmware is offered here.
    if let DaemonRequest::RunFirmwareUpdate(_, Some(_), _) = request {
        return Err("custom firmware files are not supported".into());
    }
    let Some(handle) = RUNTIME.lock().unwrap_or_else(|poison| poison.into_inner()).clone() else {
        return Err("the GoXLR plugin is off".into());
    };
    let mut worker = worker().map_err(|reason| format!("GoXLR is unavailable: {reason}"))?;
    let answer = handle
        .spawn(async move { daemon::server_packet::handle_packet(request, &mut worker.usb_tx).await })
        .await
        .map_err(|error| error.to_string())?;
    match answer {
        Ok(DaemonResponse::Error(message)) => Err(message),
        Ok(response) => Ok(response),
        Err(error) => Err(error.to_string()),
    }
}

pub fn paths() -> Option<daemon::files::FilePaths> {
    worker().ok().map(|worker| worker.paths)
}

static RUNTIME: Mutex<Option<tokio::runtime::Handle>> = Mutex::new(None);

pub struct Autostart {
    pub is_enabled: fn() -> bool,
    pub set: fn(bool) -> Result<(), String>,
}

static AUTOSTART: std::sync::OnceLock<Autostart> = std::sync::OnceLock::new();

pub fn set_autostart_hooks(hooks: Autostart) {
    let _ = AUTOSTART.set(hooks);
}

pub(crate) fn autostart_enabled() -> bool {
    AUTOSTART.get().is_some_and(|hooks| (hooks.is_enabled)())
}

pub(crate) fn set_autostart(enabled: bool) -> Result<(), String> {
    match AUTOSTART.get() {
        Some(hooks) => (hooks.set)(enabled),
        None => Err("launch at login is unavailable".into()),
    }
}

fn set_reason(reason: &'static str) {
    let changed = {
        let mut state = state();
        let changed = state.reason != reason;
        state.reason = reason;
        changed
    };
    if changed {
        status_changed();
    }
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn usb_tx_status() -> DeviceSender {
    state().worker.as_ref().map(|worker| worker.usb_tx.clone()).expect("worker was just stored")
}

fn worker() -> Result<Worker, &'static str> {
    let state = state();
    state.worker.clone().ok_or(state.reason)
}

pub fn start() {
    let mut runtime = RUNTIME.lock().unwrap_or_else(|poison| poison.into_inner());
    if runtime.is_some() {
        let mut state = state();
        state.stopping = false;
        state.wanted = true;
        return;
    }
    let built = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("goxlr")
        .enable_all()
        .build();
    let rt = match built {
        Ok(rt) => rt,
        Err(error) => {
            log::warn!("could not start the GoXLR runtime: {error}");
            set_reason(REASON_ERROR);
            return;
        }
    };
    *runtime = Some(rt.handle().clone());
    drop(runtime);
    {
        let mut state = state();
        state.stopping = false;
        state.wanted = true;
    }
    if let Err(error) = std::thread::Builder::new().name("goxlr-runtime".into()).spawn(move || rt.block_on(supervise())) {
        log::warn!("could not start the GoXLR runtime thread: {error}");
        *RUNTIME.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
        set_reason(REASON_ERROR);
        return;
    }
    #[cfg(windows)]
    power_windows::spawn();
}

pub fn shutdown() {
    let handle = RUNTIME.lock().unwrap_or_else(|poison| poison.into_inner()).clone();
    if let Some(handle) = handle {
        let _ = std::thread::spawn(move || handle.block_on(stop())).join();
    }
}

pub enum PowerEvent {
    Sleep,
    Wake,
    EndSession { critical: bool },
    EndSessionCancelled,
}

pub fn power(event: PowerEvent) {
    let events = state().worker.as_ref().map(|worker| worker.events.clone());
    match event {
        PowerEvent::Sleep => {
            let Some(events) = events else { return };
            let (tx, mut rx) = oneshot::channel();
            if events.try_send(EventTriggers::Sleep(tx)).is_ok() {
                wait_until(Duration::from_secs(1), || {
                    !matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty))
                });
            }
        }
        PowerEvent::Wake => {
            let Some(events) = events else { return };
            let (tx, _rx) = oneshot::channel();
            let _ = events.try_send(EventTriggers::Wake(tx));
        }
        PowerEvent::EndSession { critical } => {
            let events = {
                let mut state = state();
                state.stopping = true;
                state.worker.as_ref().map(|worker| worker.events.clone())
            };
            let Some(events) = events else { return };
            if events.try_send(EventTriggers::Stop(critical)).is_ok() {
                wait_until(Duration::from_secs(5), || state().worker.is_none());
            }
        }
        PowerEvent::EndSessionCancelled => {
            let mut state = state();
            state.stopping = !state.wanted;
        }
    }
}

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + timeout;
    while !done() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn begin_stop() -> Option<mpsc::Sender<EventTriggers>> {
    let events = {
        let mut state = state();
        state.stopping = true;
        state.wanted = false;
        state.reason = REASON_STARTING;
        state.worker.as_ref().map(|worker| worker.events.clone())
    };
    status_changed();
    events
}

pub fn enabled() -> bool {
    state().wanted
}

pub fn disable() {
    if let Some(events) = begin_stop() {
        let _ = events.try_send(EventTriggers::Stop(false));
    }
}

pub async fn stop() {
    let Some(events) = begin_stop() else { return };
    let _ = events.send(EventTriggers::Stop(false)).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while state().worker.is_some() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn supervise() {
    loop {
        if state().stopping {
            tokio::time::sleep(CHECK_INTERVAL).await;
            continue;
        }
        if !driver_installed() {
            set_reason(if goxlr_ever_connected() {
                REASON_DRIVER_MISSING
            } else {
                REASON_NO_DEVICE
            });
        } else if let Some(reason) = blocking_process() {
            set_reason(reason);
        } else if let Err(error) = run_worker().await {
            log::warn!("GoXLR worker stopped: {error:#}");
            set_reason(REASON_ERROR);
        }
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}

fn settings_path() -> Result<std::path::PathBuf> {
    home::settings_path().context("Couldn't find the app data folder")
}

async fn run_worker() -> Result<()> {
    tokio::task::spawn_blocking(home::adopt_utility).await?;
    let settings = SettingsHandle::load(settings_path()?).await?;
    let file_manager = FileManager::new(&settings).await;
    let paths = file_manager.paths().clone();
    let shutdown = Shutdown::new();

    let (global_tx, global_rx) = mpsc::channel(32);
    let (usb_tx, usb_rx) = mpsc::channel(32);
    let (device_state_tx, device_state_rx) = mpsc::channel(1);
    let (file_tx, file_rx) = mpsc::channel(20);
    let (ready_tx, ready_rx) = oneshot::channel();

    let files = tokio::spawn(spawn_file_notification_service(
        paths.clone(),
        file_tx,
        shutdown.clone(),
    ));
    let http_settings = HttpSettings {
        enabled: true,
        bind_address: String::from("localhost"),
        cors_enabled: false,
        port: 0,
    };
    let usb = tokio::spawn(spawn_usb_handler(
        usb_rx,
        file_rx,
        device_state_rx,
        global_tx.clone(),
        ready_tx,
        shutdown.clone(),
        settings.clone(),
        http_settings,
        file_manager,
    ));
    let _ = ready_rx.await;
    let events = tokio::spawn(spawn_event_handler(
        DaemonState {
            shutdown: shutdown.clone(),
            settings_handle: settings,
        },
        global_rx,
        device_state_tx,
    ));
    let stop_now = {
        let mut state = state();
        state.worker = Some(Worker {
            usb_tx,
            events: global_tx.clone(),
            paths,
        });
        state.reason = REASON_NO_DEVICE;
        state.stopping
    };
    status_changed();
    if stop_now {
        let _ = global_tx.send(EventTriggers::Stop(false)).await;
    }
    log::info!("GoXLR worker started");
    let mut first = usb_tx_status();
    if let Ok(DaemonResponse::Status(status)) = daemon::server_packet::handle_packet(DaemonRequest::GetStatus, &mut first).await {
        // The worker may have published a newer status meanwhile; never replace it.
        let mut current = STATUS.lock().unwrap_or_else(|poison| poison.into_inner());
        if current.is_none() {
            *current = Some(std::sync::Arc::new(status));
            drop(current);
            status_changed();
        }
    }

    let mut stopped = shutdown;
    loop {
        tokio::select! {
            () = stopped.recv() => break,
            () = tokio::time::sleep(CHECK_INTERVAL) => {
                if usb.is_finished() {
                    log::warn!("GoXLR device worker ended; restarting");
                    let _ = global_tx.send(EventTriggers::DevicesStopped).await;
                } else if let Some(reason) = blocking_process() {
                    // Like goxlr-utility when the official app appears: release
                    // the device without running shutdown commands.
                    log::info!("GoXLR is wanted by another app ({reason}); releasing it");
                    set_reason(reason);
                    let _ = global_tx.send(EventTriggers::DevicesStopped).await;
                }
            }
        }
    }
    let _ = tokio::join!(usb, files, events);
    let mut state = state();
    state.worker = None;
    if state.reason == REASON_NO_DEVICE {
        state.reason = REASON_STARTING;
    }
    drop(state);
    *STATUS.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
    status_changed();
    Ok(())
}

/// Whether TC-Helicon's driver is missing (Windows only), checked at most every 5 s.
pub fn driver_missing() -> bool {
    static CHECKED: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    let mut checked = CHECKED.lock().unwrap_or_else(|poison| poison.into_inner());
    match *checked {
        Some((at, missing)) if at.elapsed() < Duration::from_secs(5) => missing,
        _ => {
            let missing = !driver_installed();
            *checked = Some((std::time::Instant::now(), missing));
            missing
        }
    }
}

/// Windows reaches the GoXLR only through TC-Helicon's driver, whose API DLL
/// goxlr-usb loads (and panics without). Same lookup as goxlr-utility.
#[cfg(windows)]
fn driver_installed() -> bool {
    use winreg::{enums::HKEY_CLASSES_ROOT, RegKey};
    let registered = RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey(r"CLSID\{024D0372-641F-4B7B-8140-F4DFE458C982}\InprocServer32")
        .and_then(|key| key.get_value::<String, _>(""))
        .is_ok_and(|path| std::path::Path::new(&path).exists());
    registered
        || std::path::Path::new(
            "C:/Program Files/TC-HELICON/GoXLR_Audio_Driver/W10_x64/goxlr_audioapi_x64.dll",
        )
        .exists()
}

/// Windows keeps a USB device's key after its first plug-in, driver or not,
/// so this tells a GoXLR owner without the driver from everyone else.
#[cfg(windows)]
fn goxlr_ever_connected() -> bool {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let usb = RegKey::predef(HKEY_LOCAL_MACHINE);
    ["VID_1220&PID_8FE0", "VID_1220&PID_8FE4"].iter().any(|id| {
        usb.open_subkey(format!(r"SYSTEM\CurrentControlSet\Enum\USB\{id}"))
            .is_ok()
    })
}

#[cfg(not(windows))]
fn driver_installed() -> bool {
    true
}

#[cfg(not(windows))]
fn goxlr_ever_connected() -> bool {
    false
}

fn blocking_process() -> Option<&'static str> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let names: Vec<String> = system
        .processes()
        .values()
        .map(|process| process.name().to_string_lossy().into_owned())
        .collect();
    blocking_reason(names.iter().map(String::as_str))
}

/// GoXLR Utility's daemon wins over the official app: either one owns the
/// device, and the Utility is the one a user can quit to hand it to OpenMouse.
fn blocking_reason<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let mut found = None;
    for name in names {
        match name.to_ascii_lowercase().as_str() {
            "goxlr-daemon" | "goxlr-daemon.exe" => return Some(REASON_UTILITY),
            "goxlr app.exe" | "goxlr beta app.exe" => found = Some(REASON_OFFICIAL_APP),
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_utility_daemon_or_official_app_blocks_the_plugin() {
        assert_eq!(blocking_reason(["explorer.exe", "openmouse-gpui.exe"]), None);
        assert_eq!(
            blocking_reason(["explorer.exe", "goxlr-daemon.exe"]),
            Some(REASON_UTILITY)
        );
        assert_eq!(blocking_reason(["goxlr-daemon"]), Some(REASON_UTILITY));
        assert_eq!(
            blocking_reason(["GoXLR App.exe"]),
            Some(REASON_OFFICIAL_APP)
        );
        assert_eq!(
            blocking_reason(["GoXLR Beta App.exe", "GOXLR-DAEMON.EXE"]),
            Some(REASON_UTILITY)
        );
        assert_eq!(blocking_reason(["goxlr-daemon-helper.exe"]), None);
    }

    #[test]
    fn disable_records_the_stop_before_returning() {
        disable();
        let state = state();
        assert!(state.stopping && !state.wanted);
    }

    #[tokio::test]
    async fn the_worker_hears_a_shutdown_sent_before_it_waits() {
        let shutdown = Shutdown::new();
        shutdown.clone().trigger();
        let mut stopped = shutdown;
        tokio::time::timeout(Duration::from_secs(1), stopped.recv()).await.expect("the shutdown was missed");
    }
}
