pub mod colors;
pub mod devices;
pub mod paths;
pub mod payload;
pub mod registry;
pub mod shortcuts;

/// Passed to the copy of this binary left in the install directory, so the
/// Add/Remove Programs `UninstallString` can run the exact same .exe in its
/// other mode instead of needing a second embedded binary.
pub const UNINSTALL_ARG: &str = "--uninstall";

/// Passed by the running app's in-app updater: installs silently over the
/// existing copy (waiting for / closing the running app if needed) and
/// relaunches OpenMouse Desktop.
pub const UPDATE_ARG: &str = "--update";

/// One step of the install, reported back to the UI as it runs.
#[derive(Debug, Clone)]
pub struct StepUpdate {
    pub label: &'static str,
    pub done: usize,
    pub total: usize,
}

/// Copies the embedded app payload and this running .exe (as the
/// uninstaller) into the install directory, then writes the Start Menu
/// shortcut, the optional Desktop shortcut, and the Add/Remove Programs
/// registry entry. `report` is called after each step for progress UI.
pub fn install(desktop_shortcut: bool, mut report: impl FnMut(StepUpdate)) -> Result<(), String> {
    let total = if desktop_shortcut { 5 } else { 4 };
    let mut done = 0;
    let mut step = |label: &'static str, result: Result<(), String>, report: &mut dyn FnMut(StepUpdate)| {
        done += 1;
        report(StepUpdate { label, done, total });
        result
    };

    let dir = paths::install_dir();
    step(
        "Creating install folder",
        std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display())),
        &mut report,
    )?;

    step(
        "Installing OpenMouse Desktop",
        payload::app_exe()
            .and_then(|bytes| write_with_retry(&paths::app_exe_path(), &bytes))
            .and_then(|()| payload::app_pdb())
            .and_then(|bytes| write_with_retry(&paths::app_pdb_path(), &bytes))
            .map(|()| {
                // Remove legacy pre-1.0 binary name if upgrading in place.
                let _ = std::fs::remove_file(dir.join("openmouse-gpui.exe"));
            }),
        &mut report,
    )?;

    step(
        "Installing the uninstaller",
        std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|self_exe| std::fs::copy(self_exe, paths::uninstaller_exe_path()).map_err(|e| e.to_string()).map(|_| ())),
        &mut report,
    )?;

    step("Adding Start Menu shortcut", shortcuts::create_start_menu(), &mut report)?;

    if desktop_shortcut {
        step("Adding Desktop shortcut", shortcuts::create_desktop(), &mut report)?;
    }

    // Registry last: if anything above failed, Add/Remove Programs never
    // learns about a half-written install.
    registry::write()
}

/// Removes everything `install` created except the running uninstaller binary
/// and its containing directory, which the caller must remove via
/// [`spawn_self_delete`] right as this process exits.
pub fn uninstall() -> Result<(), String> {
    // Release any working-directory handle on the install folder so the
    // self-delete helper can remove it cleanly once we exit.
    let _ = std::env::set_current_dir(std::env::temp_dir());

    stop_running_app();
    remove_file_with_retry(&paths::app_exe_path())?;
    let _ = remove_file_with_retry(&paths::app_pdb_path());
    let _ = remove_file_with_retry(&paths::install_dir().join("openmouse-gpui.exe"));

    shortcuts::remove_start_menu();
    shortcuts::remove_desktop();
    registry::remove()
}

/// Deletes the app's settings and data folders, after [`uninstall`]. Tries
/// every folder and names each one that could not go.
pub fn delete_data() -> Result<(), String> {
    let failed: Vec<String> = paths::data_dirs()
        .into_iter()
        .filter_map(|dir| match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Some(format!("{}: {e}", dir.display())),
            _ => None,
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("OpenMouse Desktop was removed, but some of its data couldn't be. {}", failed.join("; ")))
    }
}

/// Windows won't let a running .exe delete its own containing directory.
/// Spawns a detached helper from `%TEMP%` that retries removing the install
/// directory until this process has exited and released its file lock.
#[cfg(windows)]
pub fn spawn_self_delete(install_dir: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Pass the path via an environment variable and use `raw_arg` so paths
    // with spaces (e.g. `OpenMouse Desktop`) are never mangled by Rust's
    // C-runtime quote escaping when handed to `cmd.exe`.
    let _ = std::process::Command::new("cmd")
        .current_dir(std::env::temp_dir())
        .env("OPENMOUSE_DELETE_DIR", install_dir)
        .raw_arg(r#"/C for /L %i in (1,1,30) do @(rmdir /s /q "%OPENMOUSE_DELETE_DIR%" 2>nul & if not exist "%OPENMOUSE_DELETE_DIR%" exit /b 0 & ping -n 2 127.0.0.1 >nul)"#)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(not(windows))]
pub fn spawn_self_delete(_install_dir: &std::path::Path) {}

fn remove_file_with_retry(path: &std::path::Path) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..12 {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt == 2 {
                    stop_running_app();
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
    }
    Err(format!("couldn't remove {}: {last_err}", path.display()))
}

/// Writes `bytes` to `path`, closing a running `openmouse-gpui.exe` and
/// retrying briefly if Windows holds a file lock on the existing binary.
fn write_with_retry(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let mut killed = false;
    let mut last_err = String::new();
    for attempt in 0..12 {
        match std::fs::write(path, bytes) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt >= 2 && !killed {
                    stop_running_app();
                    killed = true;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
    }
    Err(format!("couldn't write {}: {last_err}", path.display()))
}

#[cfg(windows)]
fn stop_running_app() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for image in [payload::APP_EXE_NAME, "openmouse-gpui.exe"] {
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", image, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

#[cfg(not(windows))]
fn stop_running_app() {}
