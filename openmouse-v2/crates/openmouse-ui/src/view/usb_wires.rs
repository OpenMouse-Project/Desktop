//! USB Routing wire layer: cubic Bézier topology wires + polling pulses,
//! positioned from anchor rects learned via `El::on_layout` into state
//! (`Cx::window_layout` does not resolve scroll-content keys at this rev;
//! `on_layout` re-fires as scroll moves cards, so wires follow). Split from
//! `usb_routing.rs` for the 400-line guardrail; behavior unchanged.

use crate::state::AppState;
use crate::view::usb_model::*;
use rune::{Color, Shape};
use rune_kit::Kit;

pub fn opaque(c: Color) -> Color {
    Color { a: 1.0, ..c }
}

fn add_wire(shape: Shape, a: [f32; 2], b: [f32; 2], color: Color, pulse: Option<(f32, bool)>) -> Shape {
    let dx = (b[0] - a[0]).max(24.0);
    let c1 = [a[0] + dx * 0.5, a[1]];
    let c2 = [b[0] - dx * 0.5, b[1]];
    let d = format!("M{:.1} {:.1} C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", a[0], a[1], c1[0], c1[1], c2[0], c2[1], b[0], b[1]);
    let mut shape = shape.stroke_svg(&d, 1.5, rune::LineCap::Round, opaque(color));
    if let Some((t, chevron)) = pulse {
        if chevron {
            let pt = cubic_bezier(a, c1, c2, b, 0.5);
            let ahead = cubic_bezier(a, c1, c2, b, 0.55);
            let dir = [ahead[0] - pt[0], ahead[1] - pt[1]];
            let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(0.001);
            let (ux, uy) = (dir[0] / len, dir[1] / len);
            let tip = [pt[0] + ux * 5.0, pt[1] + uy * 5.0];
            let l = [pt[0] - ux * 3.5 - uy * 3.5, pt[1] - uy * 3.5 + ux * 3.5];
            let r = [pt[0] - ux * 3.5 + uy * 3.5, pt[1] - uy * 3.5 - ux * 3.5];
            shape = shape.fill(vec![tip, l, r], opaque(color));
        } else {
            let pt = cubic_bezier(a, c1, c2, b, t);
            let dot_pts: Vec<[f32; 2]> = (0..10)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 10.0;
                    [pt[0] + a.cos() * 3.0, pt[1] + a.sin() * 3.0]
                })
                .collect();
            shape = shape.fill(dot_pts, opaque(color));
        }
    }
    shape
}

fn right_mid(r: [f32; 4], o: [f32; 2]) -> [f32; 2] {
    [r[0] + r[2] - o[0], r[1] + r[3] / 2.0 - o[1]]
}

fn left_mid(r: [f32; 4], o: [f32; 2]) -> [f32; 2] {
    [r[0] - o[0], r[1] + r[3] / 2.0 - o[1]]
}

pub fn build_wire_shape(s: &AppState, kit: &Kit, groups: &[CtrlGroup], best: Option<&str>) -> Shape {
    let mut shape = Shape::new();
    let (Some(cpu), Some(cv)) = (s.usb_rects.get("usb/cpu"), s.usb_rects.get("usb/wires")) else {
        return shape;
    };
    let (cpu, cv) = (*cpu, *cv);
    let o = [cv[0], cv[1]];
    let reduce = s.settings.reduce_motion;
    let tick_s = s.sample_tick as f64 / 60.0;
    for g in groups {
        let Some(cr) = s.usb_rects.get(&format!("usb/ctrl-{}", g.key)).copied() else { continue };
        let g_hover = s.usb_hover_mouse.as_ref().map(|h| group_ports(g).iter().any(|p| &p.key == h)).unwrap_or(false);
        let g_target = s.usb_hover_mouse.is_some() && best.map(|b| group_ports(g).iter().any(|p| p.key == b)).unwrap_or(false);
        // Solid muted tint for idle wires (opaque strokes, no alpha-strip surprises).
        let gc = if g_hover { kit.c.warning.fg } else if g_target { kit.c.success.fg } else { kit.c.text_faint };
        shape = add_wire(shape, right_mid(cpu, o), left_mid(cr, o), gc, None);
        for p in group_ports(g) {
            let Some(pr) = s.usb_rects.get(&format!("usb/port/{}", p.key)).copied() else { continue };
            let cy = pr[1] + pr[3] / 2.0;
            if cy < cv[1] - 2.0 || cy > cv[1] + cv[3] + 2.0 {
                continue;
            }
            let hovered = s.usb_hover_mouse.as_deref() == Some(p.key.as_str());
            let targeted = s.usb_hover_mouse.is_some() && best == Some(p.key.as_str());
            let color = if hovered { kit.c.warning.fg } else if targeted { kit.c.success.fg } else { kit.c.text_faint };
            let pulse = p.device.as_ref().and_then(|d| {
                if !d.is_mouse_like {
                    return None;
                }
                let hz = polling_for(s, d).unwrap_or(1000.0);
                let t = ((tick_s * pulse_speed(hz) as f64) % 1.0) as f32;
                Some((t, reduce))
            });
            shape = add_wire(shape, right_mid(cr, o), left_mid(pr, o), color, pulse);
        }
    }
    shape
}

