use crate::state::AppState;
use crate::theme::{META, MICRO};
use openmouse_protocol::{ControlSpec, DeviceReadout};
use rune::{El, col, row, text};
use rune_kit::{Accordion, AccordionItem, Button, ButtonVariant, Callout, CalloutVariant, Kit};
use std::collections::HashSet;

pub fn is_open(s: &AppState, id: &str) -> bool {
    s.settings.expand_advanced_editors || s.advanced.expanded_sections.contains(id)
}

fn toggle_sec(st: &mut AppState, id: &str) {
    if st.advanced.expanded_sections.contains(id) {
        st.advanced.expanded_sections.remove(id);
    } else {
        st.advanced.expanded_sections.insert(id.to_string());
    }
}

/// Section grouping for spec-driven Advanced rows. A row renders only when the
/// connected device actually exposes that control ID, so future drivers that
/// ship e.g. `motion_sync` or `tmr_actuation` get their UI automatically,
/// with the spec's own current value, min/max/step, and unit — no drift
/// between the hardcoded page and hardware truth.
const SECTIONS: &[(&str, &str, &[&str])] = &[
    (
        "rf",
        "RF, Receiver & Power",
        &["dongle_led", "sleep_seconds", "sleep_timeout", "x.shark.deep_sleep", "deep_sleep"],
    ),
    (
        "sensor",
        "Sensor Processing & Optics",
        &["motion_sync", "angle_snap", "angle_snapping", "ripple_control", "competitive_mode", "long_range", "lod", "lift_off"],
    ),
    (
        "switches",
        "Switches, Debounce & Scroll",
        &["debounce", "multiclick_filter", "egg_spdt", "left_handed", "reverse_scroll"],
    ),
    (
        "analog",
        "Analog TMR & Brand Extensions (Finalmouse / ATK / Incott / Pulsar)",
        &["tmr_actuation"],
    ),
];

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>, ro: &DeviceReadout) -> El {
    let exp = s.settings.expand_advanced_editors;

    let strip = row()
        .key("om/adv/strip")
        .w_full()
        .items_center()
        .gap(12.0)
        .py(4.0)
        .child(text(format!("Driver: {} \u{00B7} {}", ro.driver, ro.brand)).font(MICRO).color(kit.c.text_muted))
        .child(rune::el().grow(1.0))
        .child(
            Button::new(if exp { "Collapse All" } else { "Expand All" })
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.mutate_settings(|x| x.expand_advanced_editors = !x.expand_advanced_editors);
                })
                .build(kit)
                .key("om/adv/toggle_expand"),
        );

    let mut rendered: HashSet<String> = HashSet::new();
    let mut items: Vec<AccordionItem> = Vec::new();

    for (sec_id, title, ids) in SECTIONS {
        let specs: Vec<ControlSpec> = ro
            .controls
            .iter()
            .filter(|c| ids.contains(&c.id.as_str()))
            .cloned()
            .collect();
        if specs.is_empty() {
            continue;
        }
        let mut body = col().w_full().py(6.0);
        for spec in &specs {
            rendered.insert(spec.id.clone());
            body = body.child(crate::view::control::render_control(s, kit, layer, ro, spec));
        }
        let sid = sec_id.to_string();
        items.push(
            AccordionItem::new(*title)
                .expanded(is_open(s, sec_id))
                .on_toggle(move |st: &mut AppState| toggle_sec(st, &sid))
                .child(body),
        );
    }

    if let Some(spec) = ro.control("egg_8k_divider").cloned() {
        rendered.insert(spec.id.clone());
        let exp_body = if s.settings.show_experimental {
            col()
                .w_full()
                .py(6.0)
                .child(crate::view::control::render_control(s, kit, layer, ro, &spec))
        } else {
            col().w_full().px(10.0).py(8.0).child(
                Callout::new()
                    .variant(CalloutVariant::Info)
                    .title("Experimental controls hidden")
                    .description("Enable 'Experimental controls' in Settings to unlock raw 8K polling dividers and unsigned register tuning.")
                    .build(kit)
                    .key("om/adv/exp_callout"),
            )
        };
        items.push(
            AccordionItem::new("Experimental Controls")
                .expanded(is_open(s, "exp"))
                .on_toggle(|st: &mut AppState| toggle_sec(st, "exp"))
                .child(exp_body),
        );
    }

    // Catch-all: any control declaring the Advanced tab that no section above
    // claimed, so future drivers never have invisible controls here.
    let extras: Vec<ControlSpec> = ro
        .controls
        .iter()
        .filter(|c| c.tab == "Advanced" && !rendered.contains(&c.id))
        .cloned()
        .collect();
    if !extras.is_empty() {
        let mut body = col().w_full().py(6.0);
        for spec in &extras {
            body = body.child(crate::view::control::render_control(s, kit, layer, ro, spec));
        }
        items.push(
            AccordionItem::new("Advanced Controls")
                .expanded(is_open(s, "extra"))
                .on_toggle(|st: &mut AppState| toggle_sec(st, "extra"))
                .child(body),
        );
    }

    let mut root = col().key("om/adv_tab").w_full().gap(12.0).child(strip);
    if items.is_empty() {
        root = root.child(
            text("No advanced controls on this device.")
                .font(META)
                .color(kit.c.text_muted)
                .py(8.0),
        );
    } else {
        let mut acc = Accordion::new();
        for item in items {
            acc = acc.item(item);
        }
        root = root.child(acc.build(kit).key("om/adv/accordion"));
    }
    root
}
