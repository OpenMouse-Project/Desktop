// A release build is a GUI app: no console window behind it on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use openmouse_gpui::app::AppView;
use openmouse_gpui::single_instance::Launch;

fn main() {
    // First, so that a crash anywhere below leaves a report.
    openmouse_gpui::logging::init();
    // Headless mode for the installer: list the plugged-in supported devices
    // and exit before any window or background work starts.
    if let Some(path) = openmouse_gpui::supported_devices::requested_path() {
        openmouse_gpui::supported_devices::write(&path);
        return;
    }
    // One instance per user. A later launch wakes the running one instead of
    // opening a second window; a login autostart that finds one running just
    // leaves quietly. This comes after the installer's headless mode above,
    // which must keep working while the app is open.
    let apply_theme =
        openmouse_gpui::single_instance::is_apply_theme_request(std::env::args().skip(1));
    // `--apply-theme` asks the running copy to re-read its theme from disk
    // instead of just showing the window.
    let message = if apply_theme {
        openmouse_gpui::single_instance::APPLY_THEME
    } else {
        openmouse_gpui::single_instance::SHOW
    };
    let instance = match openmouse_gpui::single_instance::acquire() {
        Ok(Launch::Primary(primary)) => Some(primary),
        Ok(Launch::Secondary) => {
            if openmouse_gpui::autostart::launched_by_os()
                || openmouse_gpui::single_instance::forward(message)
            {
                return;
            }
            if apply_theme {
                openmouse_gpui::logging::log("[app] --apply-theme: no running instance");
                std::process::exit(1);
            }
            // Nobody answered: the owner most likely just died and Windows has
            // not released its lock yet (it can lag). Try once more before
            // giving up, so the user's launch is not silently lost.
            match openmouse_gpui::single_instance::acquire() {
                Ok(Launch::Primary(primary)) => Some(primary),
                Ok(Launch::Secondary) => {
                    openmouse_gpui::logging::log("[app] another instance holds the lock but did not answer");
                    return;
                }
                Err(error) => {
                    // Same as the first attempt: start rather than refuse to run.
                    openmouse_gpui::logging::log(&format!("[app] single-instance lock unavailable: {error}"));
                    None
                }
            }
        }
        Err(error) => {
            // Better a possible duplicate than an app that will not start.
            openmouse_gpui::logging::log(&format!("[app] single-instance lock unavailable: {error}"));
            None
        }
    };
    // A reload request must never launch the app: hand the lock back and exit
    // nonzero. (A lock error yields `None` above and still starts a normal launch.)
    if apply_theme {
        drop(instance);
        openmouse_gpui::logging::log("[app] --apply-theme: no running instance or lock unavailable");
        std::process::exit(1);
    }
    // Later launches (see `single_instance`) and, on macOS, a Dock or Finder
    // reopen of the running app all queue a wake that shows the main window.
    // The listener opens now, before the (possibly slow) window setup, so a
    // launch made during startup is not turned away; its wake waits in the
    // queue until the window exists.
    let (wake, mut wakes) = futures::channel::mpsc::unbounded::<String>();
    if let Some(instance) = instance {
        let listener_wake = wake.clone();
        let listening = instance.listen(move |message| {
            if message == openmouse_gpui::single_instance::SHOW
                || message == openmouse_gpui::single_instance::APPLY_THEME
            {
                let _ = listener_wake.unbounded_send(message);
            }
        });
        match listening {
            // The lock must outlive every window, so it lives until exit.
            Ok(()) => std::mem::forget(instance),
            // Unreachable, the lock would only make later launches give up
            // (nobody answers them). Release it so they start normally: a
            // possible duplicate beats a launch that silently does nothing.
            Err(error) => {
                openmouse_gpui::logging::log(&format!("[app] cannot listen for later launches: {error}"));
                drop(instance);
            }
        }
    }
    let app = application().with_assets(assets::AllAssets);
    app.on_reopen(move |_| {
        let _ = wake.unbounded_send(openmouse_gpui::single_instance::SHOW.to_owned());
    });
    app.run(move |cx| {
        init(cx);
        openmouse_gpui::theme::load_custom_fonts(cx);

        let launched_by_os = openmouse_gpui::autostart::launched_by_os();
        #[cfg(target_os = "linux")]
        let app_view = {
            let stored = openmouse_gpui::settings::Settings::load();
            openmouse_gpui::theme::seed_dynamic_cache(None, stored.dynamic_hex);
            let wallpaper = openmouse_gpui::theme::cached_dynamic_accent();
            let view = cx.new(|cx| AppView::build_headless(stored.theme, wallpaper, cx));
            spawn_background_tasks(cx, &view);
            listen_for_rescue(&view, cx);
            view
        };

        #[cfg(target_os = "linux")]
        let initial_window = if launched_by_os {
            None
        } else {
            let (handle, view) = open_main_window(cx, Some(&app_view), None);
            set_start_page(&view, cx);
            Some((handle, view))
        };
        #[cfg(not(target_os = "linux"))]
        let initial_window = {
            let (handle, view) = open_main_window(cx, None, None);
            set_start_page(&view, cx);
            listen_for_rescue(&view, cx);
            Some((handle, view))
        };

        // Closing the window hides it to the tray icon (where there is one).
        #[cfg(target_os = "linux")]
        let has_tray = install_tray(cx, initial_window.as_ref().map(|(handle, _)| *handle), app_view.clone());
        #[cfg(not(target_os = "linux"))]
        let has_tray = install_tray(cx, initial_window.as_ref().map(|(handle, _)| *handle));
        // Menu-bar-only mode on macOS: only hide the Dock icon when the tray
        // icon is available so the window remains reachable.
        if has_tray && !openmouse_gpui::settings::Settings::load().show_in_dock {
            openmouse_gpui::tray::set_show_in_dock(false);
        }

        // Drains requests queued since the listener opened, then keeps serving.
        // Runs after this closure returns, so an autostart's hide below comes
        // first and an explicit launch during startup still shows the window.
        // On Linux the tray owns the main window (it may be closed), so it
        // reopens or raises it. `--apply-theme` reloads the theme in place
        // without raising the window.
        #[cfg(target_os = "linux")]
        let theme_view = Some(app_view.clone());
        #[cfg(not(target_os = "linux"))]
        let theme_view = initial_window.as_ref().map(|(_, view)| view.clone());
        #[cfg(not(target_os = "linux"))]
        let show_handle = initial_window.as_ref().map(|(handle, _)| *handle);
        cx.spawn(async move |cx| {
            use futures::StreamExt as _;
            while let Some(message) = wakes.next().await {
                if message == openmouse_gpui::single_instance::APPLY_THEME {
                    if let Some(view) = &theme_view {
                        let _ = view.update(cx, |view, cx| view.reload_custom_theme(cx));
                    }
                } else if message == openmouse_gpui::single_instance::SHOW {
                    #[cfg(target_os = "linux")]
                    openmouse_gpui::tray::request_show();
                    #[cfg(not(target_os = "linux"))]
                    if let Some(handle) = show_handle {
                        openmouse_gpui::tray::show(cx, handle);
                    }
                }
            }
        })
        .detach();

        match initial_window {
            Some((handle, view)) => {
                if has_tray {
                    view.read(cx).refresh_tray_battery();
                }
                if launched_by_os {
                    let _ = cx.update_window(handle, |_, window, _| {
                        if has_tray {
                            openmouse_gpui::tray::hide(window);
                        } else {
                            window.minimize_window();
                        }
                    });
                    openmouse_gpui::activity::ACTIVITY.set_active(false);
                } else {
                    cx.activate(true);
                }
            }
            None if has_tray => openmouse_gpui::activity::ACTIVITY.set_active(false),
            None => {
                #[cfg(target_os = "linux")]
                {
                    // If tray setup fails during autostart, keep the old fallback:
                    // make a minimized window so the process remains reachable.
                    let (handle, _) = open_main_window(cx, Some(&app_view), None);
                    let _ = cx.update_window(handle, |_, window, _| window.minimize_window());
                    openmouse_gpui::activity::ACTIVITY.set_active(false);
                }
                #[cfg(not(target_os = "linux"))]
                unreachable!("non-Linux startup always opens a main window");
            }
        }
    });
    openmouse_gpui::macro_runner::shutdown();
    openmouse_gpui::tartarus::shutdown();
}

