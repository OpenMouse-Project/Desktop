use crate::state::AppState;
use crate::theme::{MONO_META, TITLE};
use crate::view::{device_tabs, dot, empty_state, micro, spec_strip, underline_tabs};
use openmouse_protocol::{ControlKind, DeviceReadout};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar};

pub fn scroll_spec() -> ScrollSpec {
    ScrollSpec { stick_bottom: false }
}


fn hero(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
    let write_label = if ro.values_verified { "Verified" } else { "Write-only" };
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
        .child(crate::view::overview_bento::hero_actions(s, kit, ro))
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



fn asleep_banner(kit: &Kit) -> El {
    row()
        .key("om/device/asleep_banner")
        .h(40.0)
        .w_full()
        .items_center()
        .gap(10.0)
        .px(2.0)
        .border_sides([1.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(dot(kit.c.warning.fg))
        .child(
            text("Mouse is sleeping \u{2014} move it to wake & sync automatically (changes apply on wake)")
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base),
        )
        .child(el().grow(1.0))
        .child(
            Button::new("Sync Now")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.send(openmouse_core::engine::EngineCmd::Refresh { quiet: false, force: true });
                })
                .build(kit)
                .key("om/device/sync_now"),
        )
}

fn asleep_empty_state(kit: &Kit, key: &str) -> El {
    let glyph = col()
        .key("om/asleep_empty/glyph")
        .size(46.0, 70.0)
        .radius(23.0)
        .border(1.5, kit.c.warning.fg)
        .items_center()
        .child(el().mt(10.0).size(3.0, 12.0).radius(1.5).fill(kit.c.warning.fg));
    col()
        .key("om/asleep_empty")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(10.0)
        .child(glyph)
        .child(
            text("Mouse is sleeping")
                .font(rune::TextStyle::new(16.0, 600.0).lh(20.0))
                .color(kit.c.text_base),
        )
        .child(
            text(format!("Receiver {key} is ready \u{2014} move or click your mouse to wake and connect automatically."))
                .font(crate::theme::META)
                .color(kit.c.text_muted)
                .wrap()
                .w(340.0),
        )
        .child(
            Button::new("Sync Now")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.send(openmouse_core::engine::EngineCmd::Refresh { quiet: false, force: true });
                })
                .build(kit)
                .key("om/asleep_empty/sync"),
        )
}

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>) -> El {
    if s.devices_mode == crate::state_extras::DevicesViewMode::HomeShelf {
        return crate::view::devices_home::view(s, kit);
    }
    let (ro, is_asleep) = match s.selected_display_readout() {
        Some((ro, asleep)) => (ro.clone(), asleep),
        None => {
            if let Some((key, _msg)) = s.selected_asleep_empty() {
                return asleep_empty_state(kit, key);
            }
            return empty_state(kit);
        }
    };
    let tab_states = device_tabs(&ro);
    let tabs: Vec<String> = tab_states.iter().map(|(t, _)| t.clone()).collect();
    let tab_disabled: Vec<bool> = tab_states.iter().map(|(_, e)| !*e).collect();
    let is_enabled_tab = |name: &str| {
        tab_states.iter().find(|(t, _)| t == name).map(|(_, e)| *e).unwrap_or(false)
    };
    let tab = if is_enabled_tab(&s.active_tab) {
        s.active_tab.clone()
    } else {
        tab_states
            .iter()
            .find(|(_, e)| *e)
            .map(|(t, _)| t.clone())
            .or_else(|| tabs.first().cloned())
            .unwrap_or_default()
    };
    let mut body = col()
        .key("om/device")
        .grow(1.0)
        .min_h(0.0)
        .h_full()
        .w_full()
        .gap(14.0)
        .child(hero(s, kit, &ro));
    if is_asleep {
        body = body.child(asleep_banner(kit));
    }
    if let Some(banner) = override_banner(s, kit, ro.key.as_str()) {
        body = body.child(banner);
    }
    if !tabs.is_empty() {
        let selected = tabs.iter().position(|t| t == &tab).unwrap_or(0);
        let actions: Vec<crate::view::TabAction> = tabs
            .iter()
            .map(|t| {
                let t = t.clone();
                Box::new(move |st: &mut AppState| st.active_tab = t.clone()) as crate::view::TabAction
            })
            .collect();
        body = body.child(underline_tabs(kit, &tabs, selected, "om/device/tabs", actions, &tab_disabled));
    }
    let has_dpi_stages = ro
        .control("dpi")
        .map(|c| matches!(c.kind, ControlKind::DpiStages { .. }))
        .unwrap_or(false);
    let content: El = if tab == "Overview" {
        crate::view::overview_bento::overview_view(s, kit, &ro)
    } else if tab == "Keyboard" {
        crate::view::keyboard_view::view(s, kit, &ro)
    } else if tab == "Macros" {
        crate::view::macro_lighting::macros_view(s, kit, &ro)
    } else if tab == "Lighting" {
        crate::view::macro_lighting::lighting_view(s, kit, layer, &ro)
    } else if tab == "Advanced" {
        crate::view::advanced_cards::view(s, kit, layer, &ro)
    } else if tab == "Diagnostics" {
        crate::view::diagnostics_tab::view(s, kit, &ro)
    } else if tab == "Buttons" {
        let has_button_spec = ro.controls.iter().any(|c| c.id.starts_with("button."));
        let picker_btn = Button::new("Command Picker & Shortcut Recorder")
            .variant(ButtonVariant::Ghost)
            .disabled(!has_button_spec)
            .on_press(|st: &mut AppState| {
                let zone = st.mouse_zone.clone().unwrap_or_else(|| "button.0".into());
                st.modal = crate::state_extras::ActiveModal::CommandPicker { target_zone: zone, category: 0 };
            })
            .build(kit)
            .key("om/buttons/open_picker");
        col().w_full().gap(12.0)
            .child(row().w_full().justify_end().child(picker_btn))
            .child(crate::view::mouse_map::view(s, kit, layer, &ro))
    } else if tab == "Sensor" && has_dpi_stages && !ro.is_keyboard {
        let stage_count = ro.control("dpi").and_then(|c| match &c.kind {
            ControlKind::DpiStages { stages, .. } => Some(stages.len()),
            _ => None,
        }).unwrap_or(4);
        let poll_hz = ro.value("polling_rate").and_then(|v| v.as_u64()).unwrap_or(1000) as u32;
        let mut perf = col().key("om/perf/wrap").w_full().gap(12.0)
            .child(crate::view::bento::bento_view(s, kit, layer, &ro));
        if let Some(warn) = crate::view::perf_extras::polling_impact_callout(kit, poll_hz) {
            perf = perf.child(warn);
        }
        if ro.controls.iter().any(|c| c.id.starts_with("dpi_color")) {
            perf = perf.child(crate::view::perf_extras::dpi_stage_colors_card(s, kit, stage_count));
        }
        if ro.control("angle_tuning").is_some() {
            perf = perf.child(crate::view::perf_extras::angle_dial_card(s, kit, ro.key.as_str()));
        }
        perf.child(crate::view::perf_extras::superstrike_and_mx_cards(s, kit, &ro))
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