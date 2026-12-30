#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub usage: u16,
    pub down: bool,
}

pub const BACK: u16 = 0x0904;
pub const FORWARD: u16 = 0x0905;
pub const MEDIA: u16 = 0x0c00;

pub fn media_key(usage: u16) -> Option<u16> {
    super::keymap::media_key(u8::try_from(usage.checked_sub(MEDIA)?).ok()?)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
struct KeyInput {
    vk: u16,
    scan: u16,
    scancode: bool,
    extended: bool,
    up: bool,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn keyboard_input(vk: u16, scan: u32, up: bool) -> KeyInput {
    let prefix = scan >> 8;
    if scan == 0 || prefix == 0xe1 {
        return KeyInput { vk, scan: 0, scancode: false, extended: matches!(vk, 0xad..=0xb3), up };
    }
    let extended = prefix == 0xe0 || matches!(vk, 0x21..=0x28 | 0x2d | 0x2e);
    KeyInput { vk: 0, scan: (scan & 0xff) as u16, scancode: true, extended, up }
}

#[cfg(target_os = "windows")]
pub fn send(event: KeyEvent) {
    use std::mem::size_of;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
        KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{XBUTTON1, XBUTTON2};

    let submit = |input: INPUT| {
        if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } != 1 {
            crate::logging::log("[macros] Windows did not accept the key input");
        }
    };
    if matches!(event.usage, BACK | FORWARD) {
        let button = if event.usage == BACK { XBUTTON1 } else { XBUTTON2 };
        let flags = if event.down { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP };
        let mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: u32::from(button), dwFlags: flags, time: 0, dwExtraInfo: 0 };
        return submit(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } });
    }
    let usage = u8::try_from(event.usage).ok();
    let printable = usage.and_then(|usage| super::keymap::scan_code(usage).or_else(|| super::keymap::numpad_scan(usage)));
    let (vk, scan) = match (printable, media_key(event.usage)) {
        (Some(scan), _) => (0, u32::from(scan)),
        (None, Some(vk)) => (vk, 0),
        (None, None) => {
            let Some(vk) = usage.and_then(super::keymap::virtual_key) else {
                crate::logging::log(&format!("[macros] key 0x{:02x} cannot be pressed", event.usage));
                return;
            };
            (vk, unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) })
        }
    };
    let key = keyboard_input(vk, scan, !event.down);
    let mut flags = if key.up { KEYEVENTF_KEYUP } else { 0 };
    if key.scancode {
        flags |= KEYEVENTF_SCANCODE;
    }
    if key.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    submit(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key.vk,
                wScan: key.scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

#[cfg(target_os = "linux")]
pub use super::inject_linux::send;
#[cfg(target_os = "macos")]
pub use super::inject_macos::send;

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub fn send(event: KeyEvent) {
    crate::logging::log(&format!("[macros] key presses are not carried out on this system ({event:?})"));
}

pub fn permission_note() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    if super::inject_macos::blocked() {
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(super::inject_macos::ask);
        return Some("macOS needs Accessibility access before OpenMouse can press keys: System Settings > Privacy & Security > Accessibility, then turn on OpenMouse.");
    }
    #[cfg(target_os = "linux")]
    if super::inject_linux::blocked() {
        return Some("Linux blocks OpenMouse from pressing keys. Use Fix permissions on the Devices page.");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_goes_by_its_key_code_not_its_ctrl_scan_code() {
        let pause = keyboard_input(0x13, 0xe11d, true);
        assert_eq!((pause.vk, pause.scan, pause.scancode, pause.extended), (0x13, 0, false, false));
        let a = keyboard_input(0x41, 0x1e, true);
        assert_eq!((a.vk, a.scan, a.scancode, a.extended, a.up), (0, 0x1e, true, false, true));
        let right_ctrl = keyboard_input(0xa3, 0xe01d, true);
        assert_eq!((right_ctrl.scan, right_ctrl.scancode, right_ctrl.extended), (0x1d, true, true));
        let left = keyboard_input(0x25, 0x4b, true);
        assert_eq!((left.scan, left.scancode, left.extended), (0x4b, true, true));
        let numpad = [0xe035, 0xe01c, 0x4f].map(|scan| keyboard_input(0, scan, false)).map(|key| (key.scan, key.scancode, key.extended));
        assert_eq!(numpad, [(0x35, true, true), (0x1c, true, true), (0x4f, true, false)]);
        let mute = keyboard_input(0xad, 0, false);
        assert_eq!((mute.vk, mute.scancode, mute.extended), (0xad, false, true));
        let unknown = keyboard_input(0xff, 0, true);
        assert_eq!((unknown.vk, unknown.scancode), (0xff, false));
    }
}
