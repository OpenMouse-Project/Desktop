//! Native window opacity only; backdrop blur is owned by GPUI.
//!
//! `WindowBackgroundAppearance::Blurred` installs an `NSVisualEffectView`
//! behind the transparent Metal scene. App surfaces supply their own alpha;
//! `set_window_opacity(1.0)` keeps text and controls at full compositor opacity.
//! AppKit chooses the material's blur radius; there is no public radius API.

/// What the window sits on. Blur is only asked for when something can show
/// through: Windows' acrylic blur makes dragging a window stutter, which is not
/// worth paying while an opaque window hides it.
pub fn backdrop(blur: f32, opacity_percent: f32) -> gpui_kit::WindowBackgroundAppearance {
    if blur > 0.0 && opacity_percent < 100.0 {
        gpui_kit::WindowBackgroundAppearance::Blurred
    } else {
        gpui_kit::WindowBackgroundAppearance::Transparent
    }
}

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::configure_overlay_hwnd;

#[cfg(target_os = "macos")]
use cocoa::base::{id, nil};
#[cfg(target_os = "macos")]
use objc::{class, msg_send, sel, sel_impl};

/// Sets whole-window compositor opacity, including text and controls.
///
/// Call on the AppKit main thread. Background translucency must instead be
/// painted into the GPUI scene, leaving this value at 1.0.
pub fn set_window_opacity(opacity: f32) {
    #[cfg(target_os = "macos")]
    {
        let opacity = opacity.clamp(0.4, 1.0) as f64;
        unsafe {
            let app: id = msg_send![class!(NSApplication), sharedApplication];
            let windows: id = msg_send![app, windows];
            let count: usize = msg_send![windows, count];
            if count == 0 {
                return;
            }
            // Resolve the live window on each call instead of caching an
            // unretained pointer that can outlive a closed window.
            let main: id = msg_send![app, mainWindow];
            let window: id = if main != nil {
                main
            } else if count == 1 {
                msg_send![windows, lastObject]
            } else {
                return;
            };
            if window != nil {
                let _: () = msg_send![window, setAlphaValue: opacity];
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = opacity;
    }
}

/// Which screen corner the game overlay sits in (same four as the Tauri app).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OverlayCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl OverlayCorner {
    pub const ALL: [OverlayCorner; 4] = [
        OverlayCorner::TopLeft,
        OverlayCorner::TopRight,
        OverlayCorner::BottomLeft,
        OverlayCorner::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OverlayCorner::TopLeft => "Top left",
            OverlayCorner::TopRight => "Top right",
            OverlayCorner::BottomLeft => "Bottom left",
            OverlayCorner::BottomRight => "Bottom right",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OverlayCorner::TopLeft => "top-left",
            OverlayCorner::TopRight => "top-right",
            OverlayCorner::BottomLeft => "bottom-left",
            OverlayCorner::BottomRight => "bottom-right",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "top-left" => OverlayCorner::TopLeft,
            "top-right" => OverlayCorner::TopRight,
            "bottom-left" => OverlayCorner::BottomLeft,
            _ => OverlayCorner::BottomRight,
        }
    }
}

/// Where a corner placement lands along one axis: an `extent`-long box inside
/// `[start, end)`, `margin` from the nearer edge - at the start edge, or the end
/// edge. Pure integer maths in physical pixels, shared by the platform code and
/// testable anywhere (the work area can start at a negative coordinate on a
/// monitor left of or above the primary one).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn place_in_area(start: i32, end: i32, extent: i32, margin: i32, at_start: bool) -> i32 {
    if at_start {
        start + margin
    } else {
        end - extent - margin
    }
}

/// The app's own windows whose frame is `width` x `height` (the titlebar
/// allowance is the overlay's: GPUI opens even a "no titlebar" window as a
/// titled one until it is stripped). Used to find a window again when moving
/// it, since a click-through window never receives input to identify it by.
/// More than one can match - everything matching gets moved together.
#[cfg(target_os = "macos")]
fn matching_windows(width: f64, height: f64) -> Vec<id> {
    use cocoa::foundation::NSRect;
    let mut found = Vec::new();
    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        let windows: id = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for i in 0..count {
            let window: id = msg_send![windows, objectAtIndex: i];
            let frame: NSRect = msg_send![window, frame];
            if (frame.size.width - width).abs() > 1.0 || (frame.size.height - height).abs() > 40.0 {
                continue;
            }
            found.push(window);
        }
    }
    found
}

/// Strips a GPUI window down to a borderless, clear, floating, click-through
/// panel that ignores the app switcher. Shared by the game toast and the
/// held-button ring.
/// Puts the ring window by the pointer. The cursor comes in Quartz space
/// (top-left origin, y down) and window frames are AppKit space (bottom-left,
/// y up), so y is flipped around the primary screen's height.
/// Places the ring window and says where its anchor ended up, plus whether it
/// landed on a different screen than the one before (the caller then has to
/// get GPUI to re-read its backing scale).
#[cfg(target_os = "macos")]
unsafe fn place_ring_window_at(window: id, width: f64, height: f64, x: f64, y: f64, anchor: f64) -> ((f64, f64), bool) {
    use cocoa::foundation::{NSPoint, NSRect, NSSize};
    let screens: id = msg_send![class!(NSScreen), screens];
    let count: usize = msg_send![screens, count];
    let primary: id = if count > 0 { msg_send![screens, objectAtIndex: 0] } else { cocoa::base::nil };
    let primary: NSRect = if primary != cocoa::base::nil {
        msg_send![primary, frame]
    } else {
        NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.))
    };
    // AppKit's origin is the primary screen's bottom-left, Quartz's its
    // top-left: y flips around the primary screen's height.
    let flipped = primary.size.height - y;
    let mut origin = NSPoint::new(x - anchor, flipped + anchor - height);
    // Keep the whole ring on the visible area of the screen under the pointer
    // (the menu bar and Dock excluded). Done here, in global coordinates: the
    // GPUI display bounds are per-screen and overlap on a multi-monitor setup.
    for i in 0..count {
        let screen: id = msg_send![screens, objectAtIndex: i];
        let area: NSRect = msg_send![screen, visibleFrame];
        let (left, bottom) = (area.origin.x, area.origin.y);
        let (right, top) = (left + area.size.width, bottom + area.size.height);
        if x < left || x >= right || flipped < bottom || flipped >= top {
            continue;
        }
        origin.x = origin.x.clamp(left, (right - width).max(left));
        origin.y = origin.y.clamp(bottom, (top - height).max(bottom));
        break;
    }
    let _: () = msg_send![window, setFrameOrigin: origin];
    // Moving the window by hand does not always get AppKit to tell GPUI its
    // screen changed, and the renderer keeps the old backing scale: on a 1x
    // monitor next to a Retina one the menu draws at double size, clipped.
    // Run the delegate's own screen-change handler whenever the ring lands on
    // a different screen (it re-reads the scale and resizes the drawable).
    let screen: id = msg_send![window, screen];
    let mut moved = false;
    if screen != cocoa::base::nil {
        let description: id = msg_send![screen, deviceDescription];
        let number_key: id = msg_send![class!(NSString), stringWithUTF8String: c"NSScreenNumber".as_ptr()];
        let number: id = msg_send![description, objectForKey: number_key];
        let display: u32 = msg_send![number, unsignedIntValue];
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);
        moved = LAST.swap(display, std::sync::atomic::Ordering::Relaxed) != display;
    }
    ((origin.x + anchor, primary.size.height - (origin.y + height - anchor)), moved)
}

#[cfg(target_os = "macos")]
fn style_floating_window(window: id) {
    unsafe {
        // AppKit draws a frame (rounded corners, an edge line, a shadow) around
        // the pill even with no titlebar. Strip it to a plain clear window.
        let _: () = msg_send![window, setStyleMask: 0_usize];
        let clear: id = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![window, setBackgroundColor: clear];
        // NSScreenSaverWindowLevel: above fullscreen and borderless windows.
        let _: () = msg_send![window, setLevel: 1000_i64];
        let _: () = msg_send![window, setIgnoresMouseEvents: objc::runtime::YES];
        let _: () = msg_send![window, setHasShadow: objc::runtime::NO];
        let _: () = msg_send![window, setOpaque: objc::runtime::NO];
        // canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
        let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);
        let _: () = msg_send![window, setCollectionBehavior: behavior];
        let _: () = msg_send![window, setCanHide: objc::runtime::NO];
    }
}

