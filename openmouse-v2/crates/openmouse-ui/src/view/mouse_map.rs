use crate::state::AppState;
use crate::theme::META;
use openmouse_protocol::DeviceReadout;
use rune::{El, Shape, col, el, row, text};
use rune_kit::{Kit, Select};
use serde_json::{Value, json};

const W: f32 = 220.0;
const H: f32 = 320.0;

struct Zone {
    id: &'static str,
    short: &'static str,
    label: &'static str,
    control: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Clean ergonomic geometry: LMB (x57..107) and RMB (x113..163) are separated by a 6pt
/// center channel (107..113) with NO inner border strokes, so the MMB wheel (x103..117)
/// sits in the channel without colliding with any stroke. The DPI pill sits directly
/// below the wheel; M4/M5 capsules protrude from the left thumb contour (shell edge
/// down there is x~44, capsules span x34..54).
const ZONES: [Zone; 6] = [
    Zone { id: "lmb", short: "LMB", label: "Left click", control: "button.0", x: 57.0, y: 68.0, w: 50.0, h: 80.0 },
    Zone { id: "rmb", short: "RMB", label: "Right click", control: "button.1", x: 113.0, y: 68.0, w: 50.0, h: 80.0 },
    Zone { id: "mmb", short: "MMB", label: "Middle click", control: "button.2", x: 103.0, y: 56.0, w: 14.0, h: 40.0 },
    Zone { id: "side4", short: "M4", label: "Side 4", control: "button.3", x: 40.0, y: 150.0, w: 20.0, h: 38.0 },
    Zone { id: "side5", short: "M5", label: "Side 5", control: "button.4", x: 40.0, y: 202.0, w: 20.0, h: 38.0 },
    Zone { id: "dpi", short: "DPI", label: "DPI button", control: "dpi_active", x: 95.0, y: 104.0, w: 30.0, h: 14.0 },
];

const ACTIONS: [&str; 5] = ["Left click", "Right click", "Middle click", "DPI cycle", "Disabled"];

fn mouse_shape(kit: &Kit) -> Shape {
    // Sculpted shell: fuller dome, slight thumb bulge on the left flank (x40-42 at y128-150).
    let path = "M110 22 C 146 22 174 56 176 116 L174 230 C172 276 144 298 110 298 C76 298 46 276 44 230 L42 150 C40 132 40 128 44 116 C46 56 74 22 110 22 Z";
    Shape::new()
        .fill_svg(path, kit.c.bg_accent.alpha(0.12))
        .stroke_svg(path, 1.5, rune::LineCap::Round, kit.c.text_muted)
}

fn fmt_val(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "Unassigned".into(),
        other => other.to_string(),
    }
}

fn zone_el(kit: &Kit, s: &AppState, z: &Zone) -> El {
    let selected = s.mouse_zone.as_deref() == Some(z.id);
    let zone_id = z.id.to_string();
    let label_style = rune::TextStyle::new(8.0, 600.0).lh(10.0);
    let base = col()
        .size(z.w, z.h)
        .absolute(z.x, z.y)
        .items_center()
        .justify_center()
        .key(format!("om/mouse_map/zone_{}", z.id))
        .hover(kit.c.hover)
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
            st.mouse_zone = Some(zone_id.clone());
        });
    match z.id {
        // Scroll wheel: a filled capsule centered in the channel; label sits above it.
        "mmb" => base
            .radius(7.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.35) } else { kit.c.text_muted.alpha(0.45) }),
        // DPI pill below the wheel.
        "dpi" => base
            .radius(7.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { kit.c.layer_03 })
            .border(if selected { 1.5 } else { 1.0 }, if selected { kit.c.bg_accent } else { kit.c.border_base })
            .child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted)),
        // Main buttons: no inner border toward the center channel (zero stroke collision).
        "lmb" => base
            .radius(8.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { rune::Color::TRANSPARENT })
            .border_sides(
                if selected { [1.5, 0.0, 1.5, 1.5] } else { [1.0, 0.0, 1.0, 1.0] },
                if selected { kit.c.bg_accent } else { kit.c.border_base },
            )
            .child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted)),
        "rmb" => base
            .radius(8.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { rune::Color::TRANSPARENT })
            .border_sides(
                if selected { [1.5, 1.5, 1.5, 0.0] } else { [1.0, 1.0, 1.0, 0.0] },
                if selected { kit.c.bg_accent } else { kit.c.border_base },
            )
            .child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted)),
        // Sculpted thumb capsules on the left contour.
        _ => base
            .radius(10.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { rune::Color::TRANSPARENT })
            .border(if selected { 1.5 } else { 1.0 }, if selected { kit.c.bg_accent } else { kit.c.border_base })
            .child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted)),
    }
}

