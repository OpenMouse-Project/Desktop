pub fn virtual_key(usage: u8) -> Option<u16> {
    Some(match usage {
        0x04..=0x1d => 0x41 + u16::from(usage - 0x04),
        0x1e..=0x26 => 0x31 + u16::from(usage - 0x1e),
        0x27 => 0x30,
        0x28 => 0x0d,
        0x29 => 0x1b,
        0x2a => 0x08,
        0x2b => 0x09,
        0x2c => 0x20,
        0x2d => 0xbd,
        0x2e => 0xbb,
        0x2f => 0xdb,
        0x30 => 0xdd,
        0x31 => 0xdc,
        0x33 => 0xba,
        0x34 => 0xde,
        0x35 => 0xc0,
        0x36 => 0xbc,
        0x37 => 0xbe,
        0x38 => 0xbf,
        0x39 => 0x14,
        0x3a..=0x45 => 0x70 + u16::from(usage - 0x3a),
        0x46 => 0x2c,
        0x47 => 0x91,
        0x48 => 0x13,
        0x49 => 0x2d,
        0x4a => 0x24,
        0x4b => 0x21,
        0x4c => 0x2e,
        0x4d => 0x23,
        0x4e => 0x22,
        0x4f => 0x27,
        0x50 => 0x25,
        0x51 => 0x28,
        0x52 => 0x26,
        0x53 => 0x90,
        0x68..=0x73 => 0x7c + u16::from(usage - 0x68),
        0xe0 => 0x11,
        0xe1 => 0x10,
        0xe2 => 0x12,
        0xe3 => 0x5b,
        0xe4 => 0xa3,
        0xe5 => 0xa1,
        0xe6 => 0xa5,
        0xe7 => 0x5c,
        _ => return None,
    })
}

const NAMED: &[(&str, u8)] = &[
    ("Enter", 0x28), ("Escape", 0x29), ("Backspace", 0x2a), ("Tab", 0x2b), ("Space", 0x2c),
    ("Minus", 0x2d), ("Equal", 0x2e), ("BracketLeft", 0x2f), ("BracketRight", 0x30),
    ("Backslash", 0x31), ("Semicolon", 0x33), ("Quote", 0x34), ("Backquote", 0x35),
    ("Comma", 0x36), ("Period", 0x37), ("Slash", 0x38), ("CapsLock", 0x39),
    ("PrintScreen", 0x46), ("ScrollLock", 0x47), ("Pause", 0x48), ("Insert", 0x49),
    ("Home", 0x4a), ("PageUp", 0x4b), ("Delete", 0x4c), ("End", 0x4d), ("PageDown", 0x4e),
    ("ArrowRight", 0x4f), ("ArrowLeft", 0x50), ("ArrowDown", 0x51), ("ArrowUp", 0x52),
    ("NumLock", 0x53), ("IntlBackslash", 0x64), ("Ctrl", 0xe0), ("Shift", 0xe1), ("Alt", 0xe2), ("Win", 0xe3),
];

struct NumpadKey {
    name: &'static str,
    label: &'static str,
    usage: u8,
    scan: u16,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    vk: Option<i32>,
}

const fn numpad(name: &'static str, label: &'static str, usage: u8, scan: u16, vk: Option<i32>) -> NumpadKey {
    NumpadKey { name, label, usage, scan, vk }
}

const NUMPAD: [NumpadKey; 16] = [
    numpad("NumpadDivide", "Numpad /", 0x54, 0xe035, Some(0x6f)),
    numpad("NumpadMultiply", "Numpad *", 0x55, 0x37, Some(0x6a)),
    numpad("NumpadSubtract", "Numpad -", 0x56, 0x4a, Some(0x6d)),
    numpad("NumpadAdd", "Numpad +", 0x57, 0x4e, Some(0x6b)),
    numpad("NumpadEnter", "Numpad Enter", 0x58, 0xe01c, None),
    numpad("Numpad1", "Numpad 1", 0x59, 0x4f, Some(0x61)),
    numpad("Numpad2", "Numpad 2", 0x5a, 0x50, Some(0x62)),
    numpad("Numpad3", "Numpad 3", 0x5b, 0x51, Some(0x63)),
    numpad("Numpad4", "Numpad 4", 0x5c, 0x4b, Some(0x64)),
    numpad("Numpad5", "Numpad 5", 0x5d, 0x4c, Some(0x65)),
    numpad("Numpad6", "Numpad 6", 0x5e, 0x4d, Some(0x66)),
    numpad("Numpad7", "Numpad 7", 0x5f, 0x47, Some(0x67)),
    numpad("Numpad8", "Numpad 8", 0x60, 0x48, Some(0x68)),
    numpad("Numpad9", "Numpad 9", 0x61, 0x49, Some(0x69)),
    numpad("Numpad0", "Numpad 0", 0x62, 0x52, Some(0x60)),
    numpad("NumpadDecimal", "Numpad .", 0x63, 0x53, Some(0x6e)),
];

