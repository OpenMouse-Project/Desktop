use crate::state::AppState;
use crate::theme::{META, TITLE, chart_area_fill, chart_grid};
use crate::view::{plot_bg, with_specular};
use rune::{El, Shape, col, el, row, text};
use rune_kit::Kit;

const GUTTER: f32 = 48.0;
const PLOT_H: f32 = 176.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PollStats {
    pub peak_hz: f64,
    pub avg_hz: f64,
    pub p99_jitter_ms: f64,
    pub drops: usize,
}

pub fn stats(samples: &[f64]) -> PollStats {
    if samples.is_empty() {
        return PollStats { peak_hz: 0.0, avg_hz: 0.0, p99_jitter_ms: 0.0, drops: 0 };
    }
    let min_ms = samples.iter().cloned().fold(f64::INFINITY, f64::min);
    let mean_ms = samples.iter().sum::<f64>() / samples.len() as f64;
    let mut sorted: Vec<f64> = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p99_idx = (((sorted.len() as f64) * 0.99) as usize).min(sorted.len() - 1);
    let p99 = sorted[p99_idx];
    let drops = samples.iter().filter(|v| **v > mean_ms * 2.0).count();
    PollStats {
        peak_hz: if min_ms > 0.0 { 1000.0 / min_ms } else { 0.0 },
        avg_hz: if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 },
        p99_jitter_ms: p99,
        drops,
    }
}

fn kpi(kit: &Kit, label: &str, value: String) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(value).font(TITLE).color(kit.c.text_base).truncate())
        .child(text(label.to_uppercase()).font(crate::theme::MICRO).color(kit.c.text_muted).truncate())
}

/// Interval (ms) -> chart Y for a plot of height `h` (domain 0.5x..2x of nominal).
fn y_of(v: f64, base: f64, h: f32) -> f32 {
    let lo = base * 0.5;
    let hi = base * 2.0;
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    h - 10.0 - (t as f32) * (h - 20.0)
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let samples: Vec<f64> = s.poll_samples.iter().copied().collect();
    let st = stats(&samples);
    let hz = s.selected_readout().and_then(|ro| ro.value("polling_rate").and_then(|v| v.as_f64())).unwrap_or(1000.0);
    let base = 1000.0 / hz.max(1.0);
    let samples_c = samples.clone();
    let grid = chart_grid(kit);
    let accent = kit.c.bg_accent;
    let area = chart_area_fill(kit);
    let canvas = rune::canvas_with(move |size, _scale| {
        let (w, h) = (size[0].max(10.0), size[1].max(10.0));
        let x0 = GUTTER + 16.0;
        let x1 = (w - 12.0).max(x0 + 10.0);
        let mut shape = Shape::new();
        let pts: Vec<[f32; 2]> = samples_c
            .iter()
            .enumerate()
            .take(256)
            .map(|(i, v)| [x0 + (i as f32) * (x1 - x0) / 255.0, y_of(*v, base, h)])
            .collect();
        // Translucent area fill under the waveform.
        if pts.len() >= 2 {
            let mut poly = pts.clone();
            poly.push([x1, h - 10.0]);
            poly.push([x0, h - 10.0]);
            shape = shape.fill(poly, area);
        }
        for f in [0.5, 1.5, 2.0] {
            let y = y_of(base * f, base, h);
            shape = shape.line([x0, y], [x1, y], 1.0, rune::LineCap::Butt, grid);
        }
        // Dashed nominal reference line (7pt dash / 4pt gap), drawn manually segment by segment.
        let yn = y_of(base, base, h);
        let mut x = x0;
        while x < x1 {
            let xe = (x + 7.0).min(x1);
            shape = shape.line([x, yn], [xe, yn], 1.0, rune::LineCap::Butt, accent.alpha(0.55));
            x += 11.0;
        }
        if pts.len() >= 2 {
            shape = shape.stroke(pts, 1.5, accent);
        }
        shape
    })
    .w_full()
    .h_full()
    .key("om/lab/polling_canvas");

    // Y-axis gutter labels (48pt, right-aligned): slow (top) .. nominal .. fast (bottom), in Hz.
    let mut wrap = el()
        .key("om/lab/polling_wrap")
        .w_full()
        .h(PLOT_H)
        .radius(8.0)
        .fill(plot_bg(kit))
        .border(1.0, kit.c.border_base)
        .child(canvas);
    for f in [2.0f64, 1.0, 0.5] {
        let y = y_of(base * f, base, PLOT_H);
        let label = format!("{:.0} Hz", 1000.0 / (base * f));
        wrap = wrap.child(
            el()
                .absolute(0.0, y - 6.0)
                .child(
                    row()
                        .w(GUTTER)
                        .justify_end()
                        .px(6.0)
                        .child(text(label).font(rune::TextStyle::new(9.0, 400.0).lh(11.0).mono()).color(kit.c.text_muted)),
                ),
        );
    }

    // Provenance pill: LIVE (green) for the daemon HID feed, MOCK (amber) otherwise.
    let (live_label, live_color) = if crate::state::lab_mode() == "LIVE" {
        ("LIVE", kit.c.success.fg)
    } else {
        ("MOCK", kit.c.warning.fg)
    };
    let live_pill = row()
        .key("om/lab/live_pill")
        .w_full()
        .justify_end()
        .child(
            el()
                // Keyed by provenance: LIVE↔MOCK swaps blur-replace instead of popping.
                .key(format!("om/lab/live_pill_{live_label}"))
                .transition(rune::Transition::blur_replace())
                .radius(4.0)
                .border(1.0, live_color.alpha(0.40))
                .px(6.0)
                .py(2.0)
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(crate::view::dot(live_color))
                        .child(text(live_label).font(META).color(live_color)),
                ),
        );

    col()
        .key("om/lab/polling")
        .min_w(0.0)
        .gap(0.0)
        .child(live_pill)
        .child(with_specular(kit, wrap))
        .child(
            row()
                .key("om/lab/polling_kpis")
                .w_full()
                .gap(16.0)
                .pt(14.0)
                .pb(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_weak)
                .child(kpi(kit, "Peak", format!("{:.0} Hz", st.peak_hz)))
                .child(kpi(kit, "Avg", format!("{:.0} Hz", st.avg_hz)))
                .child(kpi(kit, "p99 jitter", format!("{:.2} ms", st.p99_jitter_ms)))
                .child(kpi(kit, "Drops", format!("{}", st.drops))),
        )
        .child(if samples.is_empty() {
            text("Move mouse to sample\u{2026}")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w_full()
        } else {
            el()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_stats_compute() {
        let s = stats(&[1.0, 1.0, 1.0, 1.0, 3.0]);
        assert_eq!(s.peak_hz, 1000.0);
        assert!((s.avg_hz - 1000.0 / 1.4).abs() < 0.01);
        assert_eq!(s.p99_jitter_ms, 3.0);
        assert_eq!(s.drops, 1);
        let empty = stats(&[]);
        assert_eq!(empty.peak_hz, 0.0);
    }
}
