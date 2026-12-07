//! Shared Rune vector & `rune-kit` micro-components for `openmouse-ui`.

use rune::{Color, El, Shape, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Callout, CalloutVariant, Keybind, Kit, Progress, RollingText};

/// Compact 26x13 graphical battery indicator (Doc 00 / Doc 02) with dynamic fill and bolt.
pub fn battery_icon(kit: &Kit, pct: u8, charging: bool, low_threshold: u8) -> El {
    let p = pct.min(100);
    let fill_color = if charging || p > low_threshold.saturating_mul(2) {
        kit.c.success.fg
    } else if p > low_threshold {
        kit.c.warning.fg
    } else {
        kit.c.danger.fg
    };
    let fill_w = if p == 0 { 0.0 } else { (16.0 * (p as f32) / 100.0).max(2.0) };
    let body = el()
        .size(22.0, 12.0)
        .radius(3.0)
        .border(1.2, kit.c.text_muted)
        .px(2.0)
        .py(2.0)
        .items_center()
        .child(
            el().size(fill_w, 6.0)
                .radius(1.5)
                .fill(fill_color),
        );
    let cap = el()
        .size(2.0, 5.0)
        .radius(1.0)
        .fill(kit.c.text_muted);
    let mut r = row()
        .items_center()
        .gap(1.5)
        .child(body)
        .child(cap);
    if charging {
        r = r.child(
            text("\u{26A1}")
                .font(rune::TextStyle::new(10.0, 600.0).lh(12.0))
                .color(kit.c.warning.fg),
        );
    }
    r
}

/// Sculpted mouse or mechanical keyboard silhouette with ambient accent glow (Doc 01 / Doc 02).
pub fn device_artwork(kit: &Kit, is_keyboard: bool, accent: Color, compact: bool) -> El {
    let (w, h) = if is_keyboard {
        if compact { (104.0, 48.0) } else { (196.0, 82.0) }
    } else if compact {
        (56.0, 84.0)
    } else {
        (112.0, 156.0)
    };
    let shell_fill = kit.c.layer_02;
    let key_fill = kit.c.layer_03;
    let stroke = kit.c.border_strong;

    if is_keyboard {
        let rows = if compact { 3usize } else { 4usize };
        let cols = if compact { 9usize } else { 13usize };
        let pad = if compact { 5.0 } else { 8.0 };
        let mut grid = col().w_full().h_full().px(pad).py(pad).gap(if compact { 2.5 } else { 4.0 });
        for r in 0..rows {
            let mut krow = row().w_full().grow(1.0).gap(if compact { 2.0 } else { 3.5 });
            for c in 0..cols {
                let is_esc = r == 0 && c == 0;
                let is_space = r + 1 == rows && (cols / 3..=(cols * 2) / 3).contains(&c);
                let fill = if is_esc || is_space { accent.alpha(0.85) } else { key_fill };
                krow = krow.child(
                    el().grow(if is_space { 1.6 } else { 1.0 })
                        .h_full()
                        .radius(if compact { 1.5 } else { 2.5 })
                        .fill(fill),
                );
            }
            grid = grid.child(krow);
        }
        return el()
            .size(w, h)
            .radius(if compact { 6.0 } else { 10.0 })
            .fill(shell_fill)
            .border(1.2, stroke)
            .child(grid);
    }

    // Sculpted mouse vector silhouette using Rune Shape + layered scroll wheel & LED glow.
    let accent_glow = accent.alpha(0.22);
    let shape = {
        let mut sh = Shape::new();
        sh = sh.line([w * 0.5, 6.0], [w * 0.5, h * 0.42], 1.2, rune::LineCap::Round, stroke);
        sh = sh.line([w * 0.14, h * 0.42], [w * 0.86, h * 0.42], 1.0, rune::LineCap::Round, stroke.alpha(0.55));
        sh
    };
    el()
        .size(w, h)
        .radius(w * 0.44)
        .fill(shell_fill)
        .border(1.5, stroke)
        .box_shadow(rune::Shadow {
            x: 0.0,
            y: 4.0,
            blur: 18.0,
            spread: 0.0,
            color: accent_glow,
            inset: false,
        })
        .child(
            rune::canvas_with(move |_size, _scale| shape.clone())
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .inert(),
        )
        .child(
            col()
                .w_full()
                .h_full()
                .items_center()
                .pt(h * 0.14)
                .gap(h * 0.22)
                .child(
                    el().size(w * 0.12, h * 0.18)
                        .radius(w * 0.06)
                        .fill(accent)
                        .border(1.0, kit.c.border_base),
                )
                .child(
                    el().size(w * 0.12, w * 0.12)
                        .radius(w * 0.06)
                        .fill(accent.alpha(0.75)),
                ),
        )
}

/// Badge pill wrapper using `rune_kit::Badge`.
pub fn badge_pill(kit: &Kit, label: &str, variant: BadgeVariant, mono: bool, key: &str) -> El {
    let mut b = Badge::new(label).variant(variant);
    if mono {
        b = b.mono();
    }
    b.build(kit).key(key.to_string())
}

/// Keybind chip wrapper using `rune_kit::Keybind`.
pub fn keybind_chip(kit: &Kit, keys: &[&str], key: &str) -> El {
    Keybind::new(keys).build(kit).key(key.to_string())
}

/// Semantic callout banner using `rune_kit::Callout`.
pub fn callout_box(kit: &Kit, variant: CalloutVariant, title: &str, description: &str, key: &str) -> El {
    Callout::new()
        .variant(variant)
        .title(title)
        .description(description)
        .build(kit)
        .key(key.to_string())
}

/// Animated rolling telemetry readout using `rune_kit::RollingText`.
pub fn rolling_metric(kit: &Kit, key: &str, value: String, font: rune::TextStyle, color: Color) -> El {
    RollingText::new(key, value).font(font).color(color).build(kit)
}

/// Determinate or indeterminate progress bar using `rune_kit::Progress`.
pub fn progress_bar(kit: &Kit, value: Option<f32>, label: &str, key: &str) -> El {
    Progress::new(value).label(label).show_value().build(kit).key(key.to_string())
}
