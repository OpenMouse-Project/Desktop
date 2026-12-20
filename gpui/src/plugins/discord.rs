//! Official built-in Discord Rich Presence plugin (`discord-rpc`).
//!
//! Runs natively in Rust with zero serialization or JS overhead. IPC calls
//! happen on a lightweight event-driven worker thread (spawned only while the
//! plugin is enabled) that coalesces rapid DPI/polling changes over 1500ms so
//! Discord rate limits are respected and the UI thread never blocks.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use openmouse_presence::Presence;

use super::manifest::{
    AppSnapshot, DeviceSnapshot, Plugin, PluginConfig, PluginManifest, PluginPermission,
    PluginSettingDef, PluginStatus, PLUGIN_ID_DISCORD,
};

pub const SETTING_SHOW_DEVICE: &str = "show_device";
pub const SETTING_SHOW_GAME: &str = "show_game";
pub const SETTING_SHOW_STATS: &str = "show_stats";
pub const SETTING_SHOW_TIMESTAMP: &str = "show_timestamp";

const DEBOUNCE: Duration = Duration::from_millis(1500);

enum WorkerCmd {
    Enable { details: String, state: String, show_timestamp: bool },
    Update { details: String, state: String, show_timestamp: bool },
    Disable,
}

/// Picks the connected mouse Discord Rich Presence should show.
///
/// When `active_mouse` tracking is supported and has observed a mouse, only
/// that active mouse is shown (so an idle wired mouse plugged in on the desk
/// never overrides the mouse actually in use, and an unsupported active mouse
/// doesn't falsely show an idle one). Before any movement is observed (or on
/// platforms without raw-input tracking), falls back to the open mouse or the
/// first connected mouse.
pub fn choose_presence_device(
    tiles: &[(&str, bool)],
    active: Option<&str>,
    open: Option<&str>,
    follows: bool,
) -> Option<usize> {
    let ready = |wanted: Option<&str>| tiles.iter().position(|(key, ok)| *ok && Some(*key) == wanted);
    if follows {
        if let Some(active_key) = active {
            return tiles
                .iter()
                .position(|(key, ok)| *ok && crate::active_mouse::key_matches_active(key, active_key));
        }
    }
    ready(open).or_else(|| tiles.iter().position(|(_, ok)| *ok))
}

fn select_device(snapshot: &AppSnapshot) -> Option<&DeviceSnapshot> {
    let open_keyboard = snapshot
        .devices
        .iter()
        .find(|d| d.keyboard && snapshot.open_device_key.as_deref() == Some(d.key.as_str()));
    if open_keyboard.is_some() {
        return open_keyboard;
    }
    let tiles: Vec<(&str, bool)> = snapshot
        .devices
        .iter()
        .map(|d| (d.key.as_str(), !d.keyboard && d.dpi.is_some()))
        .collect();
    choose_presence_device(
        &tiles,
        snapshot.active_mouse_key.as_deref(),
        snapshot.open_device_key.as_deref(),
        snapshot.active_mouse_supported,
    )
    .map(|i| &snapshot.devices[i])
}

/// Composes the `(details, state)` lines shown in Discord (and in the live preview).
pub fn compose_presence_text(
    config: &PluginConfig,
    snapshot: &AppSnapshot,
    sample_game: Option<&str>,
) -> (String, String) {
    if let Some(goxlr) = snapshot.open_goxlr.as_deref() {
        return crate::presence_text::compose(
            share(config),
            &crate::presence_text::Facts {
                topic: crate::presence_text::Topic::Goxlr,
                running_game: snapshot.running_game.as_deref().or(sample_game),
                device_name: Some(goxlr),
                dpi: None,
                polling_hz: None,
            },
        );
    }
    let chosen = select_device(snapshot);
    crate::presence_text::compose(
        share(config),
        &crate::presence_text::Facts {
            topic: if chosen.is_some_and(|d| d.keyboard) {
                crate::presence_text::Topic::Keyboard
            } else {
                crate::presence_text::Topic::Mouse
            },
            running_game: snapshot.running_game.as_deref().or(sample_game),
            device_name: chosen.map(|d| d.name.as_str()),
            dpi: chosen.and_then(|d| d.dpi),
            polling_hz: chosen.and_then(|d| d.polling_hz),
        },
    )
}

