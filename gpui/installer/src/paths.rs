//! Per-user install location and shortcut paths - no admin rights needed
//! anywhere in this crate.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const APP_DISPLAY_NAME: &str = "OpenMouse Desktop";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const UNINSTALL_EXE_NAME: &str = "openmouse-uninstaller.exe";

/// `%LOCALAPPDATA%\Programs\OpenMouse Desktop` on Windows.
pub fn default_install_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Programs")
        .join(APP_DISPLAY_NAME)
}

/// Settled on first use and kept for the whole run: uninstalling removes the
/// registry entry it is read from, and the self-delete afterwards still has
/// to find the same folder.
static INSTALL_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where the app goes: the folder picked on the welcome screen, else where an
/// earlier install went (so updates and the uninstaller follow it), else the
/// default.
pub fn install_dir() -> PathBuf {
    let mut dir = INSTALL_DIR.lock().unwrap_or_else(|e| e.into_inner());
    dir.get_or_insert_with(|| crate::registry::installed_location().unwrap_or_else(default_install_dir)).clone()
}

/// Installs into `parent`, always in a folder of the app's own: uninstalling
/// deletes the install folder whole, so it must never be one shared with
/// anything else (picking D:/Apps must not wipe D:/Apps).
pub fn choose_install_dir(parent: &Path) -> Result<PathBuf, String> {
    let dir = own_folder(parent);
    holds_only_our_files(&dir).map_err(|why| format!("{why} Pick another folder."))?;
    *INSTALL_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
    Ok(dir)
}

/// New, empty, or an earlier copy of the app: the only folders the uninstaller
/// may later delete whole. A folder that merely has the app's name is not enough,
/// and one that can't be read through to the end is refused too.
fn holds_only_our_files(dir: &Path) -> Result<(), String> {
    let ours = [crate::payload::APP_EXE_NAME, crate::payload::APP_PDB_NAME, UNINSTALL_EXE_NAME, "openmouse-gpui.exe"];
    let unreadable = |e: std::io::Error| format!("{} can't be read: {e}.", dir.display());
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other.map_err(unreadable)?,
    };
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        let is_file = entry.file_type().map_err(unreadable)?.is_file();
        let name = entry.file_name();
        if !is_file || !ours.iter().any(|ours| name.to_string_lossy().eq_ignore_ascii_case(ours)) {
            return Err(format!("{} already has other files in it.", dir.display()));
        }
    }
    Ok(())
}

fn own_folder(parent: &Path) -> PathBuf {
    if parent.file_name().is_some_and(|name| name.eq_ignore_ascii_case(APP_DISPLAY_NAME)) {
        parent.to_path_buf()
    } else {
        parent.join(APP_DISPLAY_NAME)
    }
}

pub fn app_exe_path() -> PathBuf {
    install_dir().join(crate::payload::APP_EXE_NAME)
}

pub fn app_pdb_path() -> PathBuf {
    install_dir().join(crate::payload::APP_PDB_NAME)
}

pub fn uninstaller_exe_path() -> PathBuf {
    install_dir().join(UNINSTALL_EXE_NAME)
}

/// What the app keeps between runs: settings, game profiles, themes and custom
/// games under `%APPDATA%\openmouse`; logs, caches and downloaded updates under
/// `%LOCALAPPDATA%\openmouse`. Must match the folders the app itself uses.
pub fn data_dirs() -> Vec<PathBuf> {
    [dirs::config_dir(), dirs::data_local_dir()].into_iter().flatten().map(|dir| dir.join("openmouse")).collect()
}

/// `%APPDATA%\Microsoft\Windows\Start Menu\Programs\OpenMouse Desktop.lnk`.
pub fn start_menu_shortcut_path() -> Option<PathBuf> {
    dirs::data_dir().map(|appdata| {
        appdata
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(format!("{APP_DISPLAY_NAME}.lnk"))
    })
}

pub fn desktop_shortcut_path() -> Option<PathBuf> {
    dirs::desktop_dir().map(|dir| dir.join(format!("{APP_DISPLAY_NAME}.lnk")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_folder_gets_its_own_subfolder() {
        assert_eq!(own_folder(Path::new("D:/Apps")), Path::new("D:/Apps").join(APP_DISPLAY_NAME));
        assert_eq!(own_folder(Path::new("D:/Apps/openmouse desktop")), Path::new("D:/Apps/openmouse desktop"));
        // A drive root too: never the root itself.
        assert_eq!(own_folder(Path::new("D:/")), Path::new("D:/").join(APP_DISPLAY_NAME));
    }

    #[test]
    fn only_new_empty_or_earlier_install_folders_are_taken() {
        let root = std::env::temp_dir().join(format!("openmouse-installer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(holds_only_our_files(&root.join("missing")).is_ok());
        std::fs::create_dir_all(&root).unwrap();
        assert!(holds_only_our_files(&root).is_ok());
        std::fs::write(root.join(crate::payload::APP_EXE_NAME), b"").unwrap();
        std::fs::write(root.join(UNINSTALL_EXE_NAME), b"").unwrap();
        assert!(holds_only_our_files(&root).is_ok());
        std::fs::write(root.join("backup.zip"), b"").unwrap();
        assert!(holds_only_our_files(&root).is_err());
        std::fs::remove_file(root.join("backup.zip")).unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        assert!(holds_only_our_files(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
