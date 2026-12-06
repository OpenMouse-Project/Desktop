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
/// sits in the channel without colliding with any stroke. The DPI pill sits centered on
/// the spine at y156 — below the LMB/RMB boxes (bottom y148) with 8pt clearance, so its
/// bbox never overlaps theirs. M4/M5 capsules protrude from the left thumb contour
/// (shell edge down there is x~44, capsules span x34..54).
const ZONES: [Zone; 6] = [
    Zone { id: "lmb", short: "LMB", label: "Left click", control: "button.0", x: 57.0, y: 68.0, w: 50.0, h: 80.0 },
    Zone { id: "rmb", short: "RMB", label: "Right click", control: "button.1", x: 113.0, y: 68.0, w: 50.0, h: 80.0 },
    Zone { id: "mmb", short: "MMB", label: "Middle click", control: "button.2", x: 103.0, y: 56.0, w: 14.0, h: 40.0 },
    Zone { id: "side4", short: "M4", label: "Side 4", control: "button.3", x: 40.0, y: 150.0, w: 20.0, h: 38.0 },
    Zone { id: "side5", short: "M5", label: "Side 5", control: "button.4", x: 40.0, y: 202.0, w: 20.0, h: 38.0 },
    Zone { id: "dpi", short: "DPI", label: "DPI button", control: "dpi_active", x: 95.0, y: 156.0, w: 30.0, h: 14.0 },
];

const ACTIONS: [&str; 5] = ["Left click", "Right click", "Middle click", "DPI cycle", "Disabled"];

fn mouse_shape(kit: &Kit) -> Shape {
    // Sculpted shell: fuller dome, slight thumb bulge on the left flank (x40-42 at y128-150).
    // `view_box` stretches the 220×320 authoring space to the canvas element size,
    // so the same shape serves the full map (f=1) and the compact bento card.
    let path = "M110 22 C 146 22 174 56 176 116 L174 230 C172 276 144 298 110 298 C76 298 46 276 44 230 L42 150 C40 132 40 128 44 116 C46 56 74 22 110 22 Z";
    // Neutral silhouette fill (S-Class §3.4): orange is reserved for zone
    // hover/selected strokes — never a tinted body fill (muddy peach in light mode).
    let fill = if kit.dark { crate::theme::hex_color("#18181b") } else { crate::theme::hex_color("#e5e7eb") };
    let mut shape = Shape::new()
        .fill_svg(path, fill)
        .stroke_svg(path, 1.0, rune::LineCap::Round, kit.c.text_muted);
    shape.view_box = Some([W, H]);
    shape
}

fn fmt_val(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "Unbound".into(),
        other => other.to_string(),
    }
}

/// Factory-default action a zone resets to on secondary click (spec §5A).
fn zone_default(id: &str) -> Option<&'static str> {
    match id {
        "lmb" => Some("Left click"),
        "rmb" => Some("Right click"),
        "mmb" => Some("Middle click"),
        "side4" | "side5" => Some("Disabled"),
        _ => None,
    }
}