#[cfg(target_os = "linux")]
fn install_tray(cx: &mut App, window: Option<AnyWindowHandle>, view: Entity<AppView>) -> bool {
    openmouse_gpui::tray::install(cx, window, view, reopen_main_window)
}

#[cfg(not(target_os = "linux"))]
fn install_tray(cx: &mut App, window: Option<AnyWindowHandle>) -> bool {
    window.is_some_and(|window| openmouse_gpui::tray::install(cx, window))
}

/// Builds the main window so startup and the Linux tray can use the same path.
fn open_main_window(
    cx: &mut App,
    existing_view: Option<&Entity<AppView>>,
    activation_token: Option<String>,
) -> (AnyWindowHandle, Entity<AppView>) {
    #[cfg(target_os = "linux")]
    let previous_activation_token = activation_token.as_ref().map(|_| std::env::var_os("XDG_ACTIVATION_TOKEN"));
    #[cfg(target_os = "linux")]
    if let Some(token) = activation_token.as_deref() {
        std::env::set_var("XDG_ACTIVATION_TOKEN", token);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = activation_token;

    // Tauri parity: `decorations: false` - hide the native macOS bar so
    // Kit's custom `TitleBar` owns the top strip (drag, double-click
    // zoom, traffic lights), instead of rendering underneath it.
    // Three quarters of the screen in each direction, centered on it.
    let min_size = size(px(980.), px(640.));
    let screen = cx.primary_display().map(|display| display.bounds().size).unwrap_or(size(px(1467.), px(960.)));
    let window_size = size((screen.width * 0.75).max(min_size.width), (screen.height * 0.75).max(min_size.height));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, window_size, cx))),
        window_min_size: Some(min_size),
        // Native compositor backdrop; scene tint supplies surface alpha.
        window_background: WindowBackgroundAppearance::Transparent,
        // Linux only: client-side decorations, so the kit `TitleBar` owns the
        // top strip (drag, double-click zoom, right-click window menu, and the
        // min/max/close buttons it draws for client-decorated windows) instead
        // of stacking under the window manager's own title bar. GPUI falls
        // back to server-side decorations by itself where client mode cannot
        // be honored (X11 without a compositor; Wayland compositors that
        // refuse server mode grant client mode instead), and the kit then
        // skips its own controls, so the fallback stays correct.
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        #[cfg(not(target_os = "linux"))]
        focus: !openmouse_gpui::autostart::launched_by_os(),
        app_id: Some("app.openmouse.desktop".to_string()),
        ..TitleBar::window_options()
    };

    // Theme seed: persisted choice wins (mirrors `initTheme()` reading
    // localStorage before first paint). The wallpaper sample NEVER blocks
    // open: Dynamic starts on the cached hex (or fallback) and repaints when
    // the background sample lands.
    let has_existing_view = existing_view.is_some();
    let stored = existing_view
        .map(|view| view.read(cx).settings_for_window())
        .unwrap_or_else(openmouse_gpui::settings::Settings::load);
    openmouse_gpui::theme::seed_dynamic_cache(None, stored.dynamic_hex);
    let wallpaper = openmouse_gpui::theme::cached_dynamic_accent();
    let theme = stored.theme;
    let vibrancy = stored.dynamic_vibrancy;
    let existing_view = existing_view.cloned();
    let (handle, view) = open_window(options, cx, |window, cx| {
        if let Some(view) = existing_view {
            view.update(cx, |view, cx| view.bind_window(window, cx));
            view
        } else {
            cx.new(|cx| AppView::build(theme, wallpaper, window, cx))
        }
    })
    .expect("failed to open main window");

    // Apply the theme AFTER the window exists: `Theme::change/update`
    // inside the build closure runs mid-construction and poisoned first
    // render (missing titlebar, voided components).
    openmouse_gpui::native_window::set_window_opacity(1.0);
    // `apply_choice` refreshes every window itself; the view's
    // `settings` already carries the same choice/vibrancy.
    let custom_theme = stored
        .custom_theme
        .as_deref()
        .and_then(openmouse_gpui::marketplace::load_installed_theme);
    let _ = cx.update_window(handle, |_, window, cx| {
        window.set_window_title("OpenMouse Desktop");
        window.set_background_appearance(openmouse_gpui::native_window::backdrop(
            stored.panel_blur,
            stored.window_opacity,
        ));
        if let Some(css) = &custom_theme {
            openmouse_gpui::theme::apply_custom_theme(css, stored.window_opacity / 100.0, Some(window), cx);
        } else {
            openmouse_gpui::theme::apply_choice(
                theme,
                wallpaper,
                vibrancy,
                stored.window_opacity / 100.0,
                stored.accent,
                Some(window),
                cx,
            );
        }
    });

    #[cfg(target_os = "linux")]
    if let Some(previous) = previous_activation_token {
        match previous {
            Some(token) => std::env::set_var("XDG_ACTIVATION_TOKEN", token),
            None => std::env::remove_var("XDG_ACTIVATION_TOKEN"),
        }
    }

    view.read(cx).refresh_tray_battery();
    if !has_existing_view {
        spawn_background_tasks(cx, &view);
    }
    (handle, view)
}