fn numpad_named(name: &str) -> Option<&'static NumpadKey> {
    NUMPAD.iter().find(|key| key.name == name)
}

pub fn numpad_scan(usage: u8) -> Option<u16> {
    NUMPAD.iter().find(|key| key.usage == usage).map(|key| key.scan)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn typed_on_numpad(typed: &str, held: impl Fn(i32) -> bool) -> Option<&'static str> {
    let mut chars = typed.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    let fits = |key: &NumpadKey| key.label.ends_with(c) || key.name == "NumpadDecimal" && !c.is_alphanumeric() && !"/*-+".contains(c);
    NUMPAD.iter().find(|key| fits(key) && key.vk.is_some_and(&held)).map(|key| key.name)
}

#[cfg(target_os = "windows")]
pub fn numpad_key(typed: &str) -> Option<&'static str> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
    typed_on_numpad(typed, |vk| unsafe { GetKeyState(vk) } < 0)
}

#[cfg(not(target_os = "windows"))]
pub fn numpad_key(typed: &str) -> Option<&'static str> {
    Some(match typed {
        "divide" => "NumpadDivide",
        "multiply" => "NumpadMultiply",
        "subtract" => "NumpadSubtract",
        "add" => "NumpadAdd",
        "decimal" | "separator" => "NumpadDecimal",
        _ => return None,
    })
}

const SYMBOLS: &[(char, &str)] = &[
    ('-', "Minus"), ('=', "Equal"), ('[', "BracketLeft"), (']', "BracketRight"), ('\\', "Backslash"),
    (';', "Semicolon"), ('\'', "Quote"), ('`', "Backquote"), (',', "Comma"), ('.', "Period"), ('/', "Slash"),
];

pub fn symbol_name(key: &str) -> Option<&'static str> {
    SYMBOLS.iter().find(|(symbol, _)| key.chars().eq([*symbol])).map(|(_, name)| *name)
}

pub fn usage_of(name: &str) -> Option<u8> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 {
        return match bytes[0] {
            c @ b'A'..=b'Z' => Some(0x04 + c - b'A'),
            c @ b'1'..=b'9' => Some(0x1e + c - b'1'),
            b'0' => Some(0x27),
            _ => None,
        };
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return match n {
            1..=12 => Some(0x3a + n - 1),
            13..=24 => Some(0x68 + n - 13),
            _ => None,
        };
    }
    let named = NAMED.iter().find(|(n, _)| *n == name).map(|(_, usage)| *usage);
    named.or_else(|| numpad_named(name).map(|key| key.usage))
}

pub fn name_of(usage: u8) -> Option<String> {
    match usage {
        0x04..=0x1d => Some(char::from(b'A' + usage - 0x04).to_string()),
        0x1e..=0x26 => Some(char::from(b'1' + usage - 0x1e).to_string()),
        0x27 => Some("0".to_string()),
        _ => {
            let named = NAMED.iter().find(|(_, u)| *u == usage).map(|(n, _)| *n);
            named.or_else(|| NUMPAD.iter().find(|key| key.usage == usage).map(|key| key.name)).map(str::to_string)
        }
    }
}

pub fn scan_code(usage: u8) -> Option<u16> {
    matches!(usage, 0x04..=0x38 | 0x64).then(|| linux_key(usage)).flatten()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn usage_of_scan(scan: u32) -> Option<u8> {
    (0x04..=0x38).chain([0x64]).find(|usage| scan_code(*usage).map(u32::from) == Some(scan))
}

#[cfg(target_os = "windows")]
fn usage_of_vk(vk: u16) -> Option<u8> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW};
    usage_of_scan(unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, GetKeyboardLayout(0)) })
}

#[cfg(target_os = "windows")]
fn layout_char(usage: u8) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW};
    let scan = scan_code(usage)?;
    let layout = unsafe { GetKeyboardLayout(0) };
    let vk = unsafe { MapVirtualKeyExW(u32::from(scan), MAPVK_VSC_TO_VK_EX, layout) };
    let code = unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, layout) } & 0xffff;
    char::from_u32(code).filter(|c| !c.is_control() && !c.is_whitespace())
}