fn zone_el(kit: &Kit, s: &AppState, z: &Zone, f: f32, device_key: &str, bound: bool) -> El {
    // Selected (click-focused) zone is view state; hover is a GPU-owned target style
    // (`hover_fill` retargets without re-running view). `mouse_hover` in state exists
    // only because the binding-table row must react to zone hover (spec §5A exception).
    let selected = s.mouse_zone.as_deref() == Some(z.id);
    let zone_id = z.id.to_string();
    let hover_id = z.id.to_string();
    let sec_id = z.id.to_string();
    let sec_key = device_key.to_string();
    let sec_control = z.control.to_string();
    let label_style = rune::TextStyle::new(8.0, 600.0).lh(10.0);
    let base = col()
        .size(z.w * f, z.h * f)
        .absolute(z.x * f, z.y * f)
        .items_center()
        .justify_center()
        .key(format!("om/mouse_map/zone_{}", z.id))
        .role("button")
        .label(format!("{} ({}) — remap, right-click resets", z.label, z.short))
        .focusable(true)
        .focus_selected(selected)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(kit.c.bg_accent.alpha(0.20))
        .on_hover_change(move |st: &mut AppState, inside: bool, _tx: &mut rune::Tx| {
            if inside {
                st.mouse_hover = Some(hover_id.clone());
            } else if st.mouse_hover.as_deref() == Some(hover_id.as_str()) {
                st.mouse_hover = None;
            }
        })
        .on_secondary_press_local(move |st: &mut AppState, _p, _tx: &mut rune::Tx| {
            if let Some(def) = zone_default(&sec_id) {
                st.mouse_zone = Some(sec_id.clone());
                st.send_write(&sec_key, &sec_control, json!(def), false);
            }
        })
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
            st.mouse_zone = Some(zone_id.clone());
        });
    // Unbound zones get a dashed ring (analytic KIND_DASHED, no extra pass).
    let base = if bound { base } else { base.border_dash(4.0, 3.0) };
    match z.id {
        // Scroll wheel: a filled capsule centered in the channel; label sits above it.
        "mmb" => base
            .radius(7.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.35) } else { kit.c.text_muted.alpha(0.45) }),
        // DPI pill on the spine, below the LMB/RMB boxes (zero bbox overlap).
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
            .child(row().w_full().px(6.0 * f).justify_start().child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted))),
        "rmb" => base
            .radius(8.0)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { rune::Color::TRANSPARENT })
            .border_sides(
                if selected { [1.5, 1.5, 1.5, 0.0] } else { [1.0, 1.0, 1.0, 0.0] },
                if selected { kit.c.bg_accent } else { kit.c.border_base },
            )
            .child(row().w_full().px(6.0 * f).justify_end().child(text(z.short.to_string()).font(label_style).color(kit.c.text_muted))),
        // Sculpted thumb capsules on the left contour. The M4/M5 label lives
        // OUTSIDE the outline as a callout with a 1px leader line (see `mouse_stack`).
        _ => base
            .radius(10.0 * f)
            .fill(if selected { kit.c.bg_accent.alpha(0.15) } else { rune::Color::TRANSPARENT })
            .border(if selected { 1.5 } else { 1.0 }, if selected { kit.c.bg_accent } else { kit.c.border_base }),
    }
}

/// Mouse silhouette + exposed zones at scale `f` (1.0 full map, ~0.78 bento card).
/// Only zones the active driver exposes are rendered.
pub fn mouse_stack(s: &AppState, kit: &Kit, readout: &DeviceReadout, f: f32) -> El {
    let shape = mouse_shape(kit);
    // Radial accent glow behind the silhouette; brightens while any zone is hovered.
    let glow_alpha = if s.mouse_hover.is_some() { 0.16 } else { 0.06 };
    let mut stack = el()
        .key("om/mouse_map")
        .size(W * f, H * f)
        .radial_gradient(
            [0.5, 0.35],
            [110.0 * f, 140.0 * f],
            [(0.0, kit.c.bg_accent.alpha(glow_alpha)), (1.0, rune::Color::TRANSPARENT)],
        )
        .child(
            // Inert base layer: draws the shell but passes clicks/hovers to the zones above.
            rune::canvas_with(move |_size, _scale| shape.clone())
                .size(W * f, H * f)
                .inert()
                .key("om/mouse_map/shape"),
        );
    for z in &ZONES {
        if zone_present(readout, z) {
            let bound = if z.control == "dpi_active" {
                readout.control("dpi").is_some()
            } else {
                readout.value(z.control).map(|v| !v.is_null()).unwrap_or(false)
            };
            stack = stack.child(zone_el(kit, s, z, f, readout.key.as_str(), bound));
            if z.id == "side4" || z.id == "side5" {
                // Callout label outside the vector outline + 1px leader to the capsule.
                let label_w = 24.0 * f;
                let line_w = 12.0 * f;
                stack = stack.child(
                    el()
                        .key(format!("om/mouse_map/callout_{}", z.id))
                        .absolute(z.x * f - label_w - line_w - 2.0, (z.y + z.h / 2.0) * f - 5.0)
                        .child(
                            row()
                                .items_center()
                                .gap(2.0)
                                .child(
                                    text(z.short.to_string())
                                        .font(rune::TextStyle::new(9.0, 600.0).lh(11.0).mono())
                                        .color(kit.c.text_muted)
                                        .w(label_w),
                                )
                                .child(el().w(line_w).h(1.0).fill(kit.c.border_strong)),
                        ),
                );
            }
        }
    }
    // MMB caption above the wheel (inside the dome, clear of every zone rect).
    if zone_present(readout, &ZONES[2]) {
        stack = stack.child(
            el()
                .key("om/mouse_map/zone_mmb_label")
                .absolute(95.0 * f, 42.0 * f)
                .child(
                    row()
                        .w(30.0 * f)
                        .justify_center()
                        .child(text("MMB").font(rune::TextStyle::new(8.0, 600.0).lh(10.0)).color(kit.c.text_muted)),
                ),
        );
    }
    stack
}

