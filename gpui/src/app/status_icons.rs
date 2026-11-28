//! How a device is connected and how full its battery is, as small pictures.

use super::*;

/// At or below these, the battery is shown as a warning, then as nearly empty.
const LOW: f64 = 40.0;
const CRITICAL: f64 = 20.0;
const BODY_W: f32 = 40.0;
const BODY_H: f32 = 18.0;

/// A battery filled to its level, with the percentage across it.
pub(super) fn battery(percent: f64, charging: bool, cx: &App) -> Div {
    let percent = percent.clamp(0.0, 100.0);
    let dark = cx.theme().background.l < 0.5;
    let colour: Hsla = rgb(if !charging && percent <= CRITICAL {
        0xd9423f
    } else if !charging && percent <= LOW {
        0xb87708
    } else {
        0x2e9b57
    })
    .into();
    // White reads on the solid fill and on its dim track; a light theme gets a
    // paler fill so that dark text does.
    let fill = Hsla { a: if dark { 1.0 } else { 0.45 }, ..colour };
    let text = if dark { gpui_kit::white() } else { cx.theme().foreground };
    h_flex()
        .items_center()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .gap(px(1.))
                .child(
                    div()
                        .relative()
                        .w(px(BODY_W))
                        .h(px(BODY_H))
                        .rounded(px(5.))
                        .overflow_hidden()
                        .bg(Hsla { a: if dark { 0.32 } else { 0.16 }, ..colour })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(px(BODY_W * percent as f32 / 100.0))
                                .bg(fill),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.))
                                .line_height(px(BODY_H))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text)
                                .child(format!("{percent:.0}")),
                        ),
                )
                // The terminal on the end, filled only when the battery is.
                .child(div().w(px(2.)).h(px(7.)).rounded_r(px(2.)).bg(if percent >= 99.0 {
                    fill
                } else {
                    Hsla { a: 0.45, ..colour }
                })),
        )
        .child(div().text_xs().child("%"))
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