fn share(config: &PluginConfig) -> crate::presence_text::Share {
    crate::presence_text::Share {
        game: config.get_bool(SETTING_SHOW_GAME, true),
        device: config.get_bool(SETTING_SHOW_DEVICE, true),
        stats: config.get_bool(SETTING_SHOW_STATS, false),
    }
}

pub fn discord_manifest() -> PluginManifest {
    PluginManifest {
        id: PLUGIN_ID_DISCORD.to_string(),
        name: "Discord Rich Presence".to_string(),
        author: "OpenMouse".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        description: "Show your device and current game in your Discord status.".to_string(),
        verified: true,
        builtin: true,
        icon: "discord".to_string(),
        permissions: vec![
            PluginPermission::DeviceRead,
            PluginPermission::GameRead,
            PluginPermission::DiscordIpc,
        ],
        settings: vec![
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_DEVICE.to_string(),
                title: "Connected device".to_string(),
                description: "The device you're working on, e.g. PRO X SUPERLIGHT 2c.".to_string(),
                default: true,
                icon: Some("mouse".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_GAME.to_string(),
                title: "Current game".to_string(),
                description: "\"Playing …\" while a game from your library is running.".to_string(),
                default: true,
                icon: Some("gamepad".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_STATS.to_string(),
                title: "Live stats".to_string(),
                description: "Your mouse's current DPI and polling rate.".to_string(),
                default: false,
                icon: Some("gauge".to_string()),
            },
            PluginSettingDef::Toggle {
                key: SETTING_SHOW_TIMESTAMP.to_string(),
                title: "Elapsed time".to_string(),
                description: "Show the elapsed session timestamp in your status.".to_string(),
                default: true,
                icon: Some("clock".to_string()),
            },
        ],
        entry: None,
        homepage: Some("https://openmouse.app".to_string()),
    }
}

pub struct DiscordPlugin {
    manifest: PluginManifest,
    presence: Arc<Presence>,
    enabled: Arc<AtomicBool>,
    last_error: Arc<Mutex<Option<String>>>,
    config: PluginConfig,
    tx: Option<mpsc::Sender<WorkerCmd>>,
}

impl Default for DiscordPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordPlugin {
    pub fn new() -> Self {
        Self {
            manifest: discord_manifest(),
            presence: Arc::new(Presence::default()),
            enabled: Arc::new(AtomicBool::new(false)),
            last_error: Arc::new(Mutex::new(None)),
            config: PluginConfig::default(),
            tx: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.presence.is_connected()
    }

    pub fn preview_text(
        &self,
        config: &PluginConfig,
        snapshot: &AppSnapshot,
        sample_game: Option<&str>,
    ) -> (String, String) {
        compose_presence_text(config, snapshot, sample_game)
    }

    fn ensure_worker(&mut self) -> &mpsc::Sender<WorkerCmd> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel::<WorkerCmd>();
            let presence = self.presence.clone();
            let last_error = self.last_error.clone();
            let _ = std::thread::Builder::new()
                .name("plugin-discord-rpc".into())
                .spawn(move || run_worker(rx, presence, last_error));
            self.tx = Some(tx);
        }
        self.tx.as_ref().expect("worker sender just created")
    }
}