/// A zone exists only when the device actually exposes its control.
fn zone_present(readout: &DeviceReadout, z: &Zone) -> bool {
    let cid = if z.control == "dpi_active" { "dpi" } else { z.control };
    readout.control(cid).is_some()
}

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>, readout: &DeviceReadout) -> El {
    let device_key = readout.key.as_str().to_string();
    let mut stack = el()
        .key("om/mouse_map")
        .size(W, H)
        .child(rune::canvas(mouse_shape(kit)).size(W, H).key("om/mouse_map/shape"));
    for z in &ZONES {
        if zone_present(readout, z) {
            stack = stack.child(zone_el(kit, s, z));
        }
    }
    // MMB caption above the wheel (inside the dome, clear of every zone rect).
    if zone_present(readout, &ZONES[2]) {
        stack = stack.child(
        el()
            .key("om/mouse_map/zone_mmb_label")
            .absolute(95.0, 42.0)
            .child(
                row()
                    .w(30.0)
                    .justify_center()
                    .child(text("MMB").font(rune::TextStyle::new(8.0, 600.0).lh(10.0)).color(kit.c.text_muted)),
            ),
    );
    }

    // Hairline binding table: zone | current action | inline remap Select.
    let mut side = col()
        .key("om/mouse_map_side")
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .child(
            text("Click a button zone to remap.")
                .font(META)
                .color(kit.c.text_muted)
                .pb(10.0),
        );
    for z in &ZONES {
        if !zone_present(readout, z) {
            side = side.child(
                row()
                    .key(format!("om/mouse_map/bind_{}", z.id))
                    .h(48.0)
                    .w_full()
                    .items_center()
                    .gap(16.0)
                    .px(2.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
                    .child(
                        col()
                            .w(130.0)
                            .gap(2.0)
                            .child(text(z.label.to_string()).font(rune::TextStyle::new(13.0, 500.0).lh(16.0)).color(kit.c.text_base))
                            .child(text(z.control.to_string()).font(META).color(kit.c.text_muted)),
                    )
                    .child(text("Unsupported").font(META).color(kit.c.text_faint)),
            );
            continue;
        }
        let selected = s.mouse_zone.as_deref() == Some(z.id);
        let current = readout.value(z.control).cloned().unwrap_or(Value::Null);
        let current_label = if z.control == "dpi_active" {
            current.as_u64().map(|i| format!("S{}", i + 1)).unwrap_or_else(|| "Unassigned".to_string())
        } else {
            fmt_val(&current)
        };
        let sel_el = if z.control == "dpi_active" {
            let stages: Vec<u32> = readout
                .control("dpi")
                .and_then(|c| match &c.kind {
                    openmouse_protocol::ControlKind::DpiStages { stages, .. } => Some(stages.iter().map(|s| s.dpi).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            let labels: Vec<String> = stages.iter().enumerate().map(|(i, d)| format!("S{} {d}", i + 1)).collect();
            let active_label = readout.control("dpi").and_then(|c| match &c.kind {
                openmouse_protocol::ControlKind::DpiStages { stages, active, .. } => {
                    stages.get(*active).map(|s| format!("S{} {}", active + 1, s.dpi))
                }
                _ => None,
            });
            let cur = current.as_u64().and_then(|i| labels.get(i as usize).cloned()).or(active_label);
            let dk = device_key.clone();
            let cid = z.control.to_string();
            let stages2 = stages.clone();
            Select::new(format!("om/mouse_map/select_{}", z.id), &labels)
                .current_label(cur)
                .width(170.0)
                .on_choose(move |st: &mut AppState, chosen: &str, _tx: &mut rune::Tx| {
                    if let Some(pos) = stages2.iter().position(|d| chosen.ends_with(&d.to_string())) {
                        st.send_write(&dk, &cid, json!(pos as u64), false);
                    }
                })
                .build(kit, layer)
        } else {
            let labels: Vec<String> = ACTIONS.iter().map(|a| a.to_string()).collect();
            let dk = device_key.clone();
            let cid = z.control.to_string();
            Select::new(format!("om/mouse_map/select_{}", z.id), &labels)
                .current_label(Some(current_label.clone()))
                .width(170.0)
                .on_choose(move |st: &mut AppState, chosen: &str, _tx: &mut rune::Tx| {
                    st.send_write(&dk, &cid, json!(chosen), false);
                })
                .build(kit, layer)
        };
        side = side.child(
            row()
                .key(format!("om/mouse_map/bind_{}", z.id))
                .h(48.0)
                .w_full()
                .items_center()
                .gap(16.0)
                .px(2.0)
                .radius(6.0)
                .fill(if selected { kit.c.layer_01 } else { rune::Color::TRANSPARENT })
                .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
                .child(
                    col()
                        .w(130.0)
                        .gap(2.0)
                        .child(text(z.label.to_string()).font(rune::TextStyle::new(13.0, 500.0).lh(16.0)).color(kit.c.text_base))
                        .child(text(z.control.to_string()).font(META).color(kit.c.text_muted)),
                )
                .child(
                    text(current_label)
                        .font(META)
                        .color(kit.c.text_muted)
                        .key(format!("om/mouse_map/current_{}", z.id)),
                )
                .child(el().grow(1.0))
                .child(sel_el),
        );
    }

    row()
        .key("om/mouse_map_wrap")
        .gap(24.0)
        .w_full()
        .child(stack)
        .child(side)
}

pub fn zone_badge(kit: &Kit, label: &str) -> El {
    rune_kit::Badge::new(label).build(kit)
}