/// Turns the just-opened overlay window into a real overlay: placed in the
/// chosen corner of the *usable* area (visible frame, so never under the menu
/// bar or Dock) of the screen that has focus - where a game is - floating above
/// other apps' windows, click-through, and out of the Dock/Exposé/app switcher.
///
/// The window is found by its size. Call on the AppKit main thread right after
/// opening it. No-op off macOS (the pop-up kind is already topmost there, and
/// the caller positions it from the display's visible bounds).
pub fn configure_overlay(width: f64, height: f64, corner: OverlayCorner, margin: f64) {
    #[cfg(target_os = "macos")]
    {
        use cocoa::foundation::{NSPoint, NSRect, NSSize};
        unsafe {
            let Some(window) = matching_windows(width, height).into_iter().next() else { return };
            let screen: id = msg_send![class!(NSScreen), mainScreen];
            style_floating_window(window);

            // Exactly the pill's size: removing the frame changes the window's.
            let size = NSSize::new(width, height);
            let frame: NSRect = msg_send![window, frame];
            let origin = if screen != nil {
                // AppKit's origin is bottom-left; the visible frame already
                // excludes the menu bar and Dock.
                let area: NSRect = msg_send![screen, visibleFrame];
                let left = area.origin.x + margin;
                let right = area.origin.x + area.size.width - width - margin;
                let bottom = area.origin.y + margin;
                let top = area.origin.y + area.size.height - height - margin;
                let (x, y) = match corner {
                    OverlayCorner::TopLeft => (left, top),
                    OverlayCorner::TopRight => (right, top),
                    OverlayCorner::BottomLeft => (left, bottom),
                    OverlayCorner::BottomRight => (right, bottom),
                };
                NSPoint::new(x, y)
            } else {
                frame.origin
            };
            let target = NSRect::new(origin, size);
            let _: () = msg_send![window, setFrame: target display: objc::runtime::YES];
            // AppKit caches the shadow it computed for the old frame.
            let _: () = msg_send![window, invalidateShadow];
            let _: () = msg_send![window, orderFrontRegardless];
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (width, height, corner, margin);
    }
}

/// Styles the just-opened ring window like the game overlay and puts it on
/// the pointer. `anchor` is how far the ring's centre sits from the window's
/// top-left corner, so the ring lands on the pointer itself. `show: false`
/// windows need this before they become visible: it is what maps and orders
/// them in.
pub fn configure_ring(window: &mut gpui_kit::Window, width: f64, height: f64, anchor: f64) {
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        unsafe {
            for window in matching_windows(width, height) {
                style_floating_window(window);
                if let Some((x, y)) = crate::cursor::position() {
                    let _ = place_ring_window_at(window, width, height, x, y, anchor);
                }
                let _: () = msg_send![window, invalidateShadow];
                let _: () = msg_send![window, orderFrontRegardless];
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(hwnd) = hwnd_of(window) {
            win::configure_ring_hwnd(hwnd);
            place_ring(window, width, height, anchor);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(window_id) = x11_window_of(window) {
            crate::cursor::x11_map_window(window_id);
        }
        place_ring(window, width, height, anchor);
    }
}

/// Moves the ring window so its (`anchor`, `anchor`) point sits at (`x`, `y`),
/// both in cursor coordinates (top-left on Windows and X11, Quartz on macOS),
/// kept inside the visible area of the display under the pointer. Returns
/// where the point actually ended up, so callers aiming inside the ring stay
/// in step with where it is drawn.
pub fn place_ring_at(window: &mut gpui_kit::Window, width: f64, height: f64, x: f64, y: f64, anchor: f64) -> (f64, f64) {
    #[cfg(target_os = "macos")]
    {
        unsafe {
            let Some(&ring_window) = matching_windows(width, height).first() else { return (x, y) };
            let (center, moved) = place_ring_window_at(ring_window, width, height, x, y, anchor);
            if moved {
                // A programmatic move to another screen does not always reach
                // GPUI, which then keeps rendering at the old backing scale.
                // Its resize path re-reads the scale, so nudge the size by a
                // pixel and back (no frame is drawn in between).
                let size = window.bounds().size;
                window.resize(gpui_kit::size(size.width + gpui_kit::px(1.), size.height));
                window.resize(size);
            }
            center
        }
    }
    #[cfg(windows)]
    {
        let Some(hwnd) = hwnd_of(window) else { return (x, y) };
        let (x, y) = win::place_ring_hwnd(hwnd, x.round() as i32, y.round() as i32, anchor, width);
        (f64::from(x), f64::from(y))
    }
    #[cfg(target_os = "linux")]
    {
        let Some(window_id) = x11_window_of(window) else { return (x, y) };
        crate::cursor::x11_move_window(window_id, (x - anchor) as i32, (y - anchor) as i32);
        (x, y)
    }
}

/// Moves the open ring window so the ring's centre sits on the pointer.
/// Called on a timer while a button is held; a no-op where the pointer
/// position is unknown.
pub fn place_ring(window: &mut gpui_kit::Window, width: f64, height: f64, anchor: f64) {
    #[cfg(any(target_os = "macos", windows))]
    {
        let Some((x, y)) = crate::cursor::position() else { return };
        place_ring_at(window, width, height, x, y, anchor);
    }
    #[cfg(target_os = "linux")]
    {
        let Some(window_id) = x11_window_of(window) else { return };
        if let Some((x, y)) = crate::cursor::x11_pointer(window_id) {
            crate::cursor::x11_move_window(window_id, (x - anchor) as i32, (y - anchor) as i32);
        }
    }
}

#[cfg(windows)]
fn hwnd_of(window: &mut gpui_kit::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(&*window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn x11_window_of(window: &mut gpui_kit::Window) -> Option<u64> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(&*window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => Some(handle.window as u64),
        Ok(RawWindowHandle::Xcb(handle)) => Some(u64::from(handle.window)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::place_in_area;

    #[test]
    fn corners_stay_inside_the_work_area() {
        // A 1920x1080 monitor whose taskbar takes the bottom 48 px.
        let (l, t, r, b) = (0, 0, 1920, 1032);
        let (w, h, m) = (420, 58, 24);
        assert_eq!((place_in_area(l, r, w, m, true), place_in_area(t, b, h, m, true)), (24, 24));
        assert_eq!(
            (place_in_area(l, r, w, m, false), place_in_area(t, b, h, m, false)),
            (1920 - 420 - 24, 1032 - 58 - 24)
        );
    }

    #[test]
    fn work_area_offsets_are_respected() {
        // A monitor to the left of the primary one: negative coordinates.
        assert_eq!(place_in_area(-1920, 0, 420, 24, true), -1896);
        assert_eq!(place_in_area(-1920, 0, 420, 24, false), -444);
    }
}
