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

pub fn knows_focus() -> bool {
    cfg!(any(windows, target_os = "macos"))
}
