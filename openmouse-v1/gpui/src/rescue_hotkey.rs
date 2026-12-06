//! Ctrl+Alt+Shift+L (Ctrl+Option+Shift+L on a Mac), anywhere in the system:
//! gives the selected mouse's left button its click back (see
//! `AppView::restore_left_click`). A keyboard shortcut, not a mouse
//! combination, because the mouse may be the thing that no longer clicks.

use std::sync::Mutex;

/// The shortcut as it is actually bound, once the system has accepted it.
/// Stays `None` where registering failed, so nothing tells people to press
/// keys that do nothing.
static BOUND: Mutex<Option<String>> = Mutex::new(None);

/// What to tell people to press, if the shortcut is live.
pub fn label() -> Option<String> {
    BOUND.lock().ok().and_then(|bound| bound.clone())
}

fn set_bound(label: Option<String>) {
    if let Ok(mut bound) = BOUND.lock() {
        *bound = label;
    }
}

/// Calls `on_press` each time the shortcut is pressed, from a thread of its
/// own. Logs and gives up if another program already owns the shortcut.
#[cfg(windows)]
pub fn listen(on_press: impl Fn() + Send + 'static) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
    std::thread::spawn(move || unsafe {
        // A hotkey with no window posts WM_HOTKEY to this thread's own queue.
        if RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(b'L')) == 0 {
            crate::logging::log("[rescue] the shortcut is taken by another program");
            return;
        }
        set_bound(Some("Ctrl+Alt+Shift+L".to_string()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                on_press();
            }
        }
    });
}

/// Calls `on_press` each time the shortcut is pressed, on the main thread.
/// Must be called from the main thread once the app is running: Carbon hot
/// keys are delivered through the application's own event loop, and need no
/// Accessibility permission.
#[cfg(target_os = "macos")]
pub fn listen(on_press: impl Fn() + Send + 'static) {
    use std::ffi::c_void;

    #[repr(C)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }
    #[repr(C)]
    struct EventHotKeyId {
        signature: u32,
        id: u32,
    }
    type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(
            target: *mut c_void,
            handler: Handler,
            count: u32,
            types: *const EventTypeSpec,
            user_data: *mut c_void,
            out: *mut *mut c_void,
        ) -> i32;
        fn RegisterEventHotKey(
            key_code: u32,
            modifiers: u32,
            id: EventHotKeyId,
            target: *mut c_void,
            options: u32,
            out: *mut *mut c_void,
        ) -> i32;
        fn RemoveEventHandler(handler: *mut c_void) -> i32;
    }
    const KEYBOARD_CLASS: u32 = u32::from_be_bytes(*b"keyb");
    const HOT_KEY_PRESSED: u32 = 5;
    const SHIFT: u32 = 0x0200;
    const OPTION: u32 = 0x0800;
    const CONTROL: u32 = 0x1000;
    const KEY_L: u32 = 0x25; // kVK_ANSI_L

    extern "C" fn pressed(_: *mut c_void, _: *mut c_void, user_data: *mut c_void) -> i32 {
        // SAFETY: user_data is the leaked callback below, alive for the app's life.
        let on_press = unsafe { &*(user_data as *const Box<dyn Fn()>) };
        on_press();
        0
    }

    // The handler lives as long as the app, so the callback does too.
    let callback: *mut Box<dyn Fn()> = Box::into_raw(Box::new(Box::new(on_press)));
    let spec = EventTypeSpec { event_class: KEYBOARD_CLASS, event_kind: HOT_KEY_PRESSED };
    let id = EventHotKeyId { signature: u32::from_be_bytes(*b"OMrs"), id: 1 };
    unsafe {
        let target = GetApplicationEventTarget();
        let mut handler = std::ptr::null_mut();
        let mut hot_key = std::ptr::null_mut();
        // On failure nothing will call the callback, so free it (and the handler
        // that would have called it).
        if InstallEventHandler(target, pressed, 1, &spec, callback.cast(), &mut handler) != 0 {
            drop(Box::from_raw(callback));
            crate::logging::log("[rescue] could not install the shortcut handler");
            return;
        }
        if RegisterEventHotKey(KEY_L, CONTROL | OPTION | SHIFT, id, target, 0, &mut hot_key) != 0 {
            RemoveEventHandler(handler);
            drop(Box::from_raw(callback));
            crate::logging::log("[rescue] the shortcut is taken by another program");
            return;
        }
    }
    set_bound(Some("Ctrl+Option+Shift+L".to_string()));
}

/// Calls `on_press` each time the shortcut is pressed, from a thread of its
/// own. Linux has no one way to grab a key: this asks the desktop's
/// GlobalShortcuts portal (KDE Plasma, GNOME 48+, Hyprland and others), which
/// may let the person confirm or pick other keys. What the portal reports as
/// bound is what the app shows, kept up to date when the person changes it.
/// Logs and gives up where the desktop has no such portal.
#[cfg(target_os = "linux")]
pub fn listen(on_press: impl Fn() + Send + 'static) {
    use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut};
    use ashpd::desktop::CreateSessionOptions;
    use futures::StreamExt as _;

    const ID: &str = "restore-left-click";
    // The binding's own description, or none when the shortcut has no keys
    // (KDE keeps the id with an empty description once its keys are removed).
    fn bound_label(shortcuts: &[Shortcut]) -> Option<String> {
        let text = shortcuts.iter().find(|s| s.id() == ID)?.trigger_description().trim();
        (!text.is_empty()).then(|| text.to_string())
    }
    enum Event {
        Pressed,
        Changed(Option<String>),
        Closed,
    }

    std::thread::spawn(move || {
        let run = async {
            // A host (non-Flatpak) app has to name itself before newer portals
            // grant a shortcut session; the id matches the installed launcher.
            // Older portals have no registry, and may still bind without it.
            if let Ok(app_id) = "app.openmouse.desktop".parse::<ashpd::AppID>() {
                if let Err(error) = ashpd::register_host_app(app_id).await {
                    crate::logging::log(&format!("[rescue] could not register the app id: {error}"));
                }
            }
            let portal = GlobalShortcuts::new().await?;
            // The session ends the binding when dropped, so it lives as long as the loop.
            let session = portal.create_session(CreateSessionOptions::default()).await?;
            let shortcut = NewShortcut::new(ID, "Give the mouse's left button its click back")
                .preferred_trigger("CTRL+ALT+SHIFT+l");
            let bound = portal.bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default()).await?.response()?;
            set_bound(bound_label(bound.shortcuts()));
            let presses = portal.receive_activated().await?.map(|_| Event::Pressed);
            let changes = portal.receive_shortcuts_changed().await?.map(|c| Event::Changed(bound_label(c.shortcuts())));
            let closed = session.receive_closed().await?.map(|_| Event::Closed);
            let mut events = futures::stream::select(futures::stream::select(presses, changes), closed);
            while let Some(event) = events.next().await {
                match event {
                    Event::Pressed => on_press(),
                    Event::Changed(label) => set_bound(label),
                    Event::Closed => break,
                }
            }
            // The portal ended the session: the keys no longer reach us.
            set_bound(None);
            crate::logging::log("[rescue] the desktop closed the shortcut session");
            Ok::<(), ashpd::Error>(())
        };
        if let Err(error) = futures::executor::block_on(run) {
            set_bound(None);
            crate::logging::log(&format!("[rescue] no global shortcut on this desktop: {error}"));
        }
    });
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn listen(_on_press: impl Fn() + Send + 'static) {}
