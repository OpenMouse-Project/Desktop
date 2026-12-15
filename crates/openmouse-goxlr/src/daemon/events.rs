// This file primarily handles 'global' events which may occur inside the daemon from a potential
// variety of sources, which affect other parts of the daemon.

use crate::daemon::primary_worker::DeviceStateChange;
use crate::daemon::{SettingsHandle, Shutdown};
use goxlr_ipc::PathTypes;
use log::{debug, warn};
use tokio::sync::mpsc::{Receiver, Sender};
use tokio::sync::oneshot;

#[derive(Debug)]
#[allow(dead_code)]
pub enum EventTriggers {
    TTSMessage(String),
    Stop(bool),
    Sleep(oneshot::Sender<()>),
    Wake(oneshot::Sender<()>),
    Lock,
    Unlock,
    Open(PathTypes),
    Activate,
    OpenUi,
    DevicesStopped,
}

#[derive(Clone)]
pub struct DaemonState {
    pub shutdown: Shutdown,
    pub settings_handle: SettingsHandle,
}

// OpenMouse port: no TTS, tray or UI launching; Ctrl+C and OS shutdown reach this
// as EventTriggers::Stop from the plugin.
pub async fn spawn_event_handler(
    state: DaemonState,
    mut rx: Receiver<EventTriggers>,
    device_state_tx: Sender<DeviceStateChange>,
) {
    let mut triggered_device_stop = false;
    debug!("Starting Event Loop..");
    while let Some(event) = rx.recv().await {
        match event {
            EventTriggers::Stop(avoid_write) => {
                if !triggered_device_stop {
                    debug!("Shutdown Phase 1 Triggered..");
                    triggered_device_stop = true;
                    let _ = device_state_tx
                        .send(DeviceStateChange::Shutdown(avoid_write))
                        .await;
                } else {
                    debug!("Shutdown Phase 1 already in Progress");
                }
            }
            EventTriggers::DevicesStopped => {
                debug!("Shutdown Phase 2 Triggered..");
                state.shutdown.trigger();
                break;
            }
            EventTriggers::Sleep(sender) => {
                let _ = device_state_tx.send(DeviceStateChange::Sleep(sender)).await;
            }
            EventTriggers::Wake(sender) => {
                let _ = device_state_tx.send(DeviceStateChange::Wake(sender)).await;
            }
            EventTriggers::Open(path_type) => {
                let settings = &state.settings_handle;
                let path = match path_type {
                    PathTypes::Profiles => settings.get_profile_directory().await,
                    PathTypes::MicProfiles => settings.get_mic_profile_directory().await,
                    PathTypes::Presets => settings.get_presets_directory().await,
                    PathTypes::Samples => settings.get_samples_directory().await,
                    PathTypes::Icons => settings.get_icons_directory().await,
                    PathTypes::Logs => settings.get_log_directory().await,
                    PathTypes::Backups => settings.get_backup_directory().await,
                };
                if let Err(error) = open_path(&path) {
                    warn!("Error Opening Path: {:?}", error);
                }
            }
            EventTriggers::TTSMessage(_)
            | EventTriggers::Lock
            | EventTriggers::Unlock
            | EventTriggers::Activate
            | EventTriggers::OpenUi => {}
        }
    }
}

fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(drop)
}
