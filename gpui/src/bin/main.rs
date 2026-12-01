// A release build is a GUI app: no console window behind it on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use openmouse_gpui::app::AppView;

fn main() {
    // First, so that a crash anywhere below leaves a report.
    openmouse_gpui::logging::init();
    // Headless mode for the installer: list the plugged-in supported devices
    // and exit before any window or background work starts.
    if let Some(path) = openmouse_gpui::supported_devices::requested_path() {
        openmouse_gpui::supported_devices::write(&path);
        return;
    }
    application().with_assets(assets::AllAssets).run(|cx| {
        init(cx);

        let launched_by_os = openmouse_gpui::autostart::launched_by_os();
        #[cfg(target_os = "linux")]
        let app_view = {
            let stored = openmouse_gpui::settings::Settings::load();
            openmouse_gpui::theme::seed_dynamic_cache(None, stored.dynamic_hex);
            let wallpaper = openmouse_gpui::theme::cached_dynamic_accent();
            let view = cx.new(|cx| AppView::build_headless(stored.theme, wallpaper, cx));
            spawn_background_tasks(cx, &view);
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
            Some((handle, view))
        };

        #[cfg(target_os = "linux")]
        let has_tray = install_tray(cx, initial_window.as_ref().map(|(handle, _)| *handle), app_view.clone());
        #[cfg(not(target_os = "linux"))]
        let has_tray = install_tray(cx, initial_window.as_ref().map(|(handle, _)| *handle));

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

    // Tauri parity: `decorations: false` — hide the native macOS bar so
    // Kit's custom `TitleBar` owns the top strip (drag, double-click
    // zoom, traffic lights), instead of rendering underneath it.
    // Three quarters of the screen in each direction, centered on it.
    let screen = cx.primary_display().map(|display| display.bounds().size).unwrap_or(size(px(1467.), px(960.)));
    let window_size = size(screen.width * 0.75, screen.height * 0.75);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, window_size, cx))),
        window_min_size: Some(size(px(720.), px(500.))),
        // Native compositor backdrop; scene tint supplies surface alpha.
        window_background: WindowBackgroundAppearance::Transparent,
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
    let _ = cx.update_window(handle, |_, window, cx| {
        window.set_window_title("OpenMouse Desktop");
        window.set_background_appearance(openmouse_gpui::native_window::backdrop(
            stored.panel_blur,
            stored.window_opacity,
        ));
        openmouse_gpui::theme::apply_choice(
            theme,
            wallpaper,
            vibrancy,
            stored.window_opacity / 100.0,
            stored.accent,
            Some(window),
            cx,
        );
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

fn set_start_page(view: &Entity<AppView>, cx: &mut App) {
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