/// Human label for a zone id (bento caption reads the selected/hovered zone through this).
pub fn zone_label(id: &str) -> String {
    ZONES.iter().find(|z| z.id == id).map(|z| z.label.to_string()).unwrap_or_else(|| id.to_string())
}

/// A zone exists only when the device actually exposes its control.
fn zone_present(readout: &DeviceReadout, z: &Zone) -> bool {
    let cid = if z.control == "dpi_active" { "dpi" } else { z.control };
    readout.control(cid).is_some()
}

fn unsupported_row(kit: &Kit, z: &Zone) -> El {
    row()
        .key(format!("om/mouse_map/bind_{}", z.id))
        .h(72.0)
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
        .child(text("Unsupported").font(META).color(kit.c.text_faint))
}

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>, readout: &DeviceReadout) -> El {
    let device_key = readout.key.as_str().to_string();
    let stack = mouse_stack(s, kit, readout, 1.55);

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
    // Supported remappable zones first (S-Class §1.4); unsupported hardware collapses below.
    for z in ZONES.iter().filter(|z| zone_present(readout, z)) {
        let selected = s.mouse_zone.as_deref() == Some(z.id) || s.mouse_hover.as_deref() == Some(z.id);
        let current = readout.value(z.control).cloned().unwrap_or(Value::Null);
        let current_label = if z.control == "dpi_active" {
            // Fall back to the active stage when no explicit dpi_active value is reported.
            current.as_u64().map(|i| format!("S{}", i + 1)).or_else(|| {
                readout.control("dpi").and_then(|c| match &c.kind {
                    openmouse_protocol::ControlKind::DpiStages { active, .. } => Some(format!("S{}", active + 1)),
                    _ => None,
                })
            }).unwrap_or_else(|| "Unbound".to_string())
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
                .label(z.label.to_string())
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
                .label(z.label.to_string())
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
                .h(72.0)
                .w_full()
                .items_center()
                .gap(16.0)
                .px(2.0)
                .radius(6.0)
                .fill(if selected { crate::theme::selected_fill(kit) } else { rune::Color::TRANSPARENT })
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

    let unsupported: Vec<&Zone> = ZONES.iter().filter(|z| !zone_present(readout, z)).collect();
    if !unsupported.is_empty() {
        let n = unsupported.len();
        let open = s.mouse_show_unsupported;
        side = side.child(
            row()
                .key("om/mouse_map/unsupported_toggle")
                .role("button")
                .label(format!("Unsupported buttons ({n})"))
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .h(48.0)
                .w_full()
                .items_center()
                .gap(8.0)
                .px(2.0)
                .on_press_tx(|st: &mut AppState, _tx: &mut rune::Tx| {
                    st.mouse_show_unsupported = !st.mouse_show_unsupported;
                })
                .child(text(if open { "\u{25BE}" } else { "\u{25B8}" }).font(META).color(kit.c.text_muted))
                .child(text(format!("Unsupported buttons ({n})")).font(META).color(kit.c.text_muted)),
        );
        if open {
            for z in unsupported {
                side = side.child(unsupported_row(kit, z));
            }
        }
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
