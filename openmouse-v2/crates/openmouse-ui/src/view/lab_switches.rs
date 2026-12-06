use crate::state::AppState;
use crate::theme::{META, TITLE, chart_grid};
use crate::view::{plot_bg, with_specular};
use rune::{El, col, el, row, text};
use rune_kit::Kit;

const BUCKETS: usize = 25;
const VIEW_BUCKETS: usize = 30;
const PAD: f32 = 16.0;

pub fn recommended_debounce_ms(samples: &[f64]) -> u32 {
    let bounce_max = samples.iter().cloned().filter(|v| *v < 15.0).fold(0.0f64, f64::max);
    let rec = (bounce_max * 1.5).ceil() as i64;
    rec.clamp(4, 30) as u32
}

pub fn histogram(samples: &[f64]) -> Vec<u32> {
    let mut buckets = vec![0u32; BUCKETS];
    for v in samples {
        let idx = ((v / 2.0) as usize).min(BUCKETS - 1);
        buckets[idx] += 1;
    }
    buckets
}

fn kpi(kit: &Kit, label: &str, value: String) -> El {
    col()
        .grow(1.0)
        .gap(2.0)
        .child(text(value).font(TITLE).color(kit.c.text_base))
        .child(text(label.to_uppercase()).font(crate::theme::MICRO).color(kit.c.text_muted))
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let samples: Vec<f64> = s.switch_samples.iter().copied().collect();
    // View buckets are 4 ms wide (0-120+ ms) so ordinary click intervals don't all clamp into
    // the final bucket the way the old 48 ms domain did.
    let mut buckets = vec![0u32; VIEW_BUCKETS];
    for v in &samples {
        buckets[((v / 4.0) as usize).min(VIEW_BUCKETS - 1)] += 1;
    }
    let max_count = buckets.iter().copied().max().unwrap_or(1).max(1) as f32;
    let danger = kit.c.danger.fg;
    let accent = kit.c.bg_accent;
    let grid = chart_grid(kit);
    let buckets_c = buckets.clone();
    let canvas = rune::canvas_with(move |size, _scale| {
        let (w, h) = (size[0].max(10.0), size[1].max(10.0));
        let x0 = PAD;
        let x1 = (w - PAD).max(x0 + 10.0);
        let yb = h - PAD;
        let top = PAD;
        let mut shape = rune::Shape::new();
        // Baseline.
        shape = shape.line([x0, yb], [x1, yb], 1.0, rune::LineCap::Butt, grid);
        let bw = (x1 - x0) / VIEW_BUCKETS as f32;
        for (i, count) in buckets_c.iter().enumerate() {
            let bh = (*count as f32 / max_count) * (yb - top);
            if bh <= 0.5 {
                continue;
            }
            let x = x0 + i as f32 * bw;
            let color = if (i as f64) * 4.0 < 15.0 { danger } else { accent };
            let r = 3.0f32.min(bh);
            shape = shape.rounded_rect_corners([x + 1.0, yb - bh, bw - 2.0, bh], [r, r, 0.0, 0.0], color);
        }
        // Dashed 15 ms bounce-threshold line (6pt dash / 4pt gap).
        let tx = x0 + (15.0 / 120.0) * (x1 - x0);
        let mut y = top;
        while y < yb {
            let ye = (y + 6.0).min(yb);
            shape = shape.line([tx, y], [tx, ye], 1.0, rune::LineCap::Butt, danger.alpha(0.85));
            y += 10.0;
        }
        shape
    })
    .w_full()
    .h_full()
    .key("om/lab/switches_canvas");

    let rec = recommended_debounce_ms(&samples);
    let bounces = samples.iter().filter(|v| **v < 15.0).count();
    // Proportional X-axis tick row: grow weights are the ms gaps (15 / 25 / 40 / 40).
    let tick = |label: &'static str| text(label.to_string()).font(META).color(kit.c.text_muted);
    col()
        .key("om/lab/switches")
        .child(with_specular(
            kit,
            el()
                .key("om/lab/switches_wrap")
                .w_full()
                .h(220.0)
                .radius(8.0)
                .fill(plot_bg(kit))
                .border(1.0, kit.c.border_base)
                .child(canvas),
        ))
        .child(
            row()
                .key("om/lab/switches_ticks")
                .w_full()
                .h(18.0)
                .items_center()
                .px(2.0)
                .child(tick("0 ms"))
                .child(el().grow(15.0))
                .child(tick("15 ms"))
                .child(el().grow(25.0))
                .child(tick("40 ms"))
                .child(el().grow(40.0))
                .child(tick("80 ms"))
                .child(el().grow(40.0))
                .child(tick("120+ ms")),
        )
        .child(
            row()
                .key("om/lab/switches_kpis")
                .w_full()
                .gap(16.0)
                .pt(14.0)
                .pb(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_weak)
                .child(kpi(kit, "Bounces <15ms", format!("{bounces}")))
                .child(kpi(kit, "Recommended debounce", format!("{rec} ms")))
                .child(kpi(kit, "Samples", format!("{}", samples.len()))),
        )
        .child(
            text(if samples.is_empty() {
                "Click to measure\u{2026}"
            } else {
                "Click-interval histogram (4 ms buckets, 0-120+ ms); red zone (<15 ms) suggests mechanical double-click bounce."
            })
            .font(META)
            .color(kit.c.text_muted)
            .wrap()
            .w_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_recommendation() {
        assert_eq!(recommended_debounce_ms(&[100.0, 120.0]), 4);
        assert_eq!(recommended_debounce_ms(&[8.0, 100.0]), 12);
        assert_eq!(recommended_debounce_ms(&[14.0]), 21);
        assert_eq!(recommended_debounce_ms(&[14.9, 200.0]), 23);
    }

    #[test]
    fn histogram_buckets() {
        let h = histogram(&[1.0, 3.0, 100.0]);
        assert_eq!(h.len(), 25);
        assert_eq!(h[0], 1);
        assert_eq!(h[1], 1);
        assert_eq!(h[24], 1);
    }
}
