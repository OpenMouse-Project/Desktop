use crate::state::AppState;
use crate::theme::{HERO, META, MONO_META, TITLE};
use crate::view::{dot, empty_state, micro, spec_strip, underline_tabs};
use openmouse_protocol::{ControlKind, ControlSpec, DeviceReadout};
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, RollingText, ScrollBar, SegmentedControl, Select, Slider, Switch, TextInput};
use serde_json::{Value, json};

pub fn scroll_spec() -> ScrollSpec {
    ScrollSpec { stick_bottom: false }
}

fn fmt_value(v: &Value, unit: &Option<String>) -> String {
    let base = match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "-".into(),
        other => other.to_string(),
    };
    match unit {
        Some(u) => format!("{base} {u}"),
        None => base,
    }
}

fn send(s: &mut AppState, key: String, control_id: String, value: Value) {
    s.send_write(&key, &control_id, value, false);
}

/// Borderless 48pt inspector row: label (+ optional muted description) left, control right,
/// separated from the next row by a 1pt hairline.
pub fn inspector_row(kit: &Kit, label: &str, desc: Option<String>, control: El) -> El {
    let mut left = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(label.to_string())
            .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
            .color(kit.c.text_base),
    );
    if let Some(d) = desc {
        left = left.child(text(d).font(META).color(kit.c.text_muted));
    }
    row()
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(left)
        .child(control)
}

