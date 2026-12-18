//! Add/Remove Programs entry (`HKCU\...\Uninstall\OpenMouseDesktop`) - same
//! `winreg` crate and per-user `HKEY_CURRENT_USER` pattern already used by
//! `gpui/src/autostart.rs` for the Run-key entry.

#[cfg(windows)]
mod imp {
    use crate::{paths, payload};
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenMouseDesktop";
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    pub fn write() -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _disposition) = hkcu.create_subkey(UNINSTALL_KEY).map_err(|e| e.to_string())?;

        let install_dir = paths::install_dir().to_string_lossy().into_owned();
        let app_exe = paths::app_exe_path().to_string_lossy().into_owned();
        let uninstaller = paths::uninstaller_exe_path().to_string_lossy().into_owned();
        // KB, rounded up to at least 1 so an empty/odd build never reports 0.
        let size_kb = ((payload::uncompressed_bytes() / 1024) as u32).max(1);

        key.set_value("DisplayName", &paths::APP_DISPLAY_NAME.to_string()).map_err(|e| e.to_string())?;
        // Nightly CI sets OPENMOUSE_DISPLAY_VERSION (e.g. 1.10.0-nightly.202612180300)
        // so Add/Remove Programs shows the build; stable builds leave it unset.
        let display_version = option_env!("OPENMOUSE_DISPLAY_VERSION").filter(|v| !v.is_empty()).unwrap_or(paths::APP_VERSION);
        key.set_value("DisplayVersion", &display_version.to_string()).map_err(|e| e.to_string())?;
        key.set_value("Publisher", &"OpenMouse Project".to_string()).map_err(|e| e.to_string())?;
        key.set_value("InstallLocation", &install_dir).map_err(|e| e.to_string())?;
        key.set_value("DisplayIcon", &format!("{app_exe},0")).map_err(|e| e.to_string())?;
        key.set_value("UninstallString", &format!("\"{uninstaller}\" {}", crate::UNINSTALL_ARG)).map_err(|e| e.to_string())?;
        key.set_value("NoModify", &1u32).map_err(|e| e.to_string())?;
        key.set_value("NoRepair", &1u32).map_err(|e| e.to_string())?;
        key.set_value("EstimatedSize", &size_kb).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Where an earlier install went, from its Add/Remove Programs entry.
    pub fn installed_location() -> Option<std::path::PathBuf> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
        let dir: String = key.get_value("InstallLocation").ok()?;
        (!dir.trim().is_empty()).then(|| dir.into())
    }

    pub fn remove() -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(run_key) = hkcu.open_subkey_with_flags(RUN_KEY, winreg::enums::KEY_WRITE) {
            let _ = run_key.delete_value(paths::APP_DISPLAY_NAME);
        }
        match hkcu.delete_subkey_all(UNINSTALL_KEY) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn write() -> Result<(), String> {
        Ok(())
    }
    pub fn remove() -> Result<(), String> {
        Ok(())
    }
    pub fn installed_location() -> Option<std::path::PathBuf> {
        None
    }
}

pub use imp::{installed_location, remove, write};
