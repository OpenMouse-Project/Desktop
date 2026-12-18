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

fn is_trigger_source(file: &File) -> bool {
    let mut id = InputId::default();
    if ioctl(file, EVIOCGID, &mut id as *mut InputId as libc::c_ulong).is_err() || id.vendor != LOGITECH {
        return false;
    }
    let mut types = [0u8; 4];
    let mut keys = [0u8; 96];
    ioctl(file, eviocgbit(0, types.len()), types.as_mut_ptr() as libc::c_ulong).is_ok()
        && ioctl(file, eviocgbit(EV_KEY, keys.len()), keys.as_mut_ptr() as libc::c_ulong).is_ok()
        && !has_bit(&types, usize::from(EV_REL))
        && has_bit(&keys, KEY_F13)
}

fn read_grabbed(mut file: File, on_key: fn(u8, bool) -> bool) {
    let size = std::mem::size_of::<InputEvent>();
    let mut buffer = vec![0u8; size * 64];
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let mut forward = Vec::new();
        for chunk in buffer[..read].chunks_exact(size) {
            let event = unsafe { std::ptr::read_unaligned(chunk.as_ptr() as *const InputEvent) };
            let trigger = (event.kind == EV_KEY).then(|| usage_of_linux_key(event.code)).flatten();
            if let Some(usage) = trigger {
                if event.value == 2 || on_key(usage, event.value == 1) {
                    continue;
                }
            }
            if event.kind == EV_KEY || event.kind == EV_SYN {
                forward.push((event.kind, event.code, event.value));
            }
        }
        if forward.iter().any(|(kind, _, _)| *kind == EV_KEY) {
            write_events(&KEYBOARD, create_keyboard, &forward);
        }
    }
}

pub fn watch(on_key: fn(u8, bool) -> bool) {
    std::thread::spawn(move || {
        let grabbed: std::sync::Arc<Mutex<BTreeSet<PathBuf>>> = Default::default();
        loop {
            let nodes = std::fs::read_dir("/dev/input").into_iter().flatten().flatten().map(|e| e.path());
            for path in nodes.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))) {
                if grabbed.lock().unwrap_or_else(|e| e.into_inner()).contains(&path) {
                    continue;
                }
                let Ok(file) = File::open(&path) else { continue };
                if !is_trigger_source(&file) || ioctl(&file, EVIOCGRAB, 1).is_err() {
                    continue;
                }
                crate::logging::log(&format!("[macros] watching {} for toggle keys", path.display()));
                grabbed.lock().unwrap_or_else(|e| e.into_inner()).insert(path.clone());
                let grabbed = grabbed.clone();
                std::thread::spawn(move || {
                    read_grabbed(file, on_key);
                    grabbed.lock().unwrap_or_else(|e| e.into_inner()).remove(&path);
                });
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}
