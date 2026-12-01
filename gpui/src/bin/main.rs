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
    let instance = match openmouse_gpui::single_instance::acquire() {
        Ok(Launch::Primary(primary)) => Some(primary),
        Ok(Launch::Secondary) => {
            if openmouse_gpui::autostart::launched_by_os()
                || openmouse_gpui::single_instance::forward(openmouse_gpui::single_instance::SHOW)
            {
                return;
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
    // Later launches (see `single_instance`) and, on macOS, a Dock or Finder
    // reopen of the running app all queue a wake that shows the main window.
    // The listener opens now, before the (possibly slow) window setup, so a
    // launch made during startup is not turned away; its wake waits in the
    // queue until the window exists.
    let (wake, mut wakes) = futures::channel::mpsc::unbounded::<()>();
    if let Some(instance) = instance {
        let listener_wake = wake.clone();
        let listening = instance.listen(move |message| {
            if message == openmouse_gpui::single_instance::SHOW {
                let _ = listener_wake.unbounded_send(());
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
        let _ = wake.unbounded_send(());
    });
    app.run(move |cx| {
        init(cx);

        // Tauri parity: `decorations: false` — hide the native macOS bar so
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
            ..TitleBar::window_options()
        };

        // Theme seed: persisted choice wins (mirrors `initTheme()` reading
        // localStorage before first paint). The wallpaper sample NEVER blocks
        // open: a 20MP JPEG decode costs ~7s in debug and left the app
        // windowless with an empty log. Dynamic starts on the cached hex (or
        // fallback) and repaints when the background sample lands.
        let stored = openmouse_gpui::settings::Settings::load();
        // Seed the Dynamic cache from the last persisted sample so first
        // paint uses the real wallpaper color, not fallback green. The
        // signature revalidates on the first background tick.
        openmouse_gpui::theme::seed_dynamic_cache(None, stored.dynamic_hex);
        let wallpaper = openmouse_gpui::theme::cached_dynamic_accent();

        let (handle, view) = open_window(options, cx, |window, cx| {
            cx.new(|cx| AppView::build(stored.theme, wallpaper, window, cx))
        })
        .expect("failed to open main window");
        // Development aid: `OPENMOUSE_START_PAGE=updates|games|settings|supported`
        // opens straight on that page (handy for profiling and screenshots).
        if let Some(page) = std::env::var("OPENMOUSE_START_PAGE").ok().and_then(|name| match name.as_str() {
            "updates" | "whatsnew" => Some(openmouse_gpui::app::Page::Updates),
            "about" | "credits" => Some(openmouse_gpui::app::Page::About),
            "games" => Some(openmouse_gpui::app::Page::Games),
            "settings" => Some(openmouse_gpui::app::Page::Settings),
            "supported" => Some(openmouse_gpui::app::Page::Supported),
            _ => None,
        }) {
            view.update(cx, |view, cx| view.set_page(page, cx));
        }
        // Closing the window hides it to the tray icon (where there is one).
        let has_tray = openmouse_gpui::tray::install(cx, handle);
        if has_tray {
            view.read(cx).refresh_tray_battery();
        }
        // Drains wakes queued since the listener opened, then keeps serving.
        // Runs after this closure returns, so an autostart's hide below comes
        // first and an explicit launch during startup still shows the window.
        cx.spawn(async move |cx| {
            use futures::StreamExt as _;
            while wakes.next().await.is_some() {
                let _ = cx.update_window(handle, |_, window, _| openmouse_gpui::tray::show(window));
            }
        })
        .detach();
        // Started by the OS at login (see autostart.rs): stay out of the way,
        // in the tray if there is one, else minimized.
        if openmouse_gpui::autostart::launched_by_os() {
            let _ = cx.update_window(handle, |_, window, _| {
                if has_tray {
                    openmouse_gpui::tray::hide(window);
                } else {
                    window.minimize_window();
                }
            });
            // A window that never became active reports no deactivation, so
            // say so here or the background scans would stay at full rate.
            openmouse_gpui::activity::ACTIVITY.set_active(false);
        } else {
            cx.activate(true);
        }
        // Apply the theme AFTER the window exists: `Theme::change/update`
        // inside the build closure runs mid-construction and poisoned first
        // render (missing titlebar, voided components).
        let theme = stored.theme;
        let vibrancy = stored.dynamic_vibrancy;
        // Surface alpha belongs to theme colors, never the whole native window.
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
                openmouse_gpui::theme::apply_custom_theme(
                    css,
                    stored.window_opacity / 100.0,
                    Some(window),
                    cx,
                );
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
        // Live Dynamic: 2s wallpaper-signature poll, resample + repaint on
        // change (mirrors `startDynamicAccentWatcher`). Focus-triggered
        // checks ride on the same path via GPUI's window focus events.
        openmouse_gpui::theme::spawn_wallpaper_watcher(cx, &view, &handle);
        // Startup + 6-hour background check for a newer release (check +
        // notify only — no download/install yet).
        openmouse_gpui::update_check::spawn_update_watcher(cx, &view);
        // Game art prefetch: download missing covers on the background
        // executor (curl, 20s/file cap), then notify so cards repaint from
        // letter tiles to art. Non-fatal.
        {
            let view_weak = view.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .spawn(async {
                        let games = openmouse_gpui::games::load_catalog();
                        openmouse_gpui::games::prefetch_art(&games);
                    })
                    .await;
                let _ = view_weak.update(cx, |_, cx| {
                    cx.notify();
                });
            })
            .detach();
        }
        // Startup Dynamic sample: resample off-thread and repaint on landing
        // (covers cold start with no cache, not just wallpaper *changes*).
        if stored.theme == openmouse_gpui::theme::ThemeChoice::Dynamic {
            let view_weak = view.downgrade();
            let handle_copy = handle;
            cx.spawn(async move |cx| {
                let accent = cx
                    .background_executor()
                    .spawn(async { openmouse_gpui::theme::dynamic_accent() })
                    .await;
                if let Some(accent) = accent {
                    let _ = view_weak.update(cx, |view, cx| {
                        view.note_wallpaper_sample(accent, handle_copy, cx);
                    });
                }
            })
            .detach();
        }
    });
}
