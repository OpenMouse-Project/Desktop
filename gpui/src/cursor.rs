//! Where the pointer is on screen, for the held-button ring.
//!
//! The coordinates are in the space the ring window is placed in: AppKit's
//! global screen space on macOS (bottom-left origin), top-left screen pixels
//! on Windows and X11. Wayland does not tell applications where the pointer
//! is, so there is no position - and no ring - there.

/// Whether this session can follow the pointer at all.
pub fn follows() -> bool {
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(windows)]
    {
        true
    }
    #[cfg(target_os = "linux")]
    {
        // X11 only: Wayland gives clients no global pointer position, and a
        // ring that cannot follow would sit in a corner doing nothing.
        std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_none() && x11::available()
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        false
    }
}

/// The pointer's position, if this platform lets us ask.
///
/// On macOS this is Quartz screen space (top-left origin, y down), like
/// Windows: `NSEvent.mouseLocation` looks convenient but goes stale in a
/// background app - it follows the mouse events AppKit delivers, and a
/// click-through overlay that never gets focus receives none. `CGEventCreate`
/// asks the window server directly.
#[cfg(target_os = "macos")]
pub fn position() -> Option<(f64, f64)> {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *mut c_void) -> Point;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }
    unsafe {
        let event = CGEventCreate(std::ptr::null());
        if event.is_null() {
            return None;
        }
        let point = CGEventGetLocation(event);
        CFRelease(event);
        Some((point.x, point.y))
    }
}

#[cfg(windows)]
pub fn position() -> Option<(f64, f64)> {
    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(point: *mut Point) -> i32;
    }
    let mut point = Point::default();
    // SAFETY: `point` is a valid, writable POINT for the duration of the call.
    (unsafe { GetCursorPos(&mut point) } != 0).then(|| (f64::from(point.x), f64::from(point.y)))
}

/// Bare Xlib, loaded on demand: linking libX11 would make the app fail to
/// start on a Wayland-only system, and the ring is a nicety there is no point
/// risking the whole app for.
#[cfg(target_os = "linux")]
mod x11 {
    use std::cell::RefCell;
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr};
    use std::sync::OnceLock;

    type Display = c_void;
    type Window = c_ulong;
    type Bool = c_int;

    struct Fns {
        open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
        query_pointer: unsafe extern "C" fn(
            *mut Display,
            Window,
            *mut Window,
            *mut Window,
            *mut c_int,
            *mut c_int,
            *mut c_int,
            *mut c_int,
            *mut c_uint,
        ) -> Bool,
        move_window: unsafe extern "C" fn(*mut Display, Window, c_int, c_int) -> c_int,
        map_raised: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        flush: unsafe extern "C" fn(*mut Display) -> c_int,
    }

    // SAFETY: the entries are plain function pointers into libX11, which is
    // thread-safe; the Display connection they are used with is per-thread.
    unsafe impl Send for Fns {}
    unsafe impl Sync for Fns {}

    fn fns() -> Option<&'static Fns> {
        static FNS: OnceLock<Option<Fns>> = OnceLock::new();
        FNS.get_or_init(|| {
            // SAFETY: dlopen/dlsym with NUL-terminated names; the handle is
            // never closed, so the addresses stay valid for the process.
            unsafe {
                let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW);
                if lib.is_null() {
                    return None;
                }
                let sym = |name: &CStr| {
                    let found = libc::dlsym(lib, name.as_ptr());
                    (!found.is_null()).then_some(found)
                };
                Some(Fns {
                    open_display: std::mem::transmute(sym(c"XOpenDisplay")?),
                    query_pointer: std::mem::transmute(sym(c"XQueryPointer")?),
                    move_window: std::mem::transmute(sym(c"XMoveWindow")?),
                    map_raised: std::mem::transmute(sym(c"XMapRaised")?),
                    flush: std::mem::transmute(sym(c"XFlush")?),
                })
            }
        })
        .as_ref()
    }

    thread_local! {
        static DISPLAY: RefCell<Option<*mut Display>> = const { RefCell::new(None) };
    }

    fn display() -> Option<*mut Display> {
        let fns = fns()?;
        DISPLAY.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                // SAFETY: NULL asks for the display named by $DISPLAY.
                let opened = unsafe { (fns.open_display)(std::ptr::null()) };
                if opened.is_null() {
                    return None;
                }
                *slot = Some(opened);
            }
            *slot
        })
    }

    pub fn available() -> bool {
        display().is_some()
    }

    /// The pointer's root coordinates, asked through a window of ours.
    pub fn pointer(window: Window) -> Option<(f64, f64)> {
        let fns = fns()?;
        let display = display()?;
        let (mut root, mut child) = (0, 0);
        let (mut root_x, mut root_y, mut win_x, mut win_y, mut mask) = (0, 0, 0, 0, 0);
        // SAFETY: a live display and window; all out-pointers are valid.
        let hit = unsafe {
            (fns.query_pointer)(
                display,
                window,
                &mut root,
                &mut child,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask,
            )
        };
        (hit != 0).then(|| (f64::from(root_x), f64::from(root_y)))
    }

    pub fn move_window(window: Window, x: i32, y: i32) {
        let Some(fns) = fns() else { return };
        let Some(display) = display() else { return };
        // SAFETY: a live display and window; a move is queued and flushed.
        unsafe {
            (fns.move_window)(display, window, x, y);
            (fns.flush)(display);
        }
    }

    /// Shows a window that was opened hidden.
    pub fn map_raised(window: Window) {
        let Some(fns) = fns() else { return };
        let Some(display) = display() else { return };
        // SAFETY: a live display and window; mapping is queued and flushed.
        unsafe {
            (fns.map_raised)(display, window);
            (fns.flush)(display);
        }
    }
}

#[cfg(target_os = "linux")]
pub use x11::{map_raised as x11_map_window, move_window as x11_move_window, pointer as x11_pointer};
