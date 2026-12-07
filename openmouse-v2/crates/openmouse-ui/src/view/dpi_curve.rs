use crate::state::AppState;
use crate::theme::{META, chart_grid};
use crate::view::{plot_bg, with_specular};
use openmouse_protocol::{ControlSpec, DeviceReadout, DpiStage};
use rune::{El, Shape, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Switch};
use serde_json::json;

const H: f32 = 232.0;
const GUTTER: f32 = 48.0;
const PAD_L: f32 = GUTTER + 16.0;
const PAD_R: f32 = 16.0;
const PAD_TOP: f32 = 18.0;
const PAD_BOT: f32 = 16.0;

/// True log2 scale between device min/max DPI (S-Class §2.4): equal ratios
/// occupy equal vertical distance, and gridlines sit at their labels' exact positions.
fn y_of(dpi: u32, min: u32, max: u32) -> f32 {
    let lo = (min.max(1) as f32).log2();
    let hi = (max.max(min + 1) as f32).log2();
    let v = (dpi.max(1) as f32).log2();
    let t = ((v - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
    H - PAD_BOT - t * (H - PAD_TOP - PAD_BOT)
}

fn node_xy(i: usize, count: usize, dpi: u32, min: u32, max: u32, plot_w: f32) -> [f32; 2] {
    let x = if count <= 1 {
        (PAD_L + plot_w - PAD_R) / 2.0
    } else {
        PAD_L + (plot_w - PAD_L - PAD_R) * (i as f32) / ((count - 1) as f32)
    };
    [x, y_of(dpi, min, max)]
}

/// Catmull-Rom smoothing through the stage points (20 samples per segment).
fn smooth(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..20 {
            let t = k as f32 / 20.0;
            let t2 = t * t;
            let t3 = t2 * t;
            out.push([
                0.5 * ((2.0 * p1[0]) + (-p0[0] + p2[0]) * t + (2.0 * p0[0] - 5.0 * p1[0] + 4.0 * p2[0] - p3[0]) * t2 + (-p0[0] + 3.0 * p1[0] - 3.0 * p2[0] + p3[0]) * t3),
                0.5 * ((2.0 * p1[1]) + (-p0[1] + p2[1]) * t + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * t2 + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * t3),
            ]);
        }
    }
    out.push(*pts.last().unwrap());
    out
}

fn build_shape(size: [f32; 2], stages: &[DpiStage], min: u32, max: u32, grid: rune::Color, accent: rune::Color) -> Shape {
    let (w, h) = (size[0].max(10.0), size[1].max(10.0));
    let sy = h / H;
    let pts: Vec<[f32; 2]> = stages
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let p = node_xy(i, stages.len(), s.dpi, min, max, w);
            [p[0], p[1] * sy]
        })
        .collect();
    let curve = smooth(&pts);
    let mut shape = Shape::new();
    // Gradient area fill under the curve (vertical accent fade), down to the plot floor.
    if curve.len() >= 2 {
        let mut poly = curve.clone();
        poly.push([curve[curve.len() - 1][0], h - 6.0]);
        poly.push([curve[0][0], h - 6.0]);
        shape = shape.fill_gradient(
            poly,
            rune::ShapeGradient::linear_angle(
                std::f32::consts::PI,
                [(0.0, accent.alpha(0.22)), (1.0, accent.alpha(0.02))],
            ),
        );
    }
    for gv in [400u32, 800, 1600, 3200, 6400, 12800, 25600] {
        if gv < min || gv > max {
            continue;
        }
        let y = y_of(gv, min, max) * sy;
        shape = shape.line([GUTTER, y], [w, y], 1.0, rune::LineCap::Butt, grid);
    }
    if curve.len() >= 2 {
        shape = shape.stroke(curve, 2.0, accent);
    }
    shape
}

