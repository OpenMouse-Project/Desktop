//! How a device is connected and how full its battery is, as small pictures.

use super::*;

/// At or below these, the battery is shown as a warning, then as nearly empty.
const LOW: f64 = 40.0;
const CRITICAL: f64 = 20.0;
const BODY_W: f32 = 44.0;
const BODY_H: f32 = 20.0;

/// A battery outline filled to its level, with the percentage inside.
pub(super) fn battery(percent: f64, charging: bool, cx: &App) -> Div {
    let percent = percent.clamp(0.0, 100.0);
    let colour = if charging {
        cx.theme().primary
    } else if percent <= CRITICAL {
        cx.theme().danger
    } else if percent <= LOW {
        rgb(0xf5a524).into()
    } else {
        cx.theme().primary
    };
    let low = !charging && percent <= LOW;
    h_flex()
        .items_center()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .child(
                    div()
                        .relative()
                        .w(px(BODY_W))
                        .h(px(BODY_H))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(if low { colour } else { cx.theme().muted_foreground })
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .top(px(1.))
                                .bottom(px(1.))
                                .left(px(1.))
                                .w(px(((BODY_W - 4.0) * percent as f32 / 100.0).max(0.0)))
                                .rounded(px(3.))
                                .bg(Hsla { a: if low { 0.55 } else { 0.35 }, ..colour }),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .left(px(0.))
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().foreground)
                                .child(format!("{percent:.0}%")),
                        ),
                )
                // The terminal on the end.
                .child(
                    div()
                        .w(px(3.))
                        .h(px(8.))
                        .rounded_r(px(2.))
                        .bg(if low { colour } else { cx.theme().muted_foreground }),
                ),
        )
        .children(charging.then(|| Icon::new(IconName::Zap).size(px(14.)).text_color(colour)))
}

/// The link, as an icon and its name. `kind` is what the driver reports.
pub(super) fn connection(kind: &str, cx: &App) -> Div {
    let lower = kind.to_ascii_lowercase();
    let icon = if lower.contains("bluetooth") {
        IconName::Bluetooth
    } else if lower.contains("wireless") {
        IconName::Wifi
    } else {
        IconName::Cable
    };
    h_flex()
        .items_center()
        .gap_1()
        .child(Icon::new(icon).size(px(14.)).text_color(cx.theme().muted_foreground))
        .child(kind.to_string())
}
