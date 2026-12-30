//! `cargo run --example overlay_demo -- [corner] [error|battery|critical|charged|level] [dark|oled|light]`
//! shows only the game overlay toast for a few seconds, so its placement and look can be checked on their own.
use gpui_kit::*;
use openmouse_gpui::{native_window::OverlayCorner, overlay, theme::{self, ThemeChoice}};

fn main() {
    let arg = |i: usize| std::env::args().nth(i).unwrap_or_default();
    let corner = OverlayCorner::parse(&arg(1));
    let kind = arg(2);
    let choice = match arg(3).as_str() {
        "dark" => ThemeChoice::Dark,
        "oled" => ThemeChoice::Oled,
        "light" => ThemeChoice::Light,
        _ => ThemeChoice::Dynamic,
    };
    application().with_assets(assets::AllAssets).run(move |cx| {
        init(cx);
        // Dynamic unless a theme is named, with the accent the app last saved
        // (sampling the wallpaper takes seconds).
        let accent = openmouse_gpui::settings::Settings::load().dynamic_hex;
        theme::apply_choice(choice, accent, 100.0, 1.0, None, None, cx);
        let device = "PRO X3 SUPERSTRIKE".to_string();
        match kind.as_str() {
            "battery" => overlay::show_battery(cx, None, device, 18, corner),
            "critical" => overlay::show_battery(cx, None, device, 9, corner),
            "charged" => overlay::show_charged(cx, None, device, 100, corner),
            "level" => overlay::show_charged(cx, None, device, 80, corner),
            "error" => overlay::show(cx, None, "Couldn't apply \"Counter-Strike 2\" profile. The mouse is asleep.".to_string(), true, corner),
            _ => overlay::show(cx, None, "Applied \"Counter-Strike 2\" profile - 800 DPI, 1000 Hz.".to_string(), false, corner),
        };
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(9)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
