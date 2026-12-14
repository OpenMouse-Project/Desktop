//! The on-screen game toast: a small always-on-top, click-through pill shown in
//! a corner of the screen the game is on, never under the menu bar, Dock or
//! taskbar. Used for profile apply/restore messages while a game has focus, so
//! it lives in its own window (the main window may be minimized or hidden).
//!
//! It must not take focus from the game: the window is opened without focus and
//! made click-through (see `native_window::configure_overlay`).

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use gpui_kit::*;

use crate::native_window::{configure_overlay, OverlayCorner};

/// Card geometry for the on-screen notification overlay.
const WIDTH: f32 = 380.0;
const HEIGHT: f32 = 68.0;
const MARGIN: f32 = 24.0;
const VISIBLE_FOR: Duration = Duration::from_secs(4);

#[derive(Clone)]
enum OverlayKind {
    Message { text: String, error: bool },
    Battery { device: String, percent: u8 },
    Charged { device: String },
}

struct OverlayView {
    kind: OverlayKind,
}

impl Render for OverlayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let style = crate::theme::active_style();

        let (icon, accent, title, subtitle, badge): (IconName, Hsla, String, Option<String>, Option<String>) =
            match &self.kind {
                OverlayKind::Message { text, error } => {
                    let accent = if *error { cx.theme().danger } else { cx.theme().primary };
                    (IconName::Bell, accent, text.clone(), None, None)
                }
                OverlayKind::Battery { device, percent } => {
                    let critical = *percent <= 15;
                    let accent: Hsla = if critical { cx.theme().danger } else { cx.theme().warning };
                    let heading = if critical { "Critical battery" } else { "Low battery" };
                    let hint = if critical { "Plug in now" } else { "Plug in soon" };
                    (
                        IconName::BatteryLow,
                        accent,
                        heading.to_string(),
                        Some(format!("{device} · {hint}")),
                        Some(format!("{percent}%")),
                    )
                }
                OverlayKind::Charged { device } => (
                    IconName::BatteryFull,
                    rgb(0x22c55e).into(),
                    "Fully charged".to_string(),
                    Some(format!("{device} · Ready to unplug")),
                    Some("100%".to_string()),
                ),
            };

        let icon_tile = div()
            .flex_none()
            .size(px(36.))
            .rounded(style.radius_md())
            .bg(Hsla { a: 0.16, ..accent })
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(18.)).text_color(accent));

        let text_col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(title))
            .children(subtitle.map(|sub| div().text_xs().text_color(muted).truncate().child(sub)));

        let pill = badge.map(|label| {
            div()
                .flex_none()
                .px_2p5()
                .py_1()
                .rounded(style.radius_sm())
                .bg(Hsla { a: 0.16, ..accent })
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(accent)
                .child(label)
        });

        // Match Windows 11's native 8px DWM popup corner radius so no outer
        // corner halo peeks out behind the card. Use a flat row with generous
        // right padding so the trailing badge never clips against the DWM frame.
        div()
            .size_full()
            .font_family(cx.theme().font_family.clone())
            .rounded(px(8.))
            .overflow_hidden()
            .bg(style.card_bg.unwrap_or(cx.theme().sidebar))
            .border_l(px(3.))
            .border_color(accent)
            .pl_3()
            .pr_6()
            .py_2()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .child(icon_tile)
            .child(text_col)
            .children(pill)
    }
}

/// Shows `text` in the overlay, replacing any message still up, and removes it
/// after a few seconds. Returns the window so the caller can replace it later.
pub fn show(
    cx: &mut App,
    previous: Option<AnyWindowHandle>,
    text: String,
    error: bool,
    corner: OverlayCorner,
) -> Option<AnyWindowHandle> {
    show_kind(cx, previous, OverlayKind::Message { text, error }, corner)
}

/// Shows a structured low/critical battery alert naming the mouse and its
/// remaining percentage.
pub fn show_battery(
    cx: &mut App,
    previous: Option<AnyWindowHandle>,
    device: String,
    percent: u8,
    corner: OverlayCorner,
) -> Option<AnyWindowHandle> {
    show_kind(cx, previous, OverlayKind::Battery { device, percent }, corner)
}

pub fn show_charged(
    cx: &mut App,
    previous: Option<AnyWindowHandle>,
    device: String,
    corner: OverlayCorner,
) -> Option<AnyWindowHandle> {
    show_kind(cx, previous, OverlayKind::Charged { device }, corner)
}

