//! Doc 03 Performance Tab extras: DPI stage ColorPicker, 4K/8K polling impact callout,
//! interactive AngleDial (-30°..+30°), and Superstrike HITS / MX Master cards.

use crate::state::AppState;
use crate::state_extras::ActiveModal;
use crate::theme::{META, MONO_META, hex_color};
use openmouse_protocol::DeviceReadout;
use rune::{El, Shape, canvas_with, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Callout, CalloutVariant, ColorPicker, Hsv, Kit, SegmentedControl, Slider, Switch};
use serde_json::json;

pub fn dpi_stage_colors_card(s: &AppState, kit: &Kit, stage_count: usize) -> El {
    let count = stage_count.max(1);
    let mut chips = row().key("om/perf/dpi_chips").gap(8.0).items_center();
    let swatches: Vec<Hsv> = ["#38bdf8", "#10b981", "#f97316", "#a855f7", "#ef4444", "#facc15"]
        .iter()
        .filter_map(|h| Hsv::from_hex(h))
        .collect();

    for i in 0..count {
        let hex_val = s.dpi_colors.stage_colors.get(i).cloned().unwrap_or_else(|| "#38bdf8".to_string());
        let c = hex_color(&hex_val);
        let is_open = s.dpi_colors.open_stage == Some(i);
        let chip = el()
            .key(format!("om/perf/dpi_chip_{i}"))
            .size(26.0, 26.0)
            .radius(13.0)
            .fill(c)
            .border(if is_open { 2.5 } else { 1.5 }, if is_open { kit.c.bg_accent } else { kit.c.border_strong })
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label(format!("DPI stage {} color", i + 1))
            .focusable(true)
            .on_press(move |st: &mut AppState| {
                if st.dpi_colors.open_stage == Some(i) {
                    st.dpi_colors.open_stage = None;
                } else {
                    st.dpi_colors.open_stage = Some(i);
                    if let Some(col_hex) = st.dpi_colors.stage_colors.get(i).cloned() {
                        if let Some(hsv) = Hsv::from_hex(&col_hex) {
                            st.dpi_colors.hsv = hsv;
                            st.dpi_colors.hex = rune::TextEdit::new(col_hex);
                        }
                    }
                }
            });
        chips = chips.child(chip);
    }

    let mut inner = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .items_center()
            .justify_between()
            .child(text("DPI Stage Colors").font(META).color(kit.c.text_base))
            .child(chips),
    );

    if let Some(idx) = s.dpi_colors.open_stage {
        let picker = ColorPicker::new(s.dpi_colors.hsv)
            .label("DPI stage color picker")
            .size(220.0, 118.0)
            .swatches(swatches)
            .on_change(|st: &mut AppState, hsv, _| {
                st.dpi_colors.hsv = hsv;
                st.dpi_colors.hex = rune::TextEdit::new(hsv.hex());
            })
            .on_commit(move |st: &mut AppState, hsv, _| {
                if let Some(slot) = st.dpi_colors.stage_colors.get_mut(idx) {
                    *slot = hsv.hex();
                }
                if let Some(dk) = st.selected_key.clone() {
                    st.send_write(&dk, &format!("dpi_color.{idx}"), json!(hsv.hex()), false);
                }
            })
            .hex_field(&s.dpi_colors.hex, |st: &mut AppState| &mut st.dpi_colors.hex)
            .build(kit);

        let done_btn = Button::new("Done")
            .variant(ButtonVariant::Submit)
            .on_press(|st: &mut AppState| st.dpi_colors.open_stage = None)
            .build(kit)
            .key("om/perf/dpi_picker_done");

        inner = inner.child(
            col()
                .key("om/perf/dpi_picker_box")
                .w_full()
                .radius(8.0)
                .fill(kit.c.layer_02)
                .border(1.0, kit.c.border_weak)
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .child(picker)
                .child(row().w_full().justify_end().child(done_btn)),
        );
    }
    crate::view::surface_card(kit).key("om/perf/dpi_colors_card").w_full().child(inner)
}

