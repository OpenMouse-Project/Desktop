use rune::{Color, El, LineCap, Shape, el};

/// Crisp 14x14pt geometric icons (1.5pt stroke, monochrome), drawn as `canvas(Shape)`.
/// Coordinates live in a 0..14 box; stroke widths stay in points.
const S: f32 = 14.0;
const W: f32 = 1.5;

fn wrap(shape: Shape) -> El {
    el().size(S, S).child(rune::canvas(shape).size(S, S))
}

fn circle_pts(cx: f32, cy: f32, r: f32) -> Vec<[f32; 2]> {
    (0..16)
        .map(|i| {
            let t = (i as f32) * std::f32::consts::TAU / 16.0;
            [cx + r * t.cos(), cy + r * t.sin()]
        })
        .collect()
}

fn arc_pts(cx: f32, cy: f32, r: f32, from_deg: f32, sweep_deg: f32, steps: usize) -> Vec<[f32; 2]> {
    (0..=steps)
        .map(|i| {
            let t = (from_deg + sweep_deg * (i as f32) / (steps as f32)).to_radians();
            [cx + r * t.cos(), cy + r * t.sin()]
        })
        .collect()
}

pub fn icon_mouse(color: Color) -> El {
    let body = "M7 1.6 C9.6 1.6 11.2 3.4 11.2 6.2 L11.2 7.8 C11.2 10.8 9.6 12.4 7 12.4 \
                C4.4 12.4 2.8 10.8 2.8 7.8 L2.8 6.2 C2.8 3.4 4.4 1.6 7 1.6 Z";
    wrap(
        Shape::new()
            .stroke_svg(body, W, LineCap::Round, color)
            .line([7.0, 1.6], [7.0, 5.4], W, LineCap::Round, color),
    )
}

pub fn icon_keyboard(color: Color) -> El {
    let body = "M1.8 4.4 C1.8 3.5 2.5 2.8 3.4 2.8 L10.6 2.8 C11.5 2.8 12.2 3.5 12.2 4.4 \
                L12.2 9.6 C12.2 10.5 11.5 11.2 10.6 11.2 L3.4 11.2 C2.5 11.2 1.8 10.5 1.8 9.6 Z";
    let mut shape = Shape::new().stroke_svg(body, W, LineCap::Round, color);
    for row_y in [4.4f32, 6.6] {
        for key_x in [3.5f32, 5.7, 7.9, 10.1] {
            shape = shape.rounded_rect([key_x, row_y, 1.2, 1.2], 0.6, color);
        }
    }
    shape = shape.rounded_rect([4.2, 8.9, 5.6, 1.2], 0.6, color);
    wrap(shape)
}

/// Devices nav: three vertical sliders with knobs.
pub fn icon_sliders(color: Color) -> El {
    let mut shape = Shape::new();
    for (x, cy) in [(4.0f32, 8.6f32), (7.0, 4.8), (10.0, 7.2)] {
        shape = shape
            .line([x, 2.2], [x, cy - 2.1], W, LineCap::Round, color)
            .line([x, cy + 2.1], [x, 11.8], W, LineCap::Round, color)
            .stroke_with(circle_pts(x, cy, 1.7), true, W, LineCap::Round, color);
    }
    wrap(shape)
}

/// Profiles nav: stacked layers (diamond over two chevrons).
pub fn icon_layers(color: Color) -> El {
    wrap(
        Shape::new()
            .stroke_with(
                vec![[7.0, 2.0], [12.0, 4.6], [7.0, 7.2], [2.0, 4.6]],
                true,
                W,
                LineCap::Round,
                color,
            )
            .stroke(vec![[2.4, 7.4], [7.0, 10.0], [11.6, 7.4]], W, color)
            .stroke(vec![[2.4, 9.8], [7.0, 12.4], [11.6, 9.8]], W, color),
    )
}

/// Hardware Lab nav: activity / pulse polyline.
pub fn icon_activity(color: Color) -> El {
    wrap(Shape::new().stroke(
        vec![
            [1.8, 7.0],
            [4.8, 7.0],
            [6.6, 3.2],
            [9.2, 10.8],
            [10.8, 7.0],
            [12.2, 7.0],
        ],
        W,
        color,
    ))
}

/// Settings nav: gear — hub ring with eight spokes.
pub fn icon_settings(color: Color) -> El {
    let mut shape = Shape::new().stroke_with(circle_pts(7.0, 7.0, 2.5), true, W, LineCap::Round, color);
    for i in 0..8 {
        let t = (i as f32) * std::f32::consts::TAU / 8.0;
        let (c, s) = (t.cos(), t.sin());
        shape = shape.line([7.0 + 3.4 * c, 7.0 + 3.4 * s], [7.0 + 5.1 * c, 7.0 + 5.1 * s], W, LineCap::Round, color);
    }
    wrap(shape)
}

/// USB Routing: trident — stem, ring at top, two forked branches with arrow tips.
pub fn icon_usb(color: Color) -> El {
    wrap(
        Shape::new()
            .stroke_with(circle_pts(7.0, 3.0, 1.6), true, W, LineCap::Round, color)
            .line([7.0, 4.6], [7.0, 12.0], W, LineCap::Round, color)
            .stroke(vec![[7.0, 8.0], [4.4, 10.2], [4.4, 12.0]], W, color)
            .stroke(vec![[7.0, 10.4], [9.8, 11.2], [10.6, 8.6]], W, color)
            .line([3.4, 11.6], [5.4, 11.6], W, LineCap::Round, color),
    )
}

/// Rescan: 270-degree refresh arc with an arrowhead at the top.
pub fn icon_refresh(color: Color) -> El {
    let tip = [7.0f32, 1.75];
    wrap(
        Shape::new()
            .stroke(arc_pts(7.0, 7.0, 5.25, 0.0, 270.0, 24), W, color)
            .line(tip, [tip[0] - 2.8, tip[1] + 1.4], W, LineCap::Round, color)
            .line(tip, [tip[0] - 1.2, tip[1] + 2.8], W, LineCap::Round, color),
    )
}
