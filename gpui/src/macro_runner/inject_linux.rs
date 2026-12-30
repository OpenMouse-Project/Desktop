use super::inject::{media_key, KeyEvent, BACK, FORWARD};
use super::keymap::{linux_key, usage_of_linux_key};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const KEY_F13: usize = 183;
const BTN_LEFT: libc::c_ulong = 0x110;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;
const LOGITECH: u16 = 0x046d;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const EVIOCGID: libc::c_ulong = 0x8008_4502;
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;
const EVIOCSMASK: libc::c_ulong = 0x4010_4593;

#[repr(C)]
#[derive(Default)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputMask {
    kind: u32,
    size: u32,
    codes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Access {
    Grab,
    Listen,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

static KEYBOARD: Mutex<Option<File>> = Mutex::new(None);
static MOUSE: Mutex<Option<File>> = Mutex::new(None);
static WARNED: AtomicBool = AtomicBool::new(false);

fn ioctl(file: &File, request: libc::c_ulong, arg: libc::c_ulong) -> std::io::Result<()> {
    if unsafe { libc::ioctl(file.as_raw_fd(), request as _, arg) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn eviocgbit(kind: u16, len: usize) -> libc::c_ulong {
    0x8000_0000 | ((len as libc::c_ulong) << 16) | (0x45 << 8) | (0x20 + libc::c_ulong::from(kind))
}

fn create_keyboard() -> std::io::Result<File> {
    create(b"OpenMouse macro keyboard", (1..0x100).chain(0x160..0x300), &[])
}

fn create_mouse() -> std::io::Result<File> {
    create(b"OpenMouse macro mouse", [BTN_LEFT, BTN_SIDE.into(), BTN_EXTRA.into()], &[0, 1])
}

fn create(text: &[u8], keys: impl IntoIterator<Item = libc::c_ulong>, axes: &[libc::c_ulong]) -> std::io::Result<File> {
    let file = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open("/dev/uinput")?;
    ioctl(&file, UI_SET_EVBIT, libc::c_ulong::from(EV_KEY))?;
    for code in keys {
        ioctl(&file, UI_SET_KEYBIT, code)?;
    }
    if !axes.is_empty() {
        ioctl(&file, UI_SET_EVBIT, libc::c_ulong::from(EV_REL))?;
    }
    for axis in axes {
        ioctl(&file, UI_SET_RELBIT, *axis)?;
    }
    let mut name = [0u8; 80];
    name[..text.len()].copy_from_slice(text);
    let setup = UinputSetup { id: InputId { bustype: 0x06, ..Default::default() }, name, ff_effects_max: 0 };
    ioctl(&file, UI_DEV_SETUP, &setup as *const UinputSetup as libc::c_ulong)?;
    ioctl(&file, UI_DEV_CREATE, 0)?;
    std::thread::sleep(Duration::from_millis(300));
    Ok(file)
}

fn write_events(device: &Mutex<Option<File>>, create: fn() -> std::io::Result<File>, events: &[(u16, u16, i32)]) {
    let mut device = device.lock().unwrap_or_else(|e| e.into_inner());
    if device.is_none() {
        match create() {
            Ok(file) => *device = Some(file),
            Err(error) => {
                if !WARNED.swap(true, Ordering::Relaxed) {
                    crate::logging::log(&format!("[macros] could not create the virtual keyboard or mouse: {error}"));
                }
                return;
            }
        }
    }
    let Some(file) = device.as_mut() else { return };
    for &(kind, code, value) in events {
        let event = InputEvent { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, kind, code, value };
        let bytes = unsafe {
            std::slice::from_raw_parts(&event as *const InputEvent as *const u8, std::mem::size_of::<InputEvent>())
        };
        if file.write_all(bytes).is_err() {
            *device = None;
            return;
        }
    }
}

pub fn send(event: KeyEvent) {
    let press = |code| [(EV_KEY, code, i32::from(event.down)), (EV_SYN, 0, 0)];
    match event.usage {
        BACK => return write_events(&MOUSE, create_mouse, &press(BTN_SIDE)),
        FORWARD => return write_events(&MOUSE, create_mouse, &press(BTN_EXTRA)),
        _ => {}
    }
    let Some(code) = media_key(event.usage).or_else(|| linux_key(u8::try_from(event.usage).ok()?)) else {
        crate::logging::log(&format!("[macros] key 0x{:02x} cannot be pressed", event.usage));
        return;
    };
    write_events(&KEYBOARD, create_keyboard, &press(code));
}

pub fn blocked() -> bool {
    OpenOptions::new().write(true).open("/dev/uinput").is_err()
}

fn has_bit(bits: &[u8], bit: usize) -> bool {
    bits.get(bit / 8).is_some_and(|byte| byte & (1 << (bit % 8)) != 0)
}

fn access_for(vendor: u16, types: &[u8], keys: &[u8]) -> Option<Access> {
    let moves = has_bit(types, usize::from(EV_REL));
    (vendor == LOGITECH && has_bit(keys, KEY_F13)).then_some(if moves { Access::Listen } else { Access::Grab })
}

fn trigger_access(file: &File) -> Option<Access> {
    let mut id = InputId::default();
    ioctl(file, EVIOCGID, &mut id as *mut InputId as libc::c_ulong).ok()?;
    let mut types = [0u8; 4];
    let mut keys = [0u8; 96];
    ioctl(file, eviocgbit(0, types.len()), types.as_mut_ptr() as libc::c_ulong).ok()?;
    ioctl(file, eviocgbit(EV_KEY, keys.len()), keys.as_mut_ptr() as libc::c_ulong).ok()?;
    access_for(id.vendor, &types, &keys)
}

fn bits(set: impl IntoIterator<Item = u16>) -> [u8; 96] {
    let mut bits = [0u8; 96];
    for bit in set {
        bits[usize::from(bit / 8)] |= 1 << (bit % 8);
    }
    bits
}

fn hear_only(file: &File, kind: u16, codes: &[u8]) -> std::io::Result<()> {
    let mask = InputMask { kind: kind.into(), size: codes.len() as u32, codes: codes.as_ptr() as u64 };
    ioctl(file, EVIOCSMASK, &mask as *const InputMask as libc::c_ulong)
}

fn prepare(file: &File, access: Access) -> std::io::Result<()> {
    match access {
        Access::Grab => ioctl(file, EVIOCGRAB, 1),
        Access::Listen => {
            let spare = bits((0..768).filter(|code| usage_of_linux_key(*code).is_some()));
            let quiet = hear_only(file, EV_KEY, &spare).and_then(|()| hear_only(file, EV_SYN, &bits([EV_KEY])));
            if let Err(error) = quiet {
                crate::logging::log(&format!("[macros] could not leave out the mouse's movement: {error}"));
            }
            Ok(())
        }
    }
}

fn forwarded(events: impl IntoIterator<Item = InputEvent>, access: Access, on_key: impl Fn(u8, bool) -> bool) -> Vec<(u16, u16, i32)> {
    let mut forward = Vec::new();
    for event in events {
        let trigger = (event.kind == EV_KEY).then(|| usage_of_linux_key(event.code)).flatten();
        if let Some(usage) = trigger {
            if event.value == 2 || on_key(usage, event.value == 1) {
                continue;
            }
        }
        if access == Access::Grab && (event.kind == EV_KEY || event.kind == EV_SYN) {
            forward.push((event.kind, event.code, event.value));
        }
    }
    forward
}

fn read_keys(mut file: File, access: Access, on_key: fn(u8, bool) -> bool) {
    let size = std::mem::size_of::<InputEvent>();
    let mut buffer = vec![0u8; size * 64];
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let events = buffer[..read].chunks_exact(size).map(|chunk| unsafe { std::ptr::read_unaligned(chunk.as_ptr() as *const InputEvent) });
        let forward = forwarded(events, access, on_key);
        if forward.iter().any(|(kind, _, _)| *kind == EV_KEY) {
            write_events(&KEYBOARD, create_keyboard, &forward);
        }
    }
}

pub fn watch(on_key: fn(u8, bool) -> bool) {
    std::thread::spawn(move || {
        let watched: std::sync::Arc<Mutex<BTreeSet<PathBuf>>> = Default::default();
        loop {
            let nodes = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.path());
            for path in nodes.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))) {
                if watched.lock().unwrap_or_else(|e| e.into_inner()).contains(&path) {
                    continue;
                }
                let Ok(file) = File::open(&path) else { continue };
                let Some(access) = trigger_access(&file) else { continue };
                if prepare(&file, access).is_err() {
                    continue;
                }
                crate::logging::log(&format!("[macros] watching {} for spare keys", path.display()));
                watched.lock().unwrap_or_else(|e| e.into_inner()).insert(path.clone());
                let watched = watched.clone();
                std::thread::spawn(move || {
                    read_keys(file, access, on_key);
                    watched.lock().unwrap_or_else(|e| e.into_inner()).remove(&path);
                });
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const G502_X_TYPES: [u8; 4] = 0x12001fu32.to_le_bytes();

    fn event(kind: u16, code: u16, value: i32) -> InputEvent {
        InputEvent { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, kind, code, value }
    }

    #[test]
    fn a_mouse_that_also_sends_its_keys_is_heard_without_taking_its_movement() {
        let f13 = bits([183]);
        assert_eq!(access_for(LOGITECH, &G502_X_TYPES, &f13), Some(Access::Listen));
        assert_eq!(access_for(LOGITECH, &bits([EV_SYN, EV_KEY]), &f13), Some(Access::Grab));
        assert_eq!(access_for(LOGITECH, &G502_X_TYPES, &bits([0x110])), None);
        assert_eq!(access_for(0x1532, &G502_X_TYPES, &f13), None);
    }

    #[test]
    fn only_a_grabbed_keyboard_has_its_other_keys_passed_on() {
        let events = || [event(EV_KEY, 184, 1), event(EV_KEY, 184, 2), event(EV_KEY, 30, 1), event(EV_REL, 0, 5), event(EV_SYN, 0, 0), event(EV_KEY, 184, 0)];
        for (access, passed) in [(Access::Grab, vec![(EV_KEY, 30, 1), (EV_SYN, 0, 0)]), (Access::Listen, vec![])] {
            let heard = std::cell::RefCell::new(Vec::new());
            let forward = forwarded(events(), access, |usage, down| {
                heard.borrow_mut().push((usage, down));
                true
            });
            assert_eq!(forward, passed);
            assert_eq!(heard.into_inner(), [(0x69, true), (0x69, false)]);
        }
        assert!(forwarded(events(), Access::Listen, |_, _| false).is_empty());
    }

    #[test]
    fn the_filter_has_the_size_and_bits_the_kernel_expects() {
        assert_eq!(std::mem::size_of::<InputMask>(), 16);
        let spare = bits((0..768).filter(|code| usage_of_linux_key(*code).is_some()));
        assert_eq!((0..768).filter(|bit| has_bit(&spare, *bit)).collect::<Vec<_>>(), (183..=194).collect::<Vec<_>>());
        assert_eq!(spare.len() % 8, 0);
    }
}