fn run_worker(
    rx: mpsc::Receiver<WorkerCmd>,
    presence: Arc<Presence>,
    last_error: Arc<Mutex<Option<String>>>,
) {
    let mut pending: Option<(String, String, bool, Instant)> = None;

    loop {
        let cmd = match &pending {
            Some((_, _, _, deadline)) => {
                let now = Instant::now();
                if now >= *deadline {
                    let (details, state, show_timestamp, _) = pending.take().unwrap();
                    let _ = presence.update_activity(details, state, show_timestamp);
                    continue;
                }
                match rx.recv_timeout(*deadline - now) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some((details, state, show_timestamp, _)) = pending.take() {
                            let _ = presence.update_activity(details, state, show_timestamp);
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => None,
                }
            }
            None => rx.recv().ok(),
        };

        match cmd {
            Some(WorkerCmd::Enable { details, state, show_timestamp }) => {
                match presence.enable(show_timestamp) {
                    Ok(()) => {
                        if let Ok(mut err) = last_error.lock() {
                            *err = None;
                        }
                        let _ = presence.update_activity(details, state, show_timestamp);
                    }
                    Err(error) => {
                        if let Ok(mut err) = last_error.lock() {
                            *err = Some(format!(
                                "Discord Rich Presence is on but unavailable: {error}. Is Discord running?"
                            ));
                        }
                    }
                }
            }
            Some(WorkerCmd::Update { details, state, show_timestamp }) => {
                pending = Some((details, state, show_timestamp, Instant::now() + DEBOUNCE));
            }
            Some(WorkerCmd::Disable) | None => {
                pending = None;
                let res = presence.disable();
                if let Ok(mut err) = last_error.lock() {
                    *err = res.err().map(|e| format!("Could not disconnect from Discord: {e}"));
                }
                if cmd.is_none() {
                    break;
                }
            }
        }
    }
}

impl Drop for DiscordPlugin {
    fn drop(&mut self) {
        self.disable();
    }
}

impl Plugin for DiscordPlugin {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    fn status(&self) -> PluginStatus {
        if !self.enabled.load(Ordering::Relaxed) {
            return PluginStatus::Off;
        }
        if self.presence.is_connected() {
            PluginStatus::Running("Connected".to_string())
        } else {
            PluginStatus::Waiting("Waiting for Discord".to_string())
        }
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|e| e.clone())
    }

    fn enable(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) -> Result<(), String> {
        self.config = config.clone();
        self.enabled.store(true, Ordering::Relaxed);
        if let Ok(mut err) = self.last_error.lock() {
            *err = None;
        }
        let (details, state) = compose_presence_text(&self.config, snapshot, None);
        let show_timestamp = self.config.get_bool(SETTING_SHOW_TIMESTAMP, true);
        let tx = self.ensure_worker();
        let _ = tx.send(WorkerCmd::Enable { details, state, show_timestamp });
        Ok(())
    }

    fn disable(&mut self) {
        self.enabled.store(false, Ordering::Relaxed);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WorkerCmd::Disable);
        }
        if let Ok(mut err) = self.last_error.lock() {
            *err = None;
        }
    }

    fn on_config_changed(&mut self, config: &PluginConfig, snapshot: &AppSnapshot) {
        self.config = config.clone();
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let (details, state) = compose_presence_text(&self.config, snapshot, None);
        let show_timestamp = self.config.get_bool(SETTING_SHOW_TIMESTAMP, true);
        if let Some(tx) = &self.tx {
            let _ = tx.send(WorkerCmd::Update { details, state, show_timestamp });
        }
    }

    fn on_state_changed(&mut self, snapshot: &AppSnapshot) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let (details, state) = compose_presence_text(&self.config, snapshot, None);
        let show_timestamp = self.config.get_bool(SETTING_SHOW_TIMESTAMP, true);
        if let Some(tx) = &self.tx {
            let _ = tx.send(WorkerCmd::Update { details, state, show_timestamp });
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::choose_presence_device;

    #[test]
    fn discord_presence_follows_active_mouse_and_ignores_idle_wired_mouse() {
        let tiles = [("wired", true), ("wireless", true)];
        assert_eq!(choose_presence_device(&tiles, Some("wireless"), Some("wired"), true), Some(1));
        assert_eq!(choose_presence_device(&tiles, Some("other"), Some("wired"), true), None);
        assert_eq!(choose_presence_device(&tiles, None, Some("wired"), true), Some(0));
        assert_eq!(choose_presence_device(&tiles, Some("wireless"), Some("wired"), false), Some(0));
    }
}
