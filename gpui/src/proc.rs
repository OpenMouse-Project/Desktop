//! Child-process helpers.

use std::process::Command;

/// Keeps a console window from flashing up on Windows when this GUI app starts a
/// command-line tool (`curl`). No effect elsewhere.
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(windows)]
pub fn foreground_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    (pid != 0).then_some(pid)
}

#[cfg(target_os = "macos")]
pub fn foreground_pid() -> Option<u32> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let workspace: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut Object = msg_send![workspace, frontmostApplication];
        if app.is_null() {
            return None;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        u32::try_from(pid).ok().filter(|pid| *pid != 0)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn foreground_pid() -> Option<u32> {
    None
}

#[cfg(windows)]
pub fn outranks_us(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

    unsafe fn elevated(process: HANDLE) -> Result<bool, u32> {
        let mut token: HANDLE = std::ptr::null_mut();
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let mut read = 0;
        let ok = unsafe { GetTokenInformation(token, TokenElevation, (&raw mut elevation).cast(), size, &mut read) };
        unsafe { CloseHandle(token) };
        Ok(ok != 0 && elevation.TokenIsElevated != 0)
    }

    unsafe {
        if elevated(GetCurrentProcess()) == Ok(true) {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let theirs = elevated(process);
        CloseHandle(process);
        matches!(theirs, Ok(true) | Err(ERROR_ACCESS_DENIED))
    }
}

#[cfg(not(windows))]
pub fn outranks_us(_pid: u32) -> bool {
    false
}

pub fn knows_focus() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_never_outranks_itself() {
        assert!(!super::outranks_us(std::process::id()));
    }
}
