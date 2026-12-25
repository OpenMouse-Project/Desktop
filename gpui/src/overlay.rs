//! The on-screen game toast: a small always-on-top, click-through card shown in
//! a corner of the screen the game is on, never under the menu bar, Dock or
//! taskbar. Used for profile apply/restore messages while a game has focus, so
//! it lives in its own window (the main window may be minimized or hidden).
//!
//! It must not take focus from the game: the window is opened without focus and
//! made click-through (see `native_window::configure_overlay`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName};
use gpui_kit::*;

use crate::app::ascii::{ascii_grid, ascii_rows_at, paint_ascii_rows, shape_ascii_rows, ShapedAsciiRow};
use crate::app::widgets::accent_badge;
use crate::i18n::t;
use crate::marketplace::{AsciiOrigin, AsciiPattern, AsciiThemeConfig};
use crate::native_window::{configure_overlay, OverlayCorner};

/// Card geometry for the on-screen notification overlay.
const EDGE: f32 = 24.0;
const WIDTH: f32 = 380.0 + EDGE;
const HEIGHT: f32 = 68.0 + EDGE;
const MARGIN: f32 = 0.0;
const ENTER: Duration = Duration::from_millis(380);
const EXIT: Duration = Duration::from_millis(300);
const VISIBLE_FOR: Duration = Duration::from_secs(4);
const SWEEP: Duration = Duration::from_millis(520);
const TICK: Duration = Duration::from_millis(125);

#[derive(Clone)]
enum OverlayKind {
    Message { text: String, error: bool },
    Battery { device: String, percent: u8 },
    Charged { device: String },
    Dpi { device: Option<String>, dpi: Option<u32>, stage: Option<u32> },
}

struct OverlayView {
    kind: OverlayKind,
    corner: OverlayCorner,
    opened: Instant,
    field: Option<((u32, Size<Pixels>), Arc<Vec<ShapedAsciiRow>>, f32)>,
}