fn show_kind(
    cx: &mut App,
    previous: Option<AnyWindowHandle>,
    kind: OverlayKind,
    corner: OverlayCorner,
) -> Option<AnyWindowHandle> {
    if let Some(old) = previous {
        let _ = old.update(cx, |_, window, _| window.remove_window());
    }

    // Off macOS the position comes from the display's visible bounds (which
    // exclude the taskbar); on macOS `configure_overlay` places it after opening.
    let origin = cx
        .primary_display()
        .map(|display| {
            let area = display.visible_bounds();
            let (w, h) = (px(WIDTH), px(HEIGHT));
            let m = px(MARGIN);
            let x = match corner {
                OverlayCorner::TopLeft | OverlayCorner::BottomLeft => area.origin.x + m,
                _ => area.origin.x + area.size.width - w - m,
            };
            let y = match corner {
                OverlayCorner::TopLeft | OverlayCorner::TopRight => area.origin.y + m,
                _ => area.origin.y + area.size.height - h - m,
            };
            point(x, y)
        })
        .unwrap_or_else(|| point(px(MARGIN), px(MARGIN)));

    let make_options = |window_kind: WindowKind| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin,
            size: size(px(WIDTH), px(HEIGHT)),
        })),
        titlebar: None,
        focus: false,
        show: true,
        kind: window_kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("app.openmouse.desktop.notification".to_string()),
        ..Default::default()
    };

    // On Wayland, regular xdg_toplevel/PopUp windows ignore client-set origin
    // coordinates and get centered by the compositor. Use wlr-layer-shell when
    // supported (KDE Plasma, Hyprland, Sway, Cosmic, etc.) so the toast anchors
    // cleanly to the chosen corner without a titlebar or stealing focus, and
    // fall back to PopUp on X11 or GNOME Wayland.
    #[cfg(target_os = "linux")]
    let handle = {
        let anchor = match corner {
            OverlayCorner::TopLeft => layer_shell::Anchor::TOP | layer_shell::Anchor::LEFT,
            OverlayCorner::TopRight => layer_shell::Anchor::TOP | layer_shell::Anchor::RIGHT,
            OverlayCorner::BottomLeft => layer_shell::Anchor::BOTTOM | layer_shell::Anchor::LEFT,
            OverlayCorner::BottomRight => layer_shell::Anchor::BOTTOM | layer_shell::Anchor::RIGHT,
        };
        let m = px(MARGIN);
        let layer_options = make_options(WindowKind::LayerShell(layer_shell::LayerShellOptions {
            namespace: "app.openmouse.desktop.notification".to_string(),
            layer: layer_shell::Layer::Overlay,
            anchor,
            margin: Some((m, m, m, m)),
            keyboard_interactivity: layer_shell::KeyboardInteractivity::None,
            ..Default::default()
        }));
        let layer_kind = kind.clone();
        cx.open_window(layer_options, move |window, cx| {
            window.set_window_title("OpenMouse Notification");
            cx.new(|_| OverlayView { kind: layer_kind })
        })
        .or_else(|_| {
            cx.open_window(make_options(WindowKind::PopUp), move |window, cx| {
                window.set_window_title("OpenMouse Notification");
                cx.new(|_| OverlayView { kind })
            })
        })
        .ok()?
    };

    #[cfg(not(target_os = "linux"))]
    let handle = cx
        .open_window(make_options(WindowKind::PopUp), move |window, cx| {
            window.set_window_title("OpenMouse Notification");
            cx.new(|_| OverlayView { kind })
        })
        .ok()?;
    configure_overlay(WIDTH as f64, HEIGHT as f64, corner, MARGIN as f64);
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hwnd = handle
            .update(cx, |_, window, _| match HasWindowHandle::window_handle(&*window).map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
                _ => None,
            })
            .ok()
            .flatten();
        if let Some(hwnd) = hwnd {
            // Defer SetWindowPos out of the active App RefCell borrow: on
            // Windows, SetWindowPos synchronously re-enters GPUI's WndProc
            // (WM_WINDOWPOSCHANGED / WM_SIZE), which panics with
            // "RefCell already borrowed" when called inside `update_entity`.
            cx.spawn(async move |_| {
                crate::native_window::configure_overlay_hwnd(
                    hwnd,
                    WIDTH as f64,
                    HEIGHT as f64,
                    corner,
                    MARGIN as f64,
                );
            })
            .detach();
        }
    }

    let any: AnyWindowHandle = handle.into();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(VISIBLE_FOR).await;
        let _ = any.update(cx, |_, window, _| window.remove_window());
    })
    .detach();
    Some(any)
}
