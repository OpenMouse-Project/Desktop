use crate::state::AppState;
use crate::theme::{HERO, MONO_META, TITLE};
use crate::view::{dot, empty_state, micro, spec_strip, underline_tabs};
use openmouse_protocol::{ControlKind, DeviceReadout};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, RollingText, ScrollBar};

pub fn scroll_spec() -> ScrollSpec {
    ScrollSpec { stick_bottom: false }
}


fn kpi_column(kit: &Kit, label: &str, value: &str, key: &str) -> El {
    col()
        .key(key.to_string())
        .min_w(0.0)
        .items_end()
        .gap(2.0)
        .child(
            RollingText::new(format!("{key}/num"), value.to_string())
                .font(HERO)
                .color(kit.c.text_base)
                .trailing()
                .build(kit)
                .ride_trailing(),
        )
        .child(text(label.to_uppercase()).font(MICRO_FIX).color(kit.c.text_muted))
}

// 10pt uppercase KPI caption (micro headers are 10.5pt; KPIs sit at 10pt per blueprint).
const MICRO_FIX: rune::TextStyle = rune::TextStyle::new(10.0, 600.0).lh(13.0).tracking(0.9);

fn hero(kit: &Kit, ro: &DeviceReadout) -> El {
    let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
    let write_label = if ro.values_verified { "Verified" } else { "Write-only" };
    let dpi = ro
        .control("dpi")
        .and_then(|c| match &c.kind {
            ControlKind::DpiStages { stages, active, .. } => stages.get(*active).map(|s| s.dpi.to_string()),
            _ => None,
        })
        .or_else(|| ro.value("dpi").and_then(|v| v.as_f64()).map(|d| format!("{d:.0}")));
    let dpi = dpi.unwrap_or_else(|| "-".to_string());
    let hz = ro.value("polling_rate").and_then(|v| v.as_f64()).map(|h| format!("{h:.0} Hz")).unwrap_or_else(|| "-".to_string());
    let batt = ro.battery_pct.map(|b| format!("{b}%")).unwrap_or_else(|| "Wired".to_string());
    row()
        .key("om/header")
        .w_full()
        .items_center()
        .gap(16.0)
        .child(
            col()
                .key("om/header/title")
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(ro.name.clone()).font(TITLE).color(kit.c.text_base).truncate())
                .child(
                    text(format!("{vid:04x}:{pid:04x} \u{00B7} {} \u{00B7} {write_label}", ro.driver))
                        .font(MONO_META)
                        .color(kit.c.text_muted),
                ),
        )
        .child(kpi_column(kit, "DPI", &dpi, "om/kpi/dpi"))
        .child(kpi_column(kit, "Polling", &hz, "om/kpi/polling"))
        .child(kpi_column(kit, "Battery", &batt, "om/kpi/battery"))
}

fn override_banner(s: &AppState, kit: &Kit, device_key: &str) -> Option<El> {
    let game = s
        .profiles
        .store
        .iter()
        .find(|(g, devices)| devices.contains_key(device_key) && s.profiles.overrides.contains(&format!("{g}|{device_key}")))
        .map(|(g, _)| g.clone())?;
    let g2 = game.clone();
    let dk = device_key.to_string();
    Some(
        row()
            .key("om/device/override_banner")
            .h(40.0)
            .w_full()
            .items_center()
            .gap(10.0)
            .px(2.0)
            .border_sides([1.0, 0.0, 1.0, 0.0], kit.c.border_weak)
            .child(dot(kit.c.warning.fg))
            .child(
                text(format!("Active override: {game} \u{2014} edits apply to this profile, not hardware"))
                    .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                    .color(kit.c.text_base),
            )
            .child(el().grow(1.0))
            .child(
                Button::new("Release Override")
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |st: &mut AppState| {
                        st.send(openmouse_core::engine::EngineCmd::SetProfileOverride {
                            game: g2.clone(),
                            device_key: dk.clone(),
                            overridden: false,
                        });
                    })
                    .build(kit)
                    .key("om/device/release_override"),
            ),
    )
}



pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>) -> El {
    let Some(ro) = s.selected_readout() else {
        return empty_state(kit);
    };
    let ro = ro.clone();
    let tab = if ro.tabs.iter().any(|t| t == &s.active_tab) {
        s.active_tab.clone()
    } else {
        ro.tabs.first().cloned().unwrap_or_default()
    };
    let mut body = col()
        .key("om/device")
        .grow(1.0)
        .min_h(0.0)
        .h_full()
        .w_full()
        .gap(14.0)
        .child(hero(kit, &ro));
    if let Some(banner) = override_banner(s, kit, ro.key.as_str()) {
        body = body.child(banner);
    }
    if !ro.tabs.is_empty() {
        let labels = ro.tabs.clone();
        let selected = labels.iter().position(|t| t == &tab).unwrap_or(0);
        let actions: Vec<crate::view::TabAction> = labels
            .iter()
            .map(|t| {
                let t = t.clone();
                Box::new(move |st: &mut AppState| st.active_tab = t.clone()) as crate::view::TabAction
            })
            .collect();
        body = body.child(underline_tabs(kit, &labels, selected, "om/device/tabs", actions));
    }
    let has_dpi_stages = ro
        .control("dpi")
        .map(|c| matches!(c.kind, ControlKind::DpiStages { .. }))
        .unwrap_or(false);
    let content: El = if tab == "Buttons" {
        crate::view::mouse_map::view(s, kit, layer, &ro)
    } else if tab == "Sensor" && has_dpi_stages && !ro.is_keyboard {
        crate::view::bento::bento_view(s, kit, layer, &ro)
    } else {
        let mut list = col().key(format!("om/device/tab/{tab}")).w_full();
        if tab == "Device" {
            list = list
                .child(spec_strip(kit, &ro))
                .child(col().pt(16.0).pb(6.0).child(micro(kit, "Power & Maintenance")));
        }
        for spec in ro.controls.iter().filter(|c| c.tab == tab) {
            list = list.child(crate::view::control::render_control(s, kit, layer, &ro, spec));
        }
        list
    };
    body.child(
        col()
            .key("om/device/scroll_content")
            .min_h(0.0)
            .child(content)
            .key("om/device/scroll")
            .grow(1.0)
            .min_h(0.0)
            .scroll(scroll_spec())
            .scroll_bar(kit),
    )
}