impl OverlayView {
    fn new(kind: OverlayKind, corner: OverlayCorner, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        })
        .detach();
        Self { kind, corner, opened: Instant::now(), field: None }
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (fg, muted, border, primary) = (theme.foreground, theme.muted_foreground, theme.border, theme.primary);
        let dark = theme.background.l < 0.5;
        let deep = |accent: Hsla, on_light: u32| if dark { accent } else { rgb(on_light).into() };
        let style = crate::theme::active_style();

        let (icon, accent, glyph, title, subtitle, percent, (pattern, scale, reach, alarm)) = match &self.kind {
            OverlayKind::Message { text, error: false } => {
                (Icon::new(IconName::Check), primary, primary, text.clone(), None, None, (AsciiPattern::Clouds, 1.0, 0.55, false))
            }
            OverlayKind::Message { text, error: true } => (
                Icon::new(IconName::CircleAlert),
                theme.danger,
                deep(theme.danger, 0xb91c1c),
                text.clone(),
                None,
                None,
                (AsciiPattern::Matrix, 0.45, 0.8, true),
            ),
            OverlayKind::Battery { device, percent } if *percent <= 15 => (
                Icon::new(IconName::BatteryLow),
                theme.danger,
                deep(theme.danger, 0xb91c1c),
                t("Critical battery").to_string(),
                Some(format!("{device} · {}", t("Plug in now"))),
                Some(*percent),
                (AsciiPattern::Rings, 0.85, 0.9, true),
            ),
            OverlayKind::Battery { device, percent } => (
                Icon::new(IconName::BatteryLow),
                theme.warning,
                deep(theme.warning, 0xa16207),
                t("Low battery").to_string(),
                Some(format!("{device} · {}", t("Plug in soon"))),
                Some(*percent),
                (AsciiPattern::Clouds, 1.0, 0.75, true),
            ),
            OverlayKind::Charged { device } => (
                Icon::new(IconName::BatteryFull),
                theme.success,
                deep(theme.success, 0x15803d),
                t("Fully charged").to_string(),
                Some(format!("{device} · {}", t("Ready to unplug"))),
                Some(100),
                (AsciiPattern::Stars, 3.0, 1.0, false),
            ),
            OverlayKind::Dpi { device, dpi, stage } => {
                let title = match (dpi, stage) {
                    (Some(dpi), _) => format!("{dpi} DPI"),
                    (None, Some(stage)) => crate::i18n::tf("DPI stage {n}", &[("n", &(stage + 1).to_string())]),
                    (None, None) => t("DPI changed").to_string(),
                };
                let icon = Icon::new(gpui_kit::assets::IconName::Gauge);
                (icon, primary, primary, title, device.clone(), None, (AsciiPattern::Clouds, 1.0, 0.55, false))
            }
        };

        let config = AsciiThemeConfig {
            enabled: style.ascii.enabled,
            pattern,
            scale,
            reach,
            origin: AsciiOrigin::TopRight,
            seed: Some(7),
            opacity: dark.then_some(if alarm { 0.12 } else { 0.09 }),
            ..Default::default()
        };
        let motion = !cx.reduce_motion();
        let elapsed = self.opened.elapsed();
        let tick = if motion { (elapsed.saturating_sub(SWEEP).as_millis() / TICK.as_millis()) as u32 } else { 0 };
        let progress = |from: Duration, span: Duration| (elapsed.saturating_sub(from).as_secs_f32() / span.as_secs_f32()).min(1.0);
        let enter = 1.0 - (1.0 - progress(Duration::ZERO, ENTER)).powi(3);
        let exit = progress(VISIBLE_FOR - EXIT, EXIT).powi(3);
        if elapsed < ENTER || elapsed + TICK > VISIBLE_FOR - EXIT {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let card_size = size(viewport.width - px(EDGE), viewport.height - px(EDGE));
        let shift = if motion { (1.0 - enter + exit) * viewport.width.as_f32() } else { 0.0 };
        let right = matches!(self.corner, OverlayCorner::TopRight | OverlayCorner::BottomRight);
        let top = matches!(self.corner, OverlayCorner::TopLeft | OverlayCorner::TopRight);
        let key = (tick, card_size);
        if self.field.as_ref().map(|f| f.0) != Some(key) {
            let grid = ascii_grid(&config, card_size, window, cx);
            let rows = ascii_rows_at(grid.cols, grid.rows, &config, tick);
            let shaped = Arc::new(shape_ascii_rows(&rows, &grid, if dark { accent } else { glyph }, 1.0, window));
            self.field = Some((key, shaped, grid.line_height));
        }
        let (_, shaped, line_height) = self.field.clone().unwrap();
        let field = div().absolute().top(px(0.)).left(px(0.)).size_full().overflow_hidden();
        let field = if motion {
            field
                .with_animation("weather-sweep", Animation::new(SWEEP), move |field, delta| {
                    field.child(paint_ascii_rows(Arc::clone(&shaped), line_height, Some(delta)))
                })
                .into_any_element()
        } else {
            field.child(paint_ascii_rows(shaped, line_height, None)).into_any_element()
        };

        let heading = div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(title);
        let heading = if subtitle.is_some() { heading.truncate() } else { heading.line_clamp(2) };
        let text_col = v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(heading)
                    .children(percent.map(|p| accent_badge(format!("{p}%"), accent, fg).flex_none())),
            )
            .children(subtitle.map(|sub| div().text_xs().text_color(muted).truncate().child(sub)));

        let card = div()
            .absolute()
            .left(px(if right { shift } else { EDGE - shift }))
            .top(px(if top { EDGE } else { 0.0 }))
            .w(card_size.width)
            .h(card_size.height)
            .opacity(if motion { 1.0 } else { enter * (1.0 - exit) })
            .font_family(cx.theme().font_family.clone())
            .rounded(px(8.))
            .overflow_hidden()
            .bg(Hsla { a: 1.0, ..style.card_bg.unwrap_or(cx.theme().sidebar) })
            .border_1()
            .border_color(border)
            .pl_4()
            .pr_6()
            .flex()
            .items_center()
            .gap_3()
            .child(field)
            .child(icon.size(px(16.)).text_color(glyph))
            .child(text_col);
        div().size_full().relative().child(card)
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

/// Shows the DPI a mouse just switched to with its own button.
pub fn show_dpi(
    cx: &mut App,
    previous: Option<AnyWindowHandle>,
    device: Option<String>,
    dpi: Option<u32>,
    stage: Option<u32>,
    corner: OverlayCorner,
) -> Option<AnyWindowHandle> {
    show_kind(cx, previous, OverlayKind::Dpi { device, dpi, stage }, corner)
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

    // Off macOS the position comes from the active window's display (falling
    // back to the primary display) so the toast opens directly on the monitor
    // the user is on — important for mixed-DPI multi-monitor setups on Windows
    // and X11/Wayland on Linux.
    let display = cx
        .active_window()
        .and_then(|handle| handle.update(cx, |_, window, cx| window.display(cx)).ok().flatten())
        .or_else(|| cx.primary_display());
    let display_id = display.as_ref().map(|d| d.id());
    let origin = display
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
        display_id,
        titlebar: None,
        focus: false,
        show: true,
        kind: window_kind,
        is_movable: false,
        is_resizable: false,
        inactive_frame_interval: None,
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
            cx.new(|cx| OverlayView::new(layer_kind, corner, cx))
        })
        .or_else(|_| {
            cx.open_window(make_options(WindowKind::PopUp), move |window, cx| {
                window.set_window_title("OpenMouse Notification");
                cx.new(|cx| OverlayView::new(kind, corner, cx))
            })
        })
        .ok()?
    };

    #[cfg(not(target_os = "linux"))]
    let handle = cx
        .open_window(make_options(WindowKind::PopUp), move |window, cx| {
            window.set_window_title("OpenMouse Notification");
            cx.new(|cx| OverlayView::new(kind, corner, cx))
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
