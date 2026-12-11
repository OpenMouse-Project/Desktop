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

#[cfg(windows)]
struct WinActive {
    tid: u32,
    thread: std::thread::JoinHandle<()>,
}

#[cfg(windows)]
static WIN_ACTIVE: Mutex<Option<WinActive>> = Mutex::new(None);

/// Unregisters the rescue shortcut and stops its listener thread, if running.
#[cfg(windows)]
pub fn stop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    if let Some(active) = WIN_ACTIVE.lock().ok().and_then(|mut g| g.take()) {
        unsafe {
            PostThreadMessageW(active.tid, WM_QUIT, 0, 0);
        }
        let _ = active.thread.join();
    }
    set_bound(None);
}

/// Calls `on_press` each time the shortcut is pressed, from a thread of its
/// own. Logs and gives up if another program already owns the shortcut.
#[cfg(windows)]
pub fn listen(on_press: impl Fn() + Send + 'static, _on_declined: impl Fn() + Send + 'static) {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY};

    stop();
    let (tid_tx, tid_rx) = std::sync::mpsc::sync_channel::<Option<u32>>(1);
    let thread = std::thread::spawn(move || unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // Force creation of this thread's message queue before publishing its id
        // so `stop()` can always post WM_QUIT without racing.
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        // A hotkey with no window posts WM_HOTKEY to this thread's own queue.
        if RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(b'L')) == 0 {
            crate::logging::log("[rescue] the shortcut is taken by another program");
            let _ = tid_tx.send(None);
            return;
        }
        set_bound(Some("Ctrl+Alt+Shift+L".to_string()));
        let _ = tid_tx.send(Some(GetCurrentThreadId()));
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                on_press();
            }
        }
        UnregisterHotKey(std::ptr::null_mut(), 1);
    });
    if let Ok(Some(tid)) = tid_rx.recv() {
        if let Ok(mut guard) = WIN_ACTIVE.lock() {
            *guard = Some(WinActive { tid, thread });
        }
    }
}

#[cfg(target_os = "macos")]
struct MacActive {
    handler: *mut std::ffi::c_void,
    hot_key: *mut std::ffi::c_void,
    callback: *mut Box<dyn Fn()>,
}

#[cfg(target_os = "macos")]
unsafe impl Send for MacActive {}

#[cfg(target_os = "macos")]
static MAC_ACTIVE: Mutex<Option<MacActive>> = Mutex::new(None);

/// Unregisters the rescue shortcut and frees its Carbon event handler.
#[cfg(target_os = "macos")]
pub fn stop() {
    use std::ffi::c_void;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn RemoveEventHandler(handler: *mut c_void) -> i32;
        fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    }
    if let Some(active) = MAC_ACTIVE.lock().ok().and_then(|mut g| g.take()) {
        unsafe {
            UnregisterEventHotKey(active.hot_key);
            RemoveEventHandler(active.handler);
            drop(Box::from_raw(active.callback));
        }
    }
    set_bound(None);
}

/// Calls `on_press` each time the shortcut is pressed, on the main thread.
/// Must be called from the main thread once the app is running: Carbon hot
/// keys are delivered through the application's own event loop, and need no
/// Accessibility permission.
#[cfg(target_os = "macos")]
pub fn listen(on_press: impl Fn() + Send + 'static, _on_declined: impl Fn() + Send + 'static) {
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
        // SAFETY: user_data is the callback stored in `MAC_ACTIVE` while the handler is installed.
        let on_press = unsafe { &*(user_data as *const Box<dyn Fn()>) };
        on_press();
        0
    }

    stop();
    let callback: *mut Box<dyn Fn()> = Box::into_raw(Box::new(Box::new(on_press)));
    let spec = EventTypeSpec { event_class: KEYBOARD_CLASS, event_kind: HOT_KEY_PRESSED };
    let id = EventHotKeyId { signature: u32::from_be_bytes(*b"OMrs"), id: 1 };
    let mut handler = std::ptr::null_mut();
    let mut hot_key = std::ptr::null_mut();
    unsafe {
        let target = GetApplicationEventTarget();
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
    if let Ok(mut guard) = MAC_ACTIVE.lock() {
        *guard = Some(MacActive { handler, hot_key, callback });
    }
    set_bound(Some("Ctrl+Option+Shift+L".to_string()));
}

#[cfg(target_os = "linux")]
static STOP: Mutex<Option<futures::channel::oneshot::Sender<()>>> = Mutex::new(None);

#[cfg(target_os = "linux")]
static LINUX_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "linux")]
fn set_bound_if_current(generation: u64, label: Option<String>) {
    if let Ok(mut bound) = BOUND.lock() {
        if LINUX_GENERATION.load(std::sync::atomic::Ordering::SeqCst) == generation {
            *bound = label;
        }
    }
}

/// Ends the active GlobalShortcuts portal session, if any.
#[cfg(target_os = "linux")]
pub fn stop() {
    LINUX_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut guard) = STOP.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
    set_bound(None);
}