fn render_control(
    s: &AppState,
    kit: &Kit,
    layer: &mut Vec<El>,
    readout: &DeviceReadout,
    spec: &ControlSpec,
) -> El {
    let key = readout.key.as_str().to_string();
    let control_id = spec.id.clone();
    let scoped = format!("om/ctrl/{control_id}");
    let label = spec.label.clone();
    let body: El = match &spec.kind {
        ControlKind::Choice => {
            let labels: Vec<String> = spec.options.iter().map(|o| o.label.clone()).collect();
            let selected = spec.options.iter().position(|o| o.value == spec.current);
            if labels.len() <= 4 && labels.iter().all(|l| l.chars().count() <= 10) {
                let options = spec.options.clone();
                let k2 = key.clone();
                let c2 = control_id.clone();
                inspector_row(
                    kit,
                    &label,
                    None,
                    SegmentedControl::new(&labels, selected)
                        .label(label.clone())
                        .on_pick(move |st: &mut AppState, idx: usize, _tx: &mut rune::Tx| {
                            if let Some(opt) = options.get(idx) {
                                send(st, k2.clone(), c2.clone(), opt.value.clone());
                            }
                        })
                        .build(kit)
                        .key(scoped.clone()),
                )
            } else {
                let options = spec.options.clone();
                let k2 = key.clone();
                let c2 = control_id.clone();
                inspector_row(
                    kit,
                    &label,
                    None,
                    Select::new(format!("{scoped}/select"), &labels)
                        .label(label.clone())
                        .current_label(selected.and_then(|i| labels.get(i).cloned()))
                        .width(200.0)
                        .on_choose(move |st: &mut AppState, chosen: &str, _tx: &mut rune::Tx| {
                            if let Some(opt) = options.iter().find(|o| o.label == chosen) {
                                send(st, k2.clone(), c2.clone(), opt.value.clone());
                            }
                        })
                        .build(kit, layer),
                )
            }
        }
        ControlKind::Toggle => {
            let current = spec.current.as_bool().unwrap_or(false);
            let k2 = key.clone();
            let c2 = control_id.clone();
            inspector_row(
                kit,
                &label,
                None,
                Switch::new(current)
                    .flat()
                    .label(label.clone())
                    .hide_label()
                    .on_toggle(move |st: &mut AppState| {
                        send(st, k2.clone(), c2.clone(), Value::Bool(!current));
                    })
                    .build(kit)
                    .key(scoped.clone()),
            )
        }
        ControlKind::DpiStages { .. } => crate::view::dpi_curve::view(s, kit, readout, spec),
        ControlKind::Number | ControlKind::Stepped => {
            let (min, max) = if spec.kind == ControlKind::Stepped && !spec.stepped_values.is_empty() {
                let lo = spec.stepped_values.iter().cloned().fold(f64::INFINITY, f64::min);
                let hi = spec.stepped_values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                (lo, hi)
            } else {
                (spec.min.unwrap_or(0.0), spec.max.unwrap_or(100.0))
            };
            let current = spec.current.as_f64().unwrap_or(min) as f32;
            let k2 = key.clone();
            let c2 = control_id.clone();
            let mut slider = Slider::new(scoped.clone(), current)
                .range(min as f32..=max as f32)
                .on_change_tx(move |st: &mut AppState, v: f32, finished: bool, tx: &mut rune::Tx| {
                    tx.instant();
                    if finished {
                        send(st, k2.clone(), c2.clone(), json!(v as f64));
                    }
                });
            if let Some(step) = spec.step {
                slider = slider.step(step as f32);
            }
            let value = fmt_value(&spec.current, &spec.unit);
            let right = row()
                .key(format!("{scoped}/row"))
                .gap(12.0)
                .items_center()
                .child(slider.build(kit))
                .child(text(value).font(MONO_META).color(kit.c.text_base));
            let row_el = inspector_row(kit, &label, spec.unit.clone(), right);
            if spec.kind == ControlKind::Stepped {
                let mut presets = row().key(format!("{scoped}/presets")).gap(6.0).justify_end().w_full().pb(8.0);
                for v in &spec.stepped_values {
                    let vv = *v;
                    let k3 = key.clone();
                    let c3 = control_id.clone();
                    presets = presets.child(
                        Button::new(format!("{vv:.0}"))
                            .on_press(move |st: &mut AppState| {
                                send(st, k3.clone(), c3.clone(), json!(vv));
                            })
                            .build(kit),
                    );
                }
                col().child(row_el).child(presets)
            } else {
                row_el
            }
        }
        ControlKind::Info => inspector_row(
            kit,
            &label,
            None,
            text(fmt_value(&spec.current, &spec.unit)).font(MONO_META).color(kit.c.text_base),
        ),
        ControlKind::Text => {
            let initial = spec.current.as_str().unwrap_or("").to_string();
            let blank = rune::TextEdit::new(initial.clone());
            let edit_ref = s.text_edits.get(&spec.id).unwrap_or(&blank);
            let k2 = key.clone();
            let k3 = key.clone();
            let c2 = control_id.clone();
            let c3 = control_id.clone();
            let edit_id = control_id.clone();
            let init2 = initial.clone();
            inspector_row(
                kit,
                &label,
                None,
                TextInput::new(edit_ref)
                    .width(Some(260.0))
                    .on_edit(move |st: &mut AppState| {
                        st.text_edits.entry(edit_id.clone()).or_insert_with(|| rune::TextEdit::new(init2.clone()))
                    })
                    .on_change(move |st: &mut AppState, _tx: &mut rune::Tx| {
                        if let Some(e) = st.text_edits.get(&c2) {
                            let text = e.text.clone();
                            send(st, k2.clone(), c2.clone(), Value::String(text));
                        }
                    })
                    .on_blur(move |st: &mut AppState, _tx: &mut rune::Tx| {
                        if let Some(e) = st.text_edits.get(&c3) {
                            let text = e.text.clone();
                            send(st, k3.clone(), c3.clone(), Value::String(text));
                        }
                    })
                    .build(kit)
                    .key(scoped.clone())
                    .label(label.clone()),
            )
        }
        ControlKind::Button | ControlKind::OpenImage => {
            let k2 = key.clone();
            let c2 = control_id.clone();
            let value = spec.current.clone();
            let danger = openmouse_core::write_safety::warning(&control_id, &spec.current, &spec.current, &readout.brand).is_some();
            let mut btn = Button::new(spec.label.clone());
            if danger {
                btn = btn.variant(ButtonVariant::Danger);
            }
            inspector_row(
                kit,
                &label,
                None,
                btn.on_press(move |st: &mut AppState| {
                    send(st, k2.clone(), c2.clone(), value.clone());
                })
                .build(kit)
                .key(scoped.clone()),
            )
        }
    };
    col().key(format!("om/ctrl/wrap/{control_id}")).child(body)
}

fn kpi_column(kit: &Kit, label: &str, value: &str, key: &str) -> El {
    col()
        .key(key.to_string())
        .items_end()
        .gap(2.0)
        .child(
            RollingText::new(format!("{key}/num"), value.to_string())
                .font(HERO)
                .color(kit.c.text_base)
                .trailing()
                .build(kit),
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
        .gap(24.0)
        .child(
            col()
                .key("om/header/title")
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(ro.name.clone()).font(TITLE).color(kit.c.text_base))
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
    let content: El = if tab == "Buttons" {
        crate::view::mouse_map::view(s, kit, layer, &ro)
    } else {
        let mut list = col().key(format!("om/device/tab/{tab}")).w_full();
        if tab == "Device" {
            list = list
                .child(spec_strip(kit, &ro))
                .child(col().pt(16.0).pb(6.0).child(micro(kit, "Power & Maintenance")));
        }
        for spec in ro.controls.iter().filter(|c| c.tab == tab) {
            list = list.child(render_control(s, kit, layer, &ro, spec));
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