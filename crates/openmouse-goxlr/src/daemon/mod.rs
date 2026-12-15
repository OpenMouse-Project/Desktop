// Device logic vendored from goxlr-utility's daemon at commit
// 49ab4e434f1d88c1b6005926a5734070cf8a709b. MIT licensed, Copyright (c) Craig
// McLure, Nathan Adams; see ../LICENSE. Changes: crate paths, the tray, HTTP,
// IPC socket, CLI, TTS and autostart glue are dropped (OpenMouse Desktop owns those).
#![allow(dead_code, clippy::all)]

use std::sync::{LazyLock, Mutex};

use enum_map::EnumMap;
use goxlr_ipc::FirmwareSource;

pub mod audio;
pub mod device;
pub mod events;
pub mod files;
pub mod firmware;
pub mod mic_profile;
pub mod primary_worker;
pub mod profile;
pub mod server_packet;
pub mod settings;
pub mod shutdown;

pub use files::FileManager;
pub use settings::SettingsHandle;
pub use shutdown::Shutdown;

// The goxlr-utility release this port matches; reported as daemon_version.
pub const VERSION: &str = "1.2.4";

pub const FIRMWARE_PATHS: EnumMap<FirmwareSource, &str> = EnumMap::from_array([
    "https://utility.frostycoolslug.com/update-site/stable/",
    "https://utility.frostycoolslug.com/update-site/beta/",
]);

pub static OVERRIDE_SAMPLER_INPUT: Mutex<Option<String>> = Mutex::new(None);
pub static OVERRIDE_SAMPLER_OUTPUT: Mutex<Option<String>> = Mutex::new(None);

pub static SYSTEM_LOCALE: LazyLock<String> = LazyLock::new(|| {
    sys_locale::get_locale()
        .unwrap_or_else(|| String::from("en_GB"))
        .replace('-', "_")
});

pub mod platform {
    use std::path::PathBuf;

    use anyhow::Result;

    // There is no separate GoXLR Utility UI app; the OpenMouse page is the UI.
    pub fn get_ui_app_path() -> Option<PathBuf> {
        None
    }

    // OpenMouse Desktop is the daemon now, so its own launch-at-login stands in.
    pub fn has_autostart() -> bool {
        crate::autostart_enabled()
    }

    pub fn set_autostart(enabled: bool) -> Result<()> {
        crate::set_autostart(enabled).map_err(anyhow::Error::msg)
    }
}