fn capital(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(up), None) if up.to_lowercase().eq([c]) => up,
        _ => c,
    }
}

#[cfg(target_os = "windows")]
pub fn layout_key(key: &str) -> Option<(String, u8)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, VkKeyScanExW};
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    let plain = (0x04..=0x38).chain([0x64]).find(|usage| layout_char(*usage) == Some(c));
    let letter = || c.is_ascii_alphabetic().then(|| usage_of_vk(c.to_ascii_uppercase() as u16)).flatten();
    if let Some(usage) = plain.or_else(letter) {
        return Some((name_of(usage)?, 0));
    }
    let unit = u16::try_from(u32::from(c)).ok()?;
    let found = unsafe { VkKeyScanExW(unit, GetKeyboardLayout(0)) };
    if found == -1 {
        return None;
    }
    let [vk, state] = (found as u16).to_le_bytes();
    Some((name_of(usage_of_vk(u16::from(vk))?)?, state & 0x07))
}

#[cfg(not(target_os = "windows"))]
pub fn layout_key(_key: &str) -> Option<(String, u8)> {
    None
}

#[cfg(target_os = "windows")]
fn local_label(name: &str) -> String {
    usage_of(name).and_then(layout_char).map_or_else(|| name.to_string(), |c| capital(c).to_string())
}

#[cfg(not(target_os = "windows"))]
fn local_label(name: &str) -> String {
    name.to_string()
}

pub fn layout_label(name: &str) -> String {
    numpad_named(name).map_or_else(|| local_label(name), |key| key.label.to_string())
}