pub fn polling_impact_callout(kit: &Kit, polling_hz: u32) -> Option<El> {
    if polling_hz < 2000 {
        return None;
    }
    let drain_desc = match polling_hz {
        8000 => "8K: ~4x drain",
        4000 => "4K: ~2.5x drain",
        _ => "2K: ~1.5x drain",
    };
    Some(
        Callout::new()
            .variant(CalloutVariant::Warning)
            .title(format!("High Polling Impact ({polling_hz} Hz)"))
            .description(format!(
                "Increases USB interrupt load and reduces wireless battery life ({drain_desc}). Check USB Routing for a dedicated CPU-direct port."
            ))
            .build(kit)
            .key("om/perf/polling_callout"),
    )
}

pub fn angle_dial_card(s: &AppState, kit: &Kit, device_key: &str) -> El {
    let angle = s.advanced.angle_deg;
    let dk = device_key.to_string();
    let ring_c = kit.c.border_strong;
    let axis_c = kit.c.border_weak;
    let needle_c = kit.c.bg_accent;

    let canvas = canvas_with(move |size, _scale| {
        let mut sh = Shape::new();
        let (w, h) = (size[0].max(80.0), size[1].max(80.0));
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r = (cx.min(cy) - 8.0).max(12.0);
        let mut ring = Vec::with_capacity(37);
        for i in 0..=36 {
            let a = (i as f32) * std::f32::consts::TAU / 36.0;
            ring.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
        sh = sh.stroke(ring, 1.5, ring_c);
        sh = sh.line([cx, cy - r], [cx, cy + r], 1.0, rune::LineCap::Butt, axis_c);
        let rad = (angle as f32).to_radians();
        sh = sh.line([cx, cy], [cx + r * rad.sin(), cy - r * rad.cos()], 2.4, rune::LineCap::Round, needle_c);
        sh
    })
    .size(84.0, 84.0)
    .key("om/perf/angle_canvas");

    let step_btn = |lbl: &str, delta: i32, key: &str, d: String| {
        Button::new(lbl)
            .variant(ButtonVariant::Ghost)
            .on_press(move |st: &mut AppState| {
                st.advanced.angle_deg = if delta == 0 { 0 } else { (st.advanced.angle_deg + delta).clamp(-30, 30) };
                st.send_write(&d, "angle_tuning", json!(st.advanced.angle_deg), false);
            })
            .build(kit)
            .key(key.to_string())
            .label(format!("Sensor angle {lbl}"))
    };
    let quick_btns = row()
        .gap(4.0)
        .items_center()
        .child(step_btn("-5°", -5, "om/perf/angle_m5", dk.clone()))
        .child(step_btn("-1°", -1, "om/perf/angle_m1", dk.clone()))
        .child(step_btn("0°", 0, "om/perf/angle_0", dk.clone()))
        .child(step_btn("+1°", 1, "om/perf/angle_p1", dk.clone()))
        .child(step_btn("+5°", 5, "om/perf/angle_p5", dk.clone()));

    let dk_s = dk.clone();
    let slider = Slider::new("om/perf/angle_slider", angle as f32)
        .label("Sensor angle tuning degrees")
        .hide_label()
        .range(-30.0..=30.0)
        .step(1.0)
        .width(200.0)
        .on_change(move |st: &mut AppState, v: f32, finished: bool| {
            st.advanced.angle_deg = v.round() as i32;
            if finished {
                st.send_write(&dk_s, "angle_tuning", json!(st.advanced.angle_deg), false);
            }
        })
        .build(kit);

    crate::view::surface_card(kit).key("om/perf/angle_card").w_full().child(
        col()
            .w_full()
            .gap(10.0)
            .child(text("Sensor Angle Dial (-30° to +30°)").font(META).color(kit.c.text_base))
            .child(
                row()
                    .w_full()
                    .gap(16.0)
                    .items_center()
                    .child(canvas)
                    .child(
                        col()
                            .gap(8.0)
                            .child(row().gap(10.0).items_center().child(text(format!("{angle:+}°")).font(MONO_META).color(kit.c.text_base).w(36.0)).child(quick_btns))
                            .child(slider),
                    ),
            ),
    )
}

pub fn superstrike_and_mx_cards(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    // Each card only renders when the driver exposes its backing control;
    // a future TMR/SmartShift driver gets its card automatically.
    let has_tmr = ro.control("tmr_actuation").is_some() || ro.control("superstrike").is_some();
    let has_mx = ro.control("smartshift").is_some();
    let act_val = s.advanced.tmr_actuation_mm.clamp(0.1, 4.0);
    let act_slider = Slider::new("om/perf/superstrike_act", act_val)
        .label("Superstrike actuation point")
        .hide_label()
        .range(0.1..=4.0)
        .step(0.05)
        .width(170.0)
        .on_change(|st: &mut AppState, v: f32, _| st.advanced.tmr_actuation_mm = v)
        .build(kit);

    let hits_btn = Button::new("Launch HITS Test")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| {
            st.modal = ActiveModal::HitsTest {
                active: true,
                actuation_mm: st.advanced.tmr_actuation_mm.max(0.4),
                rt_mm: 0.25,
                samples: vec![0.2, 0.9, 1.8, 0.4, 2.3, 0.6],
                bounce_ms: 1.1,
            };
        })
        .build(kit)
        .key("om/perf/hits_launch");

    let superstrike_card = crate::view::surface_card(kit).key("om/perf/superstrike_card").w_full().child(
        col().w_full().gap(8.0)
            .child(crate::view::micro(kit, "Superstrike HITS & Actuation"))
            .child(
                row().w_full().items_center().justify_between()
                    .child(row().gap(8.0).items_center().child(text(format!("Actuation ({act_val:.2} mm)")).font(META).color(kit.c.text_muted)).child(act_slider))
                    .child(hits_btn),
            ),
    );

    let smartshift_sw = Switch::new(s.advanced.smartshift_enabled)
        .flat().label("SmartShift auto-release").hide_label()
        .on_toggle(|st: &mut AppState| st.advanced.smartshift_enabled = !st.advanced.smartshift_enabled)
        .build(kit).key("om/perf/smartshift_sw");
    let thr_slider = Slider::new("om/perf/smartshift_thr", f32::from(s.advanced.smartshift_threshold))
        .label("SmartShift threshold").hide_label().range(10.0..=90.0).step(1.0).width(150.0)
        .on_change(|st: &mut AppState, v: f32, _| st.advanced.smartshift_threshold = v.round() as u8)
        .build(kit);
    let mode_ctrl = SegmentedControl::new(&["Ratchet", "Free-Spin"], Some(usize::from(s.advanced.free_spin)))
        .fit().on_pick(|st: &mut AppState, i: usize, _| st.advanced.free_spin = i == 1)
        .build(kit).key("om/perf/freespin_seg").label("Scroll wheel mode");

    let mx_card = crate::view::surface_card(kit).key("om/perf/mx_card").w_full().child(
        col().w_full().gap(8.0)
            .child(crate::view::micro(kit, "SmartShift & Scroll Wheel (MX)"))
            .child(
                row().w_full().items_center().justify_between()
                    .child(row().gap(8.0).items_center().child(text("SmartShift").font(META).color(kit.c.text_muted)).child(smartshift_sw))
                    .child(row().gap(8.0).items_center().child(text(format!("Threshold {}", s.advanced.smartshift_threshold)).font(MONO_META).color(kit.c.text_muted)).child(thr_slider))
                    .child(mode_ctrl),
            ),
    );

    let mut combined = col().key("om/perf/combined_cards").w_full().gap(12.0);
    if has_tmr {
        combined = combined.child(superstrike_card);
    }
    if has_mx {
        combined = combined.child(mx_card);
    }
    combined
}