/// Calls `on_press` each time the shortcut is pressed, from a thread of its
/// own. Linux has no one way to grab a key: this asks the desktop's
/// GlobalShortcuts portal (KDE Plasma, GNOME 48+, Hyprland and others), which
/// may let the person confirm or pick other keys. If the person cancels the
/// consent dialog, `on_declined` is called so the app can stop asking on
/// future launches. What the portal reports as bound is what the app shows,
/// kept up to date when the person changes it. Logs and gives up where the
/// desktop has no such portal.
#[cfg(target_os = "linux")]
pub fn listen(on_press: impl Fn() + Send + 'static, on_declined: impl Fn() + Send + 'static) {
    use ashpd::desktop::global_shortcuts::{
        BindShortcutsOptions, GlobalShortcuts, ListShortcutsOptions, NewShortcut, Shortcut,
    };
    use ashpd::desktop::{CreateSessionOptions, ResponseError};
    use futures::StreamExt as _;
    use std::sync::atomic::Ordering;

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
        Stopped,
    }

    stop();
    let generation = LINUX_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let is_current = move || LINUX_GENERATION.load(Ordering::SeqCst) == generation;
    let (stop_tx, mut stop_rx) = futures::channel::oneshot::channel::<()>();
    if let Ok(mut guard) = STOP.lock() {
        *guard = Some(stop_tx);
    }

    std::thread::spawn(move || {
        let run = async {
            if !is_current() {
                return Ok(());
            }
            // A host (non-Flatpak) app has to name itself before newer portals
            // grant a shortcut session; the id matches the installed launcher.
            // Older portals have no registry, and may still bind without it.
            if let Ok(app_id) = "app.openmouse.desktop".parse::<ashpd::AppID>() {
                if let Err(error) = ashpd::register_host_app(app_id).await {
                    crate::logging::log(&format!("[rescue] could not register the app id: {error}"));
                }
            }
            if !is_current() {
                return Ok(());
            }
            let portal = GlobalShortcuts::new().await?;
            // The session ends the binding when dropped, so it lives as long as the loop.
            let session = portal.create_session(CreateSessionOptions::default()).await?;
            if !is_current() {
                let _ = session.close().await;
                return Ok(());
            }
            // Check whether the desktop already has this shortcut saved for our
            // app before calling `bind_shortcuts`, which can open a consent dialog.
            let list_fut = std::pin::pin!(portal.list_shortcuts(&session, ListShortcutsOptions::default()));
            let existing = match futures::future::select(list_fut, &mut stop_rx).await {
                futures::future::Either::Left((Ok(request), _)) => request.response().ok(),
                futures::future::Either::Left((Err(_), _)) => None,
                futures::future::Either::Right(_) => {
                    let _ = session.close().await;
                    return Ok(());
                }
            };
            if !is_current() {
                let _ = session.close().await;
                return Ok(());
            }
            let already_registered = existing
                .as_ref()
                .is_some_and(|list| list.shortcuts().iter().any(|s| s.id() == ID));
            if already_registered {
                if let Some(list) = existing {
                    set_bound_if_current(generation, bound_label(list.shortcuts()));
                }
            } else {
                let shortcut = NewShortcut::new(ID, "Give the mouse's left button its click back")
                    .preferred_trigger("CTRL+ALT+SHIFT+l");
                let shortcuts = [shortcut];
                let bind_fut = std::pin::pin!(portal.bind_shortcuts(
                    &session,
                    &shortcuts,
                    None,
                    BindShortcutsOptions::default(),
                ));
                let bind_result = match futures::future::select(bind_fut, &mut stop_rx).await {
                    futures::future::Either::Left((res, _)) => res,
                    futures::future::Either::Right(_) => {
                        let _ = session.close().await;
                        return Ok(());
                    }
                };
                match bind_result?.response() {
                    Ok(bound) => {
                        if !is_current() {
                            let _ = session.close().await;
                            return Ok(());
                        }
                        set_bound_if_current(generation, bound_label(bound.shortcuts()));
                    }
                    Err(ashpd::Error::Response(ResponseError::Cancelled)) => {
                        let _ = session.close().await;
                        if is_current() {
                            set_bound_if_current(generation, None);
                            crate::logging::log("[rescue] global shortcut was declined; disabling");
                            on_declined();
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                }
            }
            if !is_current() {
                let _ = session.close().await;
                return Ok(());
            }
            let presses = portal.receive_activated().await?.map(|_| Event::Pressed);
            let changes = portal.receive_shortcuts_changed().await?.map(|c| Event::Changed(bound_label(c.shortcuts())));
            let closed = session.receive_closed().await?.map(|_| Event::Closed);
            let stopped = futures::stream::once(stop_rx).map(|_| Event::Stopped);
            let mut events = futures::stream::select(
                futures::stream::select(presses, changes),
                futures::stream::select(closed, stopped),
            );
            while let Some(event) = events.next().await {
                if !is_current() {
                    break;
                }
                match event {
                    Event::Pressed => on_press(),
                    Event::Changed(label) => set_bound_if_current(generation, label),
                    Event::Closed => {
                        // The portal ended the session: the keys no longer reach us.
                        set_bound_if_current(generation, None);
                        crate::logging::log("[rescue] the desktop closed the shortcut session");
                        break;
                    }
                    Event::Stopped => break,
                }
            }
            let _ = session.close().await;
            Ok::<(), ashpd::Error>(())
        };
        if let Err(error) = futures::executor::block_on(run) {
            if is_current() {
                set_bound_if_current(generation, None);
                crate::logging::log(&format!("[rescue] no global shortcut on this desktop: {error}"));
            }
        }
    });
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn listen(_on_press: impl Fn() + Send + 'static, _on_declined: impl Fn() + Send + 'static) {}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn stop() {}
