use super::inject::{KeyEvent, BACK, FORWARD};
use super::keymap::{mac_key, usage_of_mac_key};
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, OnceLock};

type EventRef = *mut c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}
type TapCallback = extern "C" fn(*mut c_void, u32, EventRef, *mut c_void) -> EventRef;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, keycode: u16, down: bool) -> EventRef;
    fn CGEventCreate(source: *const c_void) -> EventRef;
    fn CGEventGetLocation(event: EventRef) -> Point;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, position: Point, button: u32) -> EventRef;
    fn CGEventSetIntegerValueField(event: EventRef, field: u32, value: i64);
    fn CGEventSetFlags(event: EventRef, flags: u64);
    fn CGEventPost(tap: u32, event: EventRef);
    fn CGEventGetIntegerValueField(event: EventRef, field: u32) -> i64;
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, callback: TapCallback, user: *mut c_void) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    static kCFRunLoopCommonModes: *const c_void;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

const HID_TAP: u32 = 0;
const SESSION_TAP: u32 = 1;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const OTHER_MOUSE_DOWN: u32 = 25;
const OTHER_MOUSE_UP: u32 = 26;
const CENTER_BUTTON: u32 = 2;
const BUTTON_FIELD: u32 = 3;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xffff_fffe;
const TAP_DISABLED_BY_INPUT: u32 = 0xffff_ffff;
const KEYCODE_FIELD: u32 = 9;
const SOURCE_PID_FIELD: u32 = 41;

static HELD: Mutex<u64> = Mutex::new(0);
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static ON_KEY: OnceLock<fn(u8, bool) -> bool> = OnceLock::new();

fn modifier_flag(usage: u8) -> u64 {
    match usage {
        0xe0 | 0xe4 => 0x0004_0000,
        0xe1 | 0xe5 => 0x0002_0000,
        0xe2 | 0xe6 => 0x0008_0000,
        0xe3 | 0xe7 => 0x0010_0000,
        _ => 0,
    }
}

fn click_side(button: i64, down: bool) {
    unsafe {
        let here = CGEventCreate(std::ptr::null());
        if here.is_null() {
            return;
        }
        let position = CGEventGetLocation(here);
        CFRelease(here);
        let kind = if down { OTHER_MOUSE_DOWN } else { OTHER_MOUSE_UP };
        let click = CGEventCreateMouseEvent(std::ptr::null(), kind, position, CENTER_BUTTON);
        if click.is_null() {
            return;
        }
        CGEventSetIntegerValueField(click, BUTTON_FIELD, button);
        CGEventPost(HID_TAP, click);
        CFRelease(click);
    }
}

/// Presses or releases a media key. macOS has no key code for these: they are
/// `NX_SYSDEFINED` events - the ones a keyboard's media keys produce -
/// carrying an IOKit `NX_KEYTYPE_*` id.
fn post_media(usage: u8, down: bool) {
    let key: isize = match usage {
        0xe2 => 7,  // mute
        0xe9 => 0,  // volume up
        0xea => 1,  // volume down
        0xcd => 16, // play/pause
        0xb5 => 17, // next track
        0xb6 => 18, // previous track
        _ => return,
    };
    use cocoa::base::nil;
    use objc::{class, msg_send, sel, sel_impl};
    // The flags field carries the key state: 0xa down, 0xb up.
    let flags: isize = if down { 0xa00 } else { 0xb00 };
    unsafe {
        let event: *mut objc::runtime::Object = msg_send![class!(NSEvent),
            otherEventWithType: 14_usize
            location: cocoa::foundation::NSPoint::new(0., 0.)
            modifierFlags: flags as usize
            timestamp: 0.0f64
            windowNumber: 0_isize
            context: nil
            subtype: 8_i16
            data1: (key << 16) | flags
            data2: -1_isize];
        if event.is_null() {
            return;
        }
        // Borrowed, not owned: no CFRelease.
        let cg_event: *mut objc::runtime::Object = msg_send![event, CGEvent];
        if !cg_event.is_null() {
            CGEventPost(HID_TAP, cg_event as *mut c_void);
        }
    }
}

pub fn send(event: KeyEvent) {
    match event.usage {
        BACK => return click_side(3, event.down),
        FORWARD => return click_side(4, event.down),
        _ => {}
    }
    if event.usage & super::inject::MEDIA == super::inject::MEDIA {
        if let Ok(usage) = u8::try_from(event.usage - super::inject::MEDIA) {
            post_media(usage, event.down);
        }
        return;
    }
    let Some((usage, code)) = u8::try_from(event.usage).ok().and_then(|usage| Some((usage, mac_key(usage)?))) else {
        crate::logging::log(&format!("[macros] key 0x{:02x} cannot be pressed on macOS", event.usage));
        return;
    };
    let flags = {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let flag = modifier_flag(usage);
        if event.down {
            *held |= flag;
        } else {
            *held &= !flag;
        }
        *held
    };
    unsafe {
        let key = CGEventCreateKeyboardEvent(std::ptr::null(), code, event.down);
        if key.is_null() {
            return;
        }
        CGEventSetFlags(key, flags);
        CGEventPost(HID_TAP, key);
        CFRelease(key);
    }
}

pub fn blocked() -> bool {
    !unsafe { AXIsProcessTrusted() }
}

pub fn ask() {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let options = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
        );
        AXIsProcessTrustedWithOptions(options);
        if !options.is_null() {
            CFRelease(options);
        }
    }
}

extern "C" fn on_event(_proxy: *mut c_void, kind: u32, event: EventRef, _user: *mut c_void) -> EventRef {
    if kind == TAP_DISABLED_BY_TIMEOUT || kind == TAP_DISABLED_BY_INPUT {
        let tap = TAP.load(Ordering::Relaxed);
        if !tap.is_null() {
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }
    if kind != KEY_DOWN && kind != KEY_UP {
        return event;
    }
    let ours = unsafe { CGEventGetIntegerValueField(event, SOURCE_PID_FIELD) } == i64::from(std::process::id());
    let code = unsafe { CGEventGetIntegerValueField(event, KEYCODE_FIELD) };
    let usage = u16::try_from(code).ok().and_then(usage_of_mac_key);
    match (ours, usage, ON_KEY.get()) {
        (false, Some(usage), Some(on_key)) if on_key(usage, kind == KEY_DOWN) => std::ptr::null_mut(),
        _ => event,
    }
}

pub fn watch(on_key: fn(u8, bool) -> bool) {
    if ON_KEY.set(on_key).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let mask = (1u64 << KEY_DOWN) | (1u64 << KEY_UP);
        let tap = CGEventTapCreate(SESSION_TAP, 0, 0, mask, on_event, std::ptr::null_mut());
        if tap.is_null() {
            crate::logging::log("[macros] could not watch the toggle keys; allow OpenMouse under Accessibility");
            return;
        }
        TAP.store(tap, Ordering::Relaxed);
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        CFRunLoopRun();
    });
}
