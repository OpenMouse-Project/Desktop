//! How a device is connected and how full its battery is, as small pictures.

use super::*;

/// At or below these, the battery is shown as a warning, then as nearly empty.
const LOW: f64 = 40.0;
const CRITICAL: f64 = 20.0;

/// The battery as a tinted pill: a symbol for roughly how full, then the figure.
pub(super) fn battery(percent: f64, charging: bool, cx: &App) -> Div {
    let percent = percent.clamp(0.0, 100.0);
    let (icon, on_dark, on_light) = if charging {
        (IconName::BatteryCharging, 0x4ade80, 0x15803d)
    } else if percent <= CRITICAL {
        (IconName::BatteryLow, 0xf87171, 0xb91c1c)
    } else if percent <= LOW {
        (IconName::BatteryLow, 0xfbbf24, 0xa16207)
    } else if percent <= 75.0 {
        (IconName::BatteryMedium, 0x4ade80, 0x15803d)
    } else {
        (IconName::BatteryFull, 0x4ade80, 0x15803d)
    };
    // Bright ink on a dark theme, deep ink on a light one.
    let ink: Hsla = rgb(if cx.theme().background.l < 0.5 { on_dark } else { on_light }).into();
    h_flex()
        .items_center()
        .gap_1p5()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(Hsla { a: 0.14, ..ink })
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .child(Icon::new(icon).size(px(15.)).text_color(ink))
        .child(format!("{percent:.0}%"))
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
        .child(crate::i18n::lookup(kind).map(str::to_string).unwrap_or_else(|| kind.to_string()))
}