#[cfg(target_os = "windows")]
pub fn typing_key(name: &str) -> String {
    let typed = || {
        let (symbol, _) = SYMBOLS.iter().find(|(_, n)| *n == name)?;
        layout_key(&symbol.to_string()).filter(|(_, state)| *state == 0).map(|(key, _)| key)
    };
    let by_code = usage_of(name).and_then(virtual_key).and_then(usage_of_vk).and_then(name_of);
    by_code.or_else(typed).unwrap_or_else(|| name.to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn typing_key(name: &str) -> String {
    name.to_string()
}

pub fn each_key(keys: &str, name: fn(&str) -> String) -> String {
    keys.split('+').map(name).collect::<Vec<_>>().join("+")
}

pub fn shortcut_label(text: &str) -> String {
    each_key(text.trim_start_matches("Keyboard: "), layout_label)
}

const LINUX_KEYS: [u16; 116] = [0, 0, 0, 0, 30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 28, 1, 14, 15, 57, 12, 13, 26, 27, 43, 43, 39, 40, 41, 51, 52, 53, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88, 99, 70, 119, 110, 102, 104, 111, 107, 109, 106, 105, 108, 103, 69, 98, 55, 74, 78, 96, 79, 80, 81, 75, 76, 77, 71, 72, 73, 82, 83, 86, 127, 116, 117, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194];

pub fn linux_key(usage: u8) -> Option<u16> {
    let code = match usage {
        0xe0..=0xe7 => [29, 42, 56, 125, 97, 54, 100, 126][usize::from(usage - 0xe0)],
        _ => *LINUX_KEYS.get(usize::from(usage))?,
    };
    (code != 0).then_some(code)
}

pub fn usage_of_linux_key(code: u16) -> Option<u8> {
    (183..=194).contains(&code).then(|| 0x68 + (code - 183) as u8)
}

pub fn mac_key(usage: u8) -> Option<u16> {
    Some(match usage {
        0x04 => 0x00,
        0x05 => 0x0b,
        0x06 => 0x08,
        0x07 => 0x02,
        0x08 => 0x0e,
        0x09 => 0x03,
        0x0a => 0x05,
        0x0b => 0x04,
        0x0c => 0x22,
        0x0d => 0x26,
        0x0e => 0x28,
        0x0f => 0x25,
        0x10 => 0x2e,
        0x11 => 0x2d,
        0x12 => 0x1f,
        0x13 => 0x23,
        0x14 => 0x0c,
        0x15 => 0x0f,
        0x16 => 0x01,
        0x17 => 0x11,
        0x18 => 0x20,
        0x19 => 0x09,
        0x1a => 0x0d,
        0x1b => 0x07,
        0x1c => 0x10,
        0x1d => 0x06,
        0x1e => 0x12,
        0x1f => 0x13,
        0x20 => 0x14,
        0x21 => 0x15,
        0x22 => 0x17,
        0x23 => 0x16,
        0x24 => 0x1a,
        0x25 => 0x1c,
        0x26 => 0x19,
        0x27 => 0x1d,
        0x28 => 0x24,
        0x29 => 0x35,
        0x2a => 0x33,
        0x2b => 0x30,
        0x2c => 0x31,
        0x2d => 0x1b,
        0x2e => 0x18,
        0x2f => 0x21,
        0x30 => 0x1e,
        0x31 => 0x2a,
        0x32 => 0x2a,
        0x33 => 0x29,
        0x34 => 0x27,
        0x35 => 0x32,
        0x36 => 0x2b,
        0x37 => 0x2f,
        0x38 => 0x2c,
        0x39 => 0x39,
        0x3a => 0x7a,
        0x3b => 0x78,
        0x3c => 0x63,
        0x3d => 0x76,
        0x3e => 0x60,
        0x3f => 0x61,
        0x40 => 0x62,
        0x41 => 0x64,
        0x42 => 0x65,
        0x43 => 0x6d,
        0x44 => 0x67,
        0x45 => 0x6f,
        0x49 => 0x72,
        0x4a => 0x73,
        0x4b => 0x74,
        0x4c => 0x75,
        0x4d => 0x77,
        0x4e => 0x79,
        0x4f => 0x7c,
        0x50 => 0x7b,
        0x51 => 0x7d,
        0x52 => 0x7e,
        0x53 => 0x47,
        0x54 => 0x4b,
        0x55 => 0x43,
        0x56 => 0x4e,
        0x57 => 0x45,
        0x58 => 0x4c,
        0x59 => 0x53,
        0x5a => 0x54,
        0x5b => 0x55,
        0x5c => 0x56,
        0x5d => 0x57,
        0x5e => 0x58,
        0x5f => 0x59,
        0x60 => 0x5b,
        0x61 => 0x5c,
        0x62 => 0x52,
        0x63 => 0x41,
        0x68 => 0x69,
        0x69 => 0x6b,
        0x6a => 0x71,
        0x6b => 0x6a,
        0x6c => 0x40,
        0x6d => 0x4f,
        0x6e => 0x50,
        0x6f => 0x5a,
        0xe0 => 0x3b,
        0xe1 => 0x38,
        0xe2 => 0x3a,
        0xe3 => 0x37,
        0xe4 => 0x3e,
        0xe5 => 0x3c,
        0xe6 => 0x3d,
        0xe7 => 0x36,
        _ => return None,
    })
}

pub fn usage_of_mac_key(code: u16) -> Option<u8> {
    (0x68..=0x6fu8).find(|usage| mac_key(*usage) == Some(code))
}

pub fn can_press(usage: u8) -> bool {
    if cfg!(target_os = "macos") {
        mac_key(usage).is_some()
    } else if cfg!(target_os = "linux") {
        linux_key(usage).is_some()
    } else {
        scan_code(usage).or_else(|| numpad_scan(usage)).or_else(|| virtual_key(usage)).is_some()
    }
}

pub fn media_key(usage: u8) -> Option<u16> {
    let (vk, linux) = match usage {
        0xe2 => (0xad, 113),
        0xe9 => (0xaf, 115),
        0xea => (0xae, 114),
        0xcd => (0xb3, 164),
        0xb5 => (0xb0, 163),
        0xb6 => (0xb1, 165),
        0xb7 => (0xb2, 166),
        _ => return None,
    };
    if cfg!(target_os = "macos") {
        None
    } else {
        Some(if cfg!(target_os = "linux") { linux } else { vk })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_function_keys_map_like_bridge() {
        assert_eq!(virtual_key(0x04), Some(0x41));
        assert_eq!(virtual_key(0x1d), Some(0x5a));
        assert_eq!(virtual_key(0x27), Some(0x30));
        assert_eq!(virtual_key(0x3a), Some(0x70));
        assert_eq!(virtual_key(0x73), Some(0x87));
        assert_eq!(virtual_key(0x52), Some(0x26));
        assert_eq!(virtual_key(0x32), None);
    }

    #[test]
    fn printable_keys_have_their_physical_scan_codes() {
        assert_eq!(scan_code(0x04), Some(0x1e));
        assert_eq!(scan_code(0x1c), Some(0x15));
        assert_eq!(scan_code(0x2d), Some(0x0c));
        assert_eq!(scan_code(0x38), Some(0x35));
        assert_eq!(scan_code(0x64), Some(0x56));
        assert_eq!(scan_code(0x4f), None);
        assert_eq!(usage_of_scan(0x2b), Some(0x31));
        assert_eq!(usage_of_scan(0x56), Some(0x64));
        for usage in (0x04..=0x38).chain([0x64]).filter(|u| *u != 0x32) {
            let name = name_of(usage).unwrap();
            assert_eq!(usage_of(&name), Some(usage), "{name}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_german_layout_names_and_picks_its_own_keys() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ActivateKeyboardLayout, GetKeyboardLayout, KLF_NOTELLSHELL, LoadKeyboardLayoutW, UnloadKeyboardLayout};
        let before = unsafe { GetKeyboardLayout(0) };
        let loaded = (before as usize >> 16 & 0xffff != 0x0407).then(|| {
            let id: Vec<u16> = "00000407\0".encode_utf16().collect();
            let german = unsafe { LoadKeyboardLayoutW(id.as_ptr(), KLF_NOTELLSHELL) };
            unsafe { ActivateKeyboardLayout(german, 0) };
            german
        });
        let labels = ["Y", "Z", "Minus", "Slash", "BracketLeft", "Equal", "IntlBackslash", "Enter", "ArrowLeft", "Ctrl"].map(layout_label);
        let picked = ["Z", "Y", "C", "Equal", "Minus", "0", "Tab", "Escape", "F5", "ArrowLeft", "Shift"].map(typing_key);
        let shown = shortcut_label("Keyboard: Ctrl+Shift+Y");
        let pressed = ["z", "ö", "Ö", "ß", "?", "<", ">", "1", "@"].map(|key| layout_key(key).unwrap());
        if let Some(german) = loaded {
            unsafe {
                ActivateKeyboardLayout(before, 0);
                UnloadKeyboardLayout(german);
            }
        }
        assert_eq!(labels, ["Z", "Y", "ß", "-", "Ü", "´", "<", "Enter", "ArrowLeft", "Ctrl"]);
        assert_eq!(picked, ["Y", "Z", "C", "BracketRight", "Slash", "0", "Tab", "Escape", "F5", "ArrowLeft", "Shift"]);
        assert_eq!(shown, "Ctrl+Shift+Z");
        let key = |name: &str, state: u8| (name.to_string(), state);
        assert_eq!(pressed, [
            key("Y", 0), key("Semicolon", 0), key("Semicolon", 1), key("Minus", 0), key("Minus", 1),
            key("IntlBackslash", 0), key("IntlBackslash", 1), key("1", 0), key("Q", 6),
        ]);
    }

    #[test]
    fn capitals_stay_one_letter_and_belong_to_the_same_key() {
        assert_eq!(['a', 'ü', 'ß', 'ı', 'µ', '-'].map(capital), ['A', 'Ü', 'ß', 'ı', 'µ', '-']);
    }

    #[test]
    fn numpad_keys_keep_their_own_names_labels_and_codes() {
        for usage in 0x54..=0x63u8 {
            let name = name_of(usage).unwrap();
            assert_eq!(usage_of(&name), Some(usage), "{name}");
            assert_eq!(typing_key(&name), name);
            assert!(layout_label(&name).starts_with("Numpad "), "{name}");
            assert!(can_press(usage), "{name}");
            assert_eq!((scan_code(usage), virtual_key(usage)), (None, None), "{name}");
            assert!(linux_key(usage).is_some() && mac_key(usage).is_some(), "{name}");
        }
        assert_eq!([0x54, 0x58, 0x59, 0x62, 0x63].map(numpad_scan), [Some(0xe035), Some(0xe01c), Some(0x4f), Some(0x52), Some(0x53)]);
        assert_eq!([0x54, 0x58, 0x59, 0x62, 0x63].map(linux_key), [Some(98), Some(96), Some(79), Some(82), Some(83)]);
        assert_eq!(numpad_scan(0x1e), None);
        assert_eq!(shortcut_label("Keyboard: Ctrl+NumpadAdd"), "Ctrl+Numpad +");
        assert_eq!(shortcut_label("Keyboard: Numpad1"), "Numpad 1");
    }

    #[test]
    fn a_typed_character_counts_as_numpad_only_while_its_numpad_key_is_down() {
        let down = |vk: i32| move |asked: i32| asked == vk;
        assert_eq!(typed_on_numpad("1", down(0x61)), Some("Numpad1"));
        assert_eq!(typed_on_numpad("1", down(0x31)), None);
        assert_eq!(typed_on_numpad("a", down(0x61)), None);
        assert_eq!(typed_on_numpad("2", down(0x61)), None);
        assert_eq!(typed_on_numpad("+", down(0x6b)), Some("NumpadAdd"));
        assert_eq!(typed_on_numpad(",", down(0x6e)), Some("NumpadDecimal"));
        assert_eq!(typed_on_numpad(".", down(0x6e)), Some("NumpadDecimal"));
        assert_eq!(typed_on_numpad("-", down(0x6e)), None);
        assert_eq!(typed_on_numpad("enter", |_| true), None);
        assert_eq!(typed_on_numpad("r", |_| true), None);
    }

    #[test]
    fn a_shortcut_label_keeps_what_is_not_a_key() {
        assert_eq!(shortcut_label("Left click"), "Left click");
        assert_eq!(shortcut_label("Keyboard: Ctrl+Numpad +"), "Ctrl+Numpad +");
    }

    #[test]
    fn left_modifiers_map_to_their_generic_keys_and_right_ones_to_their_own() {
        assert_eq!(virtual_key(0xe0), Some(0x11));
        assert_eq!(virtual_key(0xe1), Some(0x10));
        assert_eq!(virtual_key(0xe2), Some(0x12));
        assert_eq!(virtual_key(0xe3), Some(0x5b));
        assert_eq!(virtual_key(0xe4), Some(0xa3));
        assert_eq!(virtual_key(0xe5), Some(0xa1));
        assert_eq!(virtual_key(0xe6), Some(0xa5));
        assert_eq!(virtual_key(0xe7), Some(0x5c));
    }

    #[test]
    fn names_match_the_editor_key_names() {
        assert_eq!(usage_of("A"), Some(0x04));
        assert_eq!(usage_of("Z"), Some(0x1d));
        assert_eq!(usage_of("1"), Some(0x1e));
        assert_eq!(usage_of("0"), Some(0x27));
        assert_eq!(usage_of("F1"), Some(0x3a));
        assert_eq!(usage_of("F12"), Some(0x45));
        assert_eq!(usage_of("F13"), Some(0x68));
        assert_eq!(usage_of("F24"), Some(0x73));
        assert_eq!(usage_of("Space"), Some(0x2c));
        assert_eq!(usage_of("NumLock"), Some(0x53));
        assert_eq!(usage_of("Ctrl"), Some(0xe0));
        assert_eq!(usage_of("Win"), Some(0xe3));
        assert_eq!(usage_of("F25"), None);
        assert_eq!(usage_of("Mouse Left"), None);
    }

    #[test]
    fn linux_key_codes_follow_the_kernel_table() {
        assert_eq!(linux_key(0x04), Some(30));
        assert_eq!(linux_key(0x1d), Some(44));
        assert_eq!(linux_key(0x27), Some(11));
        assert_eq!(linux_key(0x28), Some(28));
        assert_eq!(linux_key(0x48), Some(119));
        assert_eq!(linux_key(0x68), Some(183));
        assert_eq!(linux_key(0x73), Some(194));
        assert_eq!(linux_key(0xe0), Some(29));
        assert_eq!(linux_key(0xe7), Some(126));
        assert_eq!(linux_key(0x00), None);
        assert_eq!(linux_key(0x9a), None);
        for usage in 0x68..=0x73u8 {
            assert_eq!(linux_key(usage).and_then(usage_of_linux_key), Some(usage));
        }
    }

    #[test]
    fn mac_key_codes_cover_letters_digits_and_f13_to_f20() {
        assert_eq!(mac_key(0x04), Some(0x00));
        assert_eq!(mac_key(0x1d), Some(0x06));
        assert_eq!(mac_key(0x1e), Some(0x12));
        assert_eq!(mac_key(0x27), Some(0x1d));
        assert_eq!(mac_key(0x28), Some(0x24));
        assert_eq!(mac_key(0x3a), Some(0x7a));
        assert_eq!(mac_key(0x52), Some(0x7e));
        assert_eq!(mac_key(0x68), Some(0x69));
        assert_eq!(mac_key(0x6f), Some(0x5a));
        assert_eq!(mac_key(0x70), None);
        assert_eq!(mac_key(0xe3), Some(0x37));
        assert_eq!(mac_key(0xe6), Some(0x3d));
        for usage in 0x68..=0x6fu8 {
            assert_eq!(mac_key(usage).and_then(usage_of_mac_key), Some(usage));
        }
    }
}
