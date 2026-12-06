use crate::state::AppState;
use crate::theme::{META, TITLE};
use crate::view::plot_bg;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
use serde_json::json;

pub const SWIPE_CM: f64 = 10.0;

pub fn measured_dpi(counts: u32) -> f64 {
    counts as f64 / (SWIPE_CM / 2.54)
}

pub fn deviation_pct(counts: u32, nominal_dpi: f64) -> f64 {
    if counts == 0 || nominal_dpi <= 0.0 {
        return 0.0;
    }
    (measured_dpi(counts) - nominal_dpi) / nominal_dpi * 100.0
}

pub fn compensated_dpi(counts: u32, nominal_dpi: f64) -> u32 {
    compensated_dpi_capped(counts, nominal_dpi, 25600.0)
}

/// Compensated DPI clamped to the active device's own ceiling (`device.max_dpi`
/// from its DPI-stages control), never a hardcoded maximum.
pub fn compensated_dpi_capped(counts: u32, nominal_dpi: f64, max_dpi: f64) -> u32 {
    if counts == 0 {
        return nominal_dpi as u32;
    }
    let expected_counts = nominal_dpi * (SWIPE_CM / 2.54);
    let raw = nominal_dpi * expected_counts / counts as f64;
    let snapped = (raw / 50.0).round() * 50.0;
    snapped.clamp(50.0, max_dpi.max(50.0)) as u32
}

fn kpi(kit: &Kit, label: &str, value: String) -> El {
    col()
        .items_center()
        .gap(2.0)
        .child(text(value).font(TITLE).color(kit.c.text_base))
        .child(text(label.to_uppercase()).font(crate::theme::MICRO).color(kit.c.text_muted))
}

/// Ruler tick marks at 0 / 2.5 / 5 / 7.5 / 10 cm along the track (S-Class §3.2, patch Task 5):
/// 10pt tall, 1.5pt stroke in muted text colour so all five are visible at rest.
fn cal_ticks(kit: &Kit) -> El {
    let mut ticks = row().key("om/lab/cal_ticks").w_full().h(14.0).px(14.0).pb(4.0).justify_between();
    for i in 0..5 {
        ticks = ticks.child(el().key(format!("om/lab/cal_tick_{i}")).w(1.5).h(10.0).fill(kit.c.text_muted));
    }
    ticks
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let nominal = s
        .selected_readout()
        .and_then(|ro| ro.value("dpi").and_then(|v| v.as_f64()))
        .unwrap_or(1600.0);
    // Device DPI ceiling from the stages control (fallback: nominal).
    let max_dpi = s
        .selected_readout()
        .and_then(|ro| ro.control("dpi"))
        .and_then(|c| match &c.kind {
            openmouse_protocol::ControlKind::DpiStages { max, .. } => Some(*max as f64),
            _ => None,
        })
        .unwrap_or(25600.0);
    let counts = s.cal_counts;
    let measured = measured_dpi(counts);
    let deviation = deviation_pct(counts, nominal);
    let compensated = compensated_dpi_capped(counts, nominal, max_dpi);
    let expected = nominal * (SWIPE_CM / 2.54);
    let frac = if expected > 0.0 { (counts as f64 / expected).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let overflow = expected > 0.0 && counts as f64 > expected;

    let toggle = Button::new(if s.cal_running { "Stop (release)" } else { "Start 10 cm swipe" })
        .on_press(|st: &mut AppState| {
            if st.cal_running {
                st.cal_running = false;
            } else {
                st.cal_running = true;
                st.cal_counts = 0;
            }
        })
        .build(kit)
        .key("om/lab/cal_toggle");

    let device_key = s.selected_key.clone().unwrap_or_default();
    let apply_btn = Button::new(format!("Apply Compensated DPI ({compensated})"))
        .variant(ButtonVariant::Submit)
        .disabled(counts == 0)
        .on_press(move |st: &mut AppState| {
            if st.cal_counts == 0 {
                return;
            }
            st.send_write(&device_key, "dpi", json!(compensated), false);
        })
        .build(kit)
        .key("om/lab/cal_apply");
    // Until a swipe is measured the button is inert + dimmed (clicks pass through).
    let apply = if counts == 0 {
        el().key("om/lab/cal_apply_wrap").inert().opacity(0.4).child(apply_btn)
    } else {
        apply_btn
    };

    col()
        .key("om/lab/calibrator")
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .child(
            text("Swipe 10 cm while holding Start to measure true DPI.")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w_full(),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    el()
                        .key("om/lab/cal_bar")
                        .cursor(rune::Cursor::Crosshair)
                        .w_full()
                        .h(54.0)
                        .radius(8.0)
                        .fill(plot_bg(kit))
                        .border(1.0, kit.c.border_base)
                        .child(
                            col()
                                .key("om/lab/cal_bar_inner")
                                .h_full()
                                .w_full()
                                .child(
                                    row()
                                        .grow(1.0)
                                        .w_full()
                                        .px(14.0)
                                        .items_center()
                                        .child(
                                            el()
                                                .h(6.0)
                                                .grow((frac * 1000.0).max(0.001))
                                                .radius(3.0)
                                                .fill(kit.c.bg_accent),
                                        )
                                        .child(el().grow(((1.0 - frac) * 1000.0).max(0.001)).h(6.0).radius(3.0).fill(kit.c.border_weak)),
                                )
                                .child(cal_ticks(kit)),
                        ),
                )
                .child(
                    row()
                        .key("om/lab/cal_labels")
                        .w_full()
                        .px(14.0)
                        .justify_between()
                        .child(text("0 cm").font(META).color(kit.c.text_muted))
                        .child(text("2.5").font(META).color(kit.c.text_muted))
                        .child(text("5").font(META).color(kit.c.text_muted))
                        .child(text("7.5").font(META).color(kit.c.text_muted))
                        .child(text(if overflow { "10 cm +" } else { "10 cm" }).font(META).color(if overflow { kit.c.warning.fg } else { kit.c.text_muted })),
                ),
        )
        .child(row().key("om/lab/cal_row").gap(8.0).justify_center().child(toggle).child(apply))
        .child(
            row()
                .key("om/lab/cal_kpis")
                .gap(36.0)
                .justify_center()
                .child(kpi(kit, "Counts", format!("{counts}")))
                .child(kpi(kit, "Measured", format!("{measured:.0} DPI")))
                .child(kpi(kit, "Deviation", format!("{deviation:+.1}%"))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrator_math() {
        assert!((measured_dpi(6299) - 1600.0).abs() < 1.0);
        assert!(deviation_pct(6299, 1600.0).abs() < 0.1);
        assert_eq!(compensated_dpi(6299, 1600.0), 1600);
        assert_eq!(compensated_dpi(3150, 1600.0), 3200);
        assert_eq!(deviation_pct(0, 1600.0), 0.0);
    }
}