pub fn view(s: &AppState, kit: &Kit, readout: &DeviceReadout, spec: &ControlSpec) -> El {
    let (raw_stages, raw_active, min, max, step) = match &spec.kind {
        openmouse_protocol::ControlKind::DpiStages { stages, active, min, max, step } => (stages.clone(), *active, *min, *max, *step),
        _ => (Vec::new(), 0, 50, 22000, 50),
    };
    let device_key = readout.key.as_str().to_string();
    let (stages, active) = s.effective_dpi_stages(&device_key, &raw_stages, raw_active);
    let callout_idx = s
        .dpi_drag
        .as_ref()
        .filter(|d| d.key == device_key)
        .map(|d| d.stage_idx)
        .unwrap_or(active);
    let accent = kit.c.bg_accent;
    let bg = plot_bg(kit);
    let plot_w = s.dpi_plot_w.max(200.0);
    let stages_c = stages.clone();
    let grid_c = chart_grid(kit);
    let mut wrap = el()
        .key("om/dpi/canvas_wrap")
        .w_full()
        .h(H)
        .radius(8.0)
        .fill(bg)
        .border(1.0, kit.c.border_base)
        .on_layout(|st: &mut AppState, rect: [f32; 4]| {
            if rect[2] > 10.0 && (st.dpi_plot_w - rect[2]).abs() > 0.5 {
                st.dpi_plot_w = rect[2];
            }
        })
        .child(
            rune::canvas_with(move |size, _scale| build_shape(size, &stages_c, min, max, grid_c, accent))
                .w_full()
                .h_full()
                .key("om/dpi/canvas"),
        );
    // Y-axis value labels, right-aligned inside the 48pt gutter. The device
    // max is always labelled so the axis top is the real ceiling.
    let mut y_labels: Vec<u32> = [400u32, 800, 1600, 3200, 6400, 12800, 25600]
        .into_iter()
        .filter(|gv| *gv >= min && *gv <= max)
        .collect();
    if !y_labels.contains(&max) {
        y_labels.push(max);
    }
    for gv in y_labels {
        let y = y_of(gv, min, max);
        wrap = wrap.child(
            el()
                .absolute(0.0, y - 6.0)
                .child(
                    row()
                        .w(GUTTER)
                        .justify_end()
                        .px(6.0)
                        .child(text(gv.to_string()).font(rune::TextStyle::new(9.0, 400.0).lh(11.0).mono()).color(kit.c.text_muted)),
                ),
        );
    }
    // Active-node halo ring (behind the handle).
    if let Some(stage) = stages.get(active) {
        let p = node_xy(active, stages.len(), stage.dpi, min, max, plot_w);
        wrap = wrap.child(
            el()
                .key("om/dpi/halo")
                .size(34.0, 34.0)
                .radius(17.0)
                .absolute(p[0] - 17.0, p[1] - 17.0)
                .border(1.0, accent.alpha(0.35)),
        );
    }
    for (i, stage) in stages.iter().enumerate() {
        let p = node_xy(i, stages.len(), stage.dpi, min, max, plot_w);
        let stage_dpi = stage.dpi;
        let dk = device_key.clone();
        let dk_sec = device_key.clone();
        let is_active = i == active;
        let is_dragging = s
            .dpi_drag
            .as_ref()
            .map(|d| d.key == device_key && d.stage_idx == i)
            .unwrap_or(false);
        let inner_fill = if is_active || is_dragging { accent } else { kit.c.layer_02 };
        wrap = wrap.child(
            col()
                .key(format!("om/dpi/node_{i}"))
                .role("slider")
                .label(format!("DPI stage {} of {}, {} DPI \u{2014} click to activate, drag to adjust", i + 1, stages.len(), stage.dpi))
                .focusable(true)
                .cursor(rune::Cursor::Grab)
                .size(26.0, 26.0)
                .radius(13.0)
                .absolute(p[0] - 13.0, p[1] - 13.0)
                .fill(if is_active || is_dragging { accent.alpha(0.22) } else { rune::Color::TRANSPARENT })
                .items_center()
                .justify_center()
                .child(el().size(14.0, 14.0).radius(7.0).fill(inner_fill).border(2.0, if is_active || is_dragging { bg } else { kit.c.border_strong }))
                .on_secondary_press_local(move |st: &mut AppState, _p, _tx: &mut rune::Tx| {
                    st.send_write(&dk_sec, "dpi_active", json!(i as u32), false);
                })
                .on_drag(move |st: &mut AppState, drag: &mut rune::Drag, tx: &mut rune::Tx| {
                    tx.instant();
                    match drag.phase {
                        rune::Phase::Down => {
                            st.dpi_drag = Some(crate::state::DpiDragPreview {
                                key: dk.clone(),
                                stage_idx: i,
                                start_dpi: stage_dpi,
                                current_dpi: stage_dpi,
                                moved: false,
                            });
                        }
                        rune::Phase::Move => {
                            let (base_dpi, prev_moved) = st
                                .dpi_drag
                                .as_ref()
                                .filter(|d| d.key == dk && d.stage_idx == i)
                                .map(|d| (d.start_dpi, d.moved))
                                .unwrap_or((stage_dpi, false));
                            let moved = prev_moved || drag.dx.abs() > 3.0 || drag.dy.abs() > 3.0;
                            let factor = (-drag.dy / 90.0f32).exp2();
                            let raw = (base_dpi as f32) * factor;
                            let s_step = step.max(1) as f32;
                            let snapped = (raw / s_step).round() * s_step;
                            let clamped = snapped.clamp(min as f32, max as f32) as u32;
                            st.dpi_drag = Some(crate::state::DpiDragPreview {
                                key: dk.clone(),
                                stage_idx: i,
                                start_dpi: base_dpi,
                                current_dpi: clamped,
                                moved,
                            });
                        }
                        rune::Phase::Up => {
                            let preview = st.dpi_drag.take();
                            if drag.cancelled() || drag.escaped() {
                                return;
                            }
                            match preview {
                                Some(p) if p.moved => {
                                    if p.current_dpi != p.start_dpi {
                                        st.send_write(&dk, &format!("dpi_stage.{i}"), json!(p.current_dpi), false);
                                    }
                                }
                                _ => {
                                    // Direct left-click on a curve node activates that stage immediately.
                                    st.send_write(&dk, "dpi_active", json!(i as u32), false);
                                }
                            }
                        }
                    }
                }),
        );
    }
    // Floating value callout above the dragged (or active) node, clamped inside plot bounds.
    if let Some(stage) = stages.get(callout_idx) {
        let p = node_xy(callout_idx, stages.len(), stage.dpi, min, max, plot_w);
        let cx = (p[0] - 38.0).clamp(4.0, (plot_w - 80.0).max(4.0));
        let cy = if p[1] - 44.0 >= 4.0 { p[1] - 44.0 } else { p[1] + 20.0 };
        wrap = wrap.child(
            el()
                .key("om/dpi/callout")
                .absolute(cx, cy)
                .child(
                    row()
                        .w(76.0)
                        .h(20.0)
                        .radius(10.0)
                        .fill(kit.c.layer_03)
                        .border(1.0, kit.c.border_base)
                        .justify_center()
                        .items_center()
                        .child(
                            text(format!("{} DPI", stage.dpi))
                                .font(rune::TextStyle::new(10.5, 600.0).lh(13.0).mono().features("'tnum' 1"))
                                .color(kit.c.text_base),
                        ),
                ),
        );
    }
    let wrap = with_specular(kit, wrap);

    // Pills wrap inside narrow cards (bento) instead of forcing min-content overflow.
    // The active stage is already shown by the callout + selected pill, so no count text.
    let mut strip = row().key("om/dpi/pills").gap(6.0).items_center().w_full().flex_wrap();
    for (i, stage) in stages.iter().enumerate() {
        let dk = device_key.clone();
        strip = strip.child(
            Button::new(format!("S{} {}", i + 1, stage.dpi))
                .variant(if i == active { ButtonVariant::Submit } else { ButtonVariant::Neutral })
                .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
                    st.send_write(&dk, "dpi_active", json!(i as u32), false);
                })
                .build(kit)
                .key(format!("om/dpi/stage_{i}"))
                .width_leads(),
        );
    }
    // Quick active-stage +/- step buttons right beside the stage pills for effortless fine-tuning.
    strip = strip.child(el().grow(1.0));
    if !stages.is_empty() {
        strip = strip.child(
            row()
                .key("om/dpi/nudge")
                .gap(4.0)
                .items_center()
                .child(
                    Button::new(format!("\u{2212}{}", step.max(1)))
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(|st: &mut AppState, _tx: &mut rune::Tx| {
                            st.nudge_active_dpi(-1);
                        })
                        .build(kit)
                        .key("om/dpi/nudge_down")
                        .width_leads(),
                )
                .child(
                    Button::new(format!("+{}", step.max(1)))
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(|st: &mut AppState, _tx: &mut rune::Tx| {
                            st.nudge_active_dpi(1);
                        })
                        .build(kit)
                        .key("om/dpi/nudge_up")
                        .width_leads(),
                ),
        );
    }
    if stages.iter().any(|st| st.x.is_some() || st.y.is_some()) {
        strip = strip
            .child(text("X/Y Split").font(META).color(kit.c.text_muted))
            .child(
                Switch::new(s.dpi_xy_split)
                    .flat()
                    .label("X/Y Split DPI")
                    .hide_label()
                    .on_toggle(|st: &mut AppState| st.dpi_xy_split = !st.dpi_xy_split)
                    .build(kit)
                    .key("om/dpi/xy_toggle"),
            );
    }
    col().key("om/dpi").gap(10.0).w_full().child(wrap).child(strip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn y_axis_is_true_log2_between_min_and_max() {
        let (min, max) = (50u32, 22000u32);
        // Endpoints map to plot floor/ceiling.
        assert!((y_of(min, min, max) - (H - PAD_BOT)).abs() < 0.01);
        assert!((y_of(max, min, max) - PAD_TOP).abs() < 0.01);
        // Equal ratios occupy equal distance: doubling DPI moves the same vertical step.
        let step1 = y_of(400, min, max) - y_of(800, min, max);
        let step2 = y_of(800, min, max) - y_of(1600, min, max);
        let step3 = y_of(6400, min, max) - y_of(12800, min, max);
        assert!((step1 - step2).abs() < 0.01, "{step1} vs {step2}");
        assert!((step1 - step3).abs() < 0.01, "{step1} vs {step3}");
        // Monotonic decreasing (higher DPI = higher on plot = smaller y).
        assert!(y_of(22000, min, max) < y_of(12800, min, max));
    }

    #[test]
    fn optimistic_dpi_and_drag_preview_overlay_instantly() {
        let mut ro = openmouse_protocol::DeviceReadout::new(
            openmouse_protocol::DeviceKey::from_vid_pid(0x1D57, 0xFA60),
            "Attack Shark R1",
            "Attack Shark",
            "compx",
            false,
        );
        ro.controls.push(openmouse_protocol::ControlSpec::dpi_stages(
            vec![
                DpiStage { dpi: 800, x: None, y: None, lod: None },
                DpiStage { dpi: 1600, x: None, y: None, lod: None },
                DpiStage { dpi: 3200, x: None, y: None, lod: None },
            ],
            0,
            50,
            22000,
            50,
        ));
        let ro = ro.finish();
        let mut st = AppState::new();
        st.settings.apply_instantly = true;
        st.tiles.push(("1d57:fa60".into(), openmouse_core::TileState::Asleep { last: Some(Box::new(ro.clone())), message: "asleep".into() }));
        st.selected_key = Some("1d57:fa60".into());

        // Sleeping cached readout is still displayed (not hidden behind empty_state).
        let (disp, is_asleep) = st.selected_display_readout().expect("display cached sleeping readout");
        assert!(is_asleep);
        assert_eq!(disp.name, "Attack Shark R1");

        // Instant optimistic stage switch (0 ms UI lag).
        assert!(st.cycle_dpi_stage(1));
        let base_stages = match &ro.control("dpi").unwrap().kind {
            openmouse_protocol::ControlKind::DpiStages { stages, .. } => stages.clone(),
            _ => unreachable!(),
        };
        let (eff, active) = st.effective_dpi_stages("1d57:fa60", &base_stages, 0);
        assert_eq!(active, 1);
        assert_eq!(eff[1].dpi, 1600);

        // Live drag preview overrides current stage value at 60 FPS without RPC writes.
        st.dpi_drag = Some(crate::state::DpiDragPreview {
            key: "1d57:fa60".into(),
            stage_idx: 1,
            start_dpi: 1600,
            current_dpi: 2150,
            moved: true,
        });
        let (eff2, active2) = st.effective_dpi_stages("1d57:fa60", &base_stages, 0);
        assert_eq!(active2, 1);
        assert_eq!(eff2[1].dpi, 2150);
    }
}