#[cfg(target_os = "linux")]
fn reopen_main_window(cx: &mut App, view: &Entity<AppView>, activation_token: Option<String>) -> AnyWindowHandle {
    open_main_window(cx, Some(view), activation_token).0
}

/// The rescue shortcut (Ctrl+Alt+Shift+L) gives the selected mouse's
/// remapped left button its click back, when enabled in Settings.
fn listen_for_rescue(view: &Entity<AppView>, cx: &mut App) {
    view.update(cx, |v, cx| v.start_rescue_hotkey_if_enabled(cx));
}

fn set_start_page(view: &Entity<AppView>, cx: &mut App) {
    // Development aid: `OPENMOUSE_START_PAGE=updates|games|settings|supported|marketplace`
    // opens straight on that page (handy for profiling and screenshots).
    if let Some(page) = std::env::var("OPENMOUSE_START_PAGE").ok().and_then(|name| match name.as_str() {
        "updates" | "whatsnew" => Some(openmouse_gpui::app::Page::Updates),
        "about" | "credits" => Some(openmouse_gpui::app::Page::About),
        "games" => Some(openmouse_gpui::app::Page::Games),
        "settings" => Some(openmouse_gpui::app::Page::Settings),
        "supported" => Some(openmouse_gpui::app::Page::Supported),
        "plugins" | "marketplace" => Some(openmouse_gpui::app::Page::Plugins),
        _ => None,
    }) {
        view.update(cx, |view, cx| view.set_page(page, cx));
    }
    if let Ok(plugin_id) = std::env::var("OPENMOUSE_START_PLUGIN") {
        if !plugin_id.trim().is_empty() {
            view.update(cx, |view, cx| view.open_plugin(plugin_id.trim(), cx));
        }
    }
}

fn spawn_background_tasks(cx: &mut App, view: &Entity<AppView>) {
    openmouse_gpui::theme::spawn_wallpaper_watcher(cx, view);
    openmouse_gpui::update_check::spawn_update_watcher(cx, view);
    spawn_game_art_prefetch(cx, view);
    spawn_dynamic_sample(cx, view);
}

fn spawn_game_art_prefetch(cx: &mut App, view: &Entity<AppView>) {
    let view_weak = view.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .spawn(async {
                let games = openmouse_gpui::games::load_catalog();
                openmouse_gpui::games::prefetch_art(&games);
            })
            .await;
        let _ = view_weak.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

fn spawn_dynamic_sample(cx: &mut App, view: &Entity<AppView>) {
    if view.read(cx).theme() == openmouse_gpui::theme::ThemeChoice::Dynamic {
        let view_weak = view.downgrade();
        cx.spawn(async move |cx| {
            let accent = cx
                .background_executor()
                .spawn(async { openmouse_gpui::theme::dynamic_accent() })
                .await;
            if let Some(accent) = accent {
                let _ = view_weak.update(cx, |view, cx| {
                    view.note_wallpaper_sample(accent, cx);
                });
            }
        })
        .detach();
    }
}
