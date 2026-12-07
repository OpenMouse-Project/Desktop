//! Screen 1 bento grid (spec §3): DPI stage card + mouse silhouette on top,
//! PollingLayers strip + sensor/power quick-controls below.
//! Extracted from `device.rs` (400-line guardrail); behavior unchanged.

use crate::state::AppState;
use crate::theme::{META, MONO_META};
use crate::view::control::render_control;
use crate::view::micro;
use openmouse_protocol::DeviceReadout;
use rune::{El, col, el, row, text};
use rune_kit::Kit;

/// One row of the PollingLayers strip (label, value text, owns-the-rate flag).
#[derive(Debug, Clone, PartialEq)]
pub struct LayerPill {
    pub label: &'static str,
    pub value: String,
    pub owner: bool,
}

/// Derive the 4-layer polling stack from UI-visible state (the engine's
/// `PollingLayers` itself lives in core and is not exposed over the tile snapshot):
/// Baseline = the device's reported rate; Game = the active profile's polling
/// target; Focus = the 1000 Hz away-from-game cap while a game profile is active;
/// Battery = the 1000 Hz saver cap while below the saver threshold. Ownership
/// follows the restrictive priority Battery > Game > Baseline.
pub fn polling_layers(s: &AppState, ro: &DeviceReadout) -> (f64, Vec<LayerPill>) {
    let hz = ro.value("polling_rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let device_key = ro.key.as_str();
    let game_target = s.active_game.as_ref().and_then(|g| {
        s.profiles
            .get(g, device_key)
            .or_else(|| s.profiles.get(g, "*"))
            .and_then(|p| p.values.get("polling_rate").or_else(|| p.values.get("polling")))
            .and_then(|v| v.as_f64())
    });
    let battery_cap = if s.settings.battery_saver_polling
        && ro.battery_pct.map(|b| (b as i32) <= s.settings.battery_saver_threshold as i32).unwrap_or(false)
        && !ro.is_charging.unwrap_or(false)
    {
        Some(1000.0)
    } else {
        None
    };
    let focus_cap = if s.active_game.is_some() && s.settings.focus_switching {
        Some(1000.0)
    } else {
        None
    };
    let owner = if battery_cap.is_some() {
        "Battery"
    } else if game_target.is_some() {
        "Game"
    } else {
        "Baseline"
    };
    let fmt = |v: f64| format!("{v:.0} Hz");
    let pills = vec![
        LayerPill { label: "Baseline", value: fmt(hz), owner: owner == "Baseline" },
        LayerPill { label: "Game", value: game_target.map(fmt).unwrap_or_else(|| "\u{2014}".into()), owner: owner == "Game" },
        LayerPill { label: "Focus", value: focus_cap.map(|_| "\u{2264}1000 Hz".to_string()).unwrap_or_else(|| "\u{2014}".into()), owner: false },
        LayerPill { label: "Battery", value: battery_cap.map(fmt).unwrap_or_else(|| "\u{2014}".into()), owner: owner == "Battery" },
    ];
    (hz, pills)
}

fn layer_pill(kit: &Kit, pill: &LayerPill) -> El {
    el()
        .key(format!("om/bento/layer_{}", pill.label.to_lowercase()))
        .width_leads()
        .radius(4.0)
        .px(8.0)
        .py(4.0)
        .fill(if pill.owner { crate::theme::selected_fill(kit) } else { rune::Color::TRANSPARENT })
        .border(1.0, if pill.owner { crate::theme::selected_border(kit) } else { kit.c.border_weak })
        .child(
            text(format!("{} \u{00B7} {}", pill.label, pill.value))
                .font(META)
                .color(if pill.owner { kit.c.text_base } else { kit.c.text_muted }),
        )
}

fn battery_row(kit: &Kit, ro: &DeviceReadout) -> El {
    let right = match ro.battery_pct {
        Some(pct) => {
            let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
            row()
                .key("om/bento/battery_bar")
                .gap(8.0)
                .items_center()
                .child(
                    row()
                        .w(140.0)
                        .items_center()
                        .child(el().h(6.0).grow((frac * 1000.0).max(0.001)).radius(3.0).fill(kit.c.bg_accent))
                        .child(el().h(6.0).grow(((1.0 - frac) * 1000.0).max(0.001)).radius(3.0).fill(kit.c.border_weak)),
                )
                .child(text(format!("{pct}%")).font(MONO_META).color(kit.c.text_base))
        }
        None => text("Wired").font(META).color(kit.c.text_muted),
    };
    row()
        .key("om/bento/battery_row")
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .child(text("Battery").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
        .child(right)
}

/// Sensor quick-controls: only controls the active device actually exposes
/// (polling selector, debounce, LOD / motion sync / sleep, angle snap, ripple).
fn quick_controls(s: &AppState, kit: &Kit, layer: &mut Vec<El>, ro: &DeviceReadout) -> El {
    const QUICK: [&str; 10] = ["polling_rate", "debounce", "lod", "motion_sync", "sleep", "sleep_seconds", "angle_snap", "ripple_control", "x.shark.deep_sleep", "firmware"];
    let mut card = col().key("om/bento/quick_inner").w_full();
    let mut any = false;
    for spec in ro.controls.iter().filter(|c| QUICK.contains(&c.id.as_str())) {
        any = true;
        card = card.child(render_control(s, kit, layer, ro, spec));
    }
    if !any {
        card = card.child(text("No quick controls on this device").font(META).color(kit.c.text_muted).py(8.0));
    }
    card.child(battery_row(kit, ro))
}

/// Screen 1 layout (S-Class §3): full-width DPI stage hero on top, Sensor & Power
/// quick-controls below. The BUTTON MAP card and the always-on Polling Layers card
/// were removed — buttons live on the Buttons tab, and layer pills would only
/// duplicate the polling selector with dead placeholders. An Active Layer strip
/// renders inside Sensor & Power only when an override layer is configured/active.
pub fn bento_view(s: &AppState, kit: &Kit, layer: &mut Vec<El>, ro: &DeviceReadout) -> El {
    let dpi_spec = ro.control("dpi").expect("bento requires a DPI stages control").clone();
    let dpi_card = crate::view::surface_card(kit)
        .key("om/bento/dpi_card")
        .w_full()
        .child(
            col()
                .key("om/bento/dpi_inner")
                .w_full()
                .gap(8.0)
                .child(micro(kit, "DPI stages"))
                .child(crate::view::dpi_curve::view(s, kit, ro, &dpi_spec)),
        );
    let (_hz, pills) = polling_layers(s, ro);
    let override_configured = pills.iter().any(|p| p.label != "Baseline" && p.value != "\u{2014}");
    let mut quick_inner = col()
        .key("om/bento/quick_wrap")
        .w_full()
        .gap(8.0)
        .child(micro(kit, "Sensor & power"))
        .child(quick_controls(s, kit, layer, ro));
    if override_configured {
        if let Some(owner) = pills.iter().find(|p| p.owner) {
            quick_inner = quick_inner.child(
                row()
                    .key(format!("om/bento/active_{}", owner.label.to_lowercase()))
                    .transition(rune::Transition::blur_replace())
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(text("Active layer").font(META).color(kit.c.text_muted))
                    .child(layer_pill(kit, owner)),
            );
        }
    }
    let quick_card = crate::view::surface_card(kit)
        .key("om/bento/quick_card")
        .w_full()
        .child(quick_inner);
    col()
        .key("om/bento")
        .w_full()
        .gap(12.0)
        .child(dpi_card)
        .child(quick_card)
}
