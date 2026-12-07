//! Generic device-control rendering: one `ControlSpec` -> one inspector row.
//! Extracted from `device.rs` (400-line guardrail); behavior unchanged.

use crate::state::AppState;
use crate::theme::{META, MONO_META};
use openmouse_protocol::{ControlKind, ControlSpec, DeviceReadout};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Select, Slider, Switch, TextInput};
use serde_json::{Value, json};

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

pub fn render_control(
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
    let effective_current = s
        .optimistic_value(&key, &control_id)
        .or_else(|| {
            s.staged_writes
                .iter()
                .rev()
                .find(|(k, c, _)| k == &key && c == &control_id)
                .map(|(_, _, v)| v)
        })
        .unwrap_or(&spec.current);
    let body: El = match &spec.kind {
        ControlKind::Choice => {
            let labels: Vec<String> = spec.options.iter().map(|o| o.label.clone()).collect();
            let selected = spec.options.iter().position(|o| &o.value == effective_current);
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
            let current = effective_current.as_bool().unwrap_or(false);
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
            let current = effective_current.as_f64().unwrap_or(min) as f32;
            let k2 = key.clone();
            let c2 = control_id.clone();
            let mut slider = Slider::new(scoped.clone(), current)
                .label(label.clone())
                .hide_label()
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
            let value = fmt_value(effective_current, &spec.unit);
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
