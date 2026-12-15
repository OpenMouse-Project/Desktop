//! Sensitivity (acceleration) curves: a graph beside a speed and gain table,
//! edited freely and written to the mouse in one go with Apply. Used for
//! Keychron's dynamic sensitivity and WALLHACK's custom curve, whose controls
//! come from the shared JS one per number.

use super::*;
use crate::hid::{ControlSpec, Section};
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// Section titles drawn this way, with the control each writes its curve to.
const CURVES: [(&str, &str, &str, &str); 4] = [
    ("Dynamic sensitivity", "keychron.curve", "Speed (IPS)", "Gain"),
    ("Acceleration curve", "x.wall.curve", "Speed (IPS)", "Gain"),
    ("WLMouse · Dynamic DPI", "wl.curve", "Speed (IPS)", "Gain"),
    ("Response curve", "keychron.kb.curve", "Travel (0.1 mm)", "Output"),
];
const GRAPH_HEIGHT: f32 = 200.0;

/// The typed values of the curve on the open device.
pub(super) struct CurveEditor {
    /// Device, section, and the values the boxes started from; a change in any
    /// rebuilds them.
    source: (String, String, Vec<(String, String)>),
    /// Speed and gain boxes, a pair per point.
    inputs: Vec<[Entity<InputState>; 2]>,
    _changes: Vec<Subscription>,
}

/// The limits of one column, from its control.
#[derive(Clone, Copy)]
struct Limits {
    min: f64,
    max: f64,
}

pub(super) fn is_curve(section: &Section) -> bool {
    CURVES.iter().any(|(title, ..)| *title == section.title)
        && section.controls.iter().any(|c| c.id.contains("point/0/") || c.id.contains("curve.0."))
}

/// The speed and gain controls, point by point.
fn points(section: &Section) -> Vec<(&ControlSpec, &ControlSpec)> {
    let find = |i: usize, field: &str| {
        let ends = [format!("point/{i}/{field}"), format!("curve.{i}.{field}")];
        section.controls.iter().find(|c| ends.iter().any(|end| c.id.ends_with(end.as_str())))
    };
    (0..).map_while(|i| Some((find(i, "speed")?, find(i, "gain")?))).collect()
}

fn number(value: &serde_json::Value) -> String {
    let n = value.as_f64().unwrap_or(0.0);
    // Up to four places, without trailing zeros.
    format!("{n:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The typed curve, or why it cannot be written.
fn parse(typed: &[(String, String)], speed: (f64, f64), gain: (f64, f64)) -> Result<Vec<(f64, f64)>, String> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (i, (s, g)) in typed.iter().enumerate() {
        let point = i + 1;
        let read = |text: &str, what: &str, (min, max): (f64, f64)| {
            text.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| crate::i18n::tf("Point {point}: {what} must be between {min} and {max}.", &[("point", &point.to_string()), ("what", crate::i18n::lookup(what).unwrap_or(what)), ("min", &min.to_string()), ("max", &max.to_string())]))
        };
        let s = read(s, "speed", speed)?;
        if s.fract() != 0.0 {
            return Err(crate::i18n::tf("Point {point}: speed must be a whole number.", &[("point", &point.to_string())]));
        }
        if out.last().is_some_and(|(before, _)| s <= *before) {
            return Err(crate::i18n::tf("Point {point}: speed must be higher than the point before.", &[("point", &point.to_string())]));
        }
        out.push((s, read(g, "gain", gain)?));
    }
    Ok(out)
}

impl AppView {
    pub(super) fn rebind_curve_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.curve_editor.take() else { return };
        let source = editor.source;
        let values = editor.inputs.iter().map(|pair| {
            (pair[0].read(cx).value().to_string(), pair[1].read(cx).value().to_string())
        }).collect::<Vec<_>>();
        let mut changes = Vec::new();
        let inputs = values.iter().map(|(speed, gain)| {
            [speed, gain].map(|value| {
                let state = cx.new(|cx| InputState::new(window, cx).default_value(value.clone()));
                changes.push(cx.subscribe(&state, |_: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) { cx.notify(); }
                }));
                state
            })
        }).collect();
        self.curve_editor = Some(CurveEditor { source, inputs, _changes: changes });
    }

    /// Creates the boxes for the curve on the open page (this needs the window,
    /// so it happens before drawing).
    pub(super) fn ensure_curve_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.devices.tiles.get(self.devices.selected).and_then(|tile| {
            let TileStatus::Connected(r) = &tile.status else { return None };
            let section = r.tabs.performance.iter().chain(&r.tabs.advanced).find(|s| is_curve(s))?;
            let values: Vec<(String, String)> =
                points(section).iter().map(|(s, g)| (number(&s.current), number(&g.current))).collect();
            Some((tile.key.clone(), section.title.clone(), values))
        });
        let Some(source) = found else {
            self.curve_editor = None;
            return;
        };
        if self.curve_editor.as_ref().is_some_and(|editor| editor.source == source) {
            return;
        }
        let mut changes = Vec::new();
        let inputs = source
            .2
            .iter()
            .map(|(speed, gain)| {
                [speed, gain].map(|value| {
                    let value = value.clone();
                    let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
                    // The graph follows what is typed.
                    changes.push(cx.subscribe(&state, |_: &mut Self, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    }));
                    state
                })
            })
            .collect();
        self.curve_editor = Some(CurveEditor { source, inputs, _changes: changes });
    }

    pub(super) fn render_curve(&self, section: &Section, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let pairs = points(section);
        let (write_id, x_heading, y_heading) = CURVES
            .iter()
            .find(|(title, ..)| *title == section.title)
            .map_or(("", "", ""), |(_, id, x, y)| (*id, *x, *y));
        let enabled = section.controls.iter().find(|c| c.id.ends_with("/enabled") || c.id == "x.wall.speed");
        let mode = section.controls.iter().find(|c| c.id.ends_with("/mode"));
        // Keychron's presets fix the points; only its custom curve is editable.
        let editable = mode.is_none_or(|c| c.current.as_i64() == Some(0));

        let mut card = panel(cx).child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::lookup(&section.title).map(str::to_string).unwrap_or_else(|| section.title.clone())));
        if let Some(c) = enabled {
            card = card.child(self.render_control(c, cx));
        }
        if let Some(c) = mode {
            let mut row = segmented(cx).w_full();
            for option in &c.options {
                let (id, value) = (c.id.clone(), option.value.clone());
                row = row.child(
                    self.chip(format!("curve-mode-{}", option.label), option.label.clone(), c.current == value, cx, move |this, cx| {
                        this.set_control(id.clone(), value.clone(), cx)
                    })
                    .flex_1()
                    .flex()
                    .justify_center(),
                );
            }
            card = card.child(row);
        }

        let Some(editor) = self.curve_editor.as_ref().filter(|e| e.source.1 == section.title && e.inputs.len() == pairs.len()) else {
            return card.into_any_element();
        };
        let typed: Vec<(String, String)> = editor
            .inputs
            .iter()
            .map(|[s, g]| (s.read(cx).value().to_string(), g.read(cx).value().to_string()))
            .collect();
        let limits = |c: Option<&ControlSpec>, fallback: f64| Limits {
            min: c.and_then(|c| c.min).unwrap_or(0.0),
            max: c.and_then(|c| c.max).unwrap_or(fallback),
        };
        let speed = limits(pairs.first().map(|(s, _)| *s), 200.0);
        let gain = limits(pairs.first().map(|(_, g)| *g), 3.5);
        let curve = parse(&typed, (speed.min, speed.max), (gain.min, gain.max));
        // While the typing is invalid the graph keeps showing the mouse's curve.
        let drawn = curve.clone().unwrap_or_else(|_| {
            pairs.iter().map(|(s, g)| (s.current.as_f64().unwrap_or(0.0), g.current.as_f64().unwrap_or(0.0))).collect()
        });

        let heading = |text: &'static str| div().flex_1().text_xs().text_color(muted).child(crate::i18n::t(text));
        let mut table = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .w(px(260.))
            .child(h_flex().gap_2().child(heading(x_heading)).child(heading(y_heading)));
        for [s, g] in &editor.inputs {
            let boxed = |state: &Entity<InputState>| div().flex_1().min_w_0().child(Input::new(state).disabled(!editable));
            table = table.child(h_flex().gap_2().child(boxed(s)).child(boxed(g)));
        }

        card = card.child(
            h_flex()
                .gap_4()
                .items_center()
                .child(curve_graph(drawn, speed.max, gain.max, cx))
                .child(table),
        );
        if !editable {
            return card
                .child(div().text_xs().text_color(muted).child(crate::i18n::t("This preset fixes the curve. Choose Custom to edit it.")))
                .into_any_element();
        }
        let changed = typed != editor.source.2;
        if let Err(problem) = &curve {
            card = card.child(div().text_xs().text_color(cx.theme().danger).child(crate::i18n::lookup(problem).map(str::to_string).unwrap_or_else(|| problem.clone())));
        }
        let ready = curve.ok().filter(|_| changed);
        card.child(
            Button::new("curve-apply")
                .primary()
                .label(crate::i18n::t("Apply"))
                .disabled(ready.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(points) = &ready {
                        let value: Vec<[f64; 2]> = points.iter().map(|(s, g)| [*s, *g]).collect();
                        this.set_control(write_id.to_string(), serde_json::json!(value), cx);
                    }
                })),
        )
        .into_any_element()
    }
}

/// Gain (up) against speed (across), from zero to the limits.
fn curve_graph(points: Vec<(f64, f64)>, speed_max: f64, gain_max: f64, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let line = cx.theme().primary;
    let grid = Hsla { a: 0.35, ..cx.theme().border };
    let step = if gain_max > 10.0 { (gain_max / 4.0).floor() } else { 1.0 };
    let mut marks: Vec<f64> = (0..=(gain_max / step).floor() as i64).map(|n| n as f64 * step).collect();
    if marks.last() != Some(&gain_max) {
        marks.push(gain_max);
    }
    let labels = marks.iter().map(|mark| {
        let y = GRAPH_HEIGHT * (1.0 - (*mark / gain_max) as f32);
        div().absolute().right_0().top(px(y - 7.0)).text_xs().text_color(muted).child(format!("{mark}"))
    });
    let lines = marks.clone();
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .py_2()
        .child(div().relative().w(px(24.)).h(px(GRAPH_HEIGHT)).children(labels))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = |speed: f64, gain: f64| {
                        point(
                            bounds.origin.x + bounds.size.width * (speed / speed_max).clamp(0.0, 1.0) as f32,
                            bounds.origin.y + bounds.size.height * (1.0 - (gain / gain_max).clamp(0.0, 1.0) as f32),
                        )
                    };
                    for mark in &lines {
                        let left = at(0.0, *mark);
                        window.paint_quad(fill(Bounds::new(left, size(bounds.size.width, px(1.))), grid));
                    }
                    let mut path = PathBuilder::stroke(px(2.));
                    for (i, (speed, gain)) in points.iter().enumerate() {
                        if i == 0 {
                            path.move_to(at(*speed, *gain));
                        } else {
                            path.line_to(at(*speed, *gain));
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, line);
                    }
                },
            )
            .flex_1()
            .h(px(GRAPH_HEIGHT)),
        )
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn typed(points: &[(&str, &str)]) -> Vec<(String, String)> {
        points.iter().map(|(s, g)| (s.to_string(), g.to_string())).collect()
    }

    #[test]
    fn curves_must_rise_in_speed_and_stay_in_range() {
        let ok = parse(&typed(&[("0", "1"), (" 10 ", "1,5")]), (0.0, 200.0), (0.0, 3.5)).unwrap();
        assert_eq!(ok, [(0.0, 1.0), (10.0, 1.5)]);
        for bad in [
            [("0", "1"), ("0", "1")],
            [("10", "1"), ("5", "1")],
            [("0", "1"), ("201", "1")],
            [("0", "1"), ("10", "4")],
            [("0", "1"), ("10.5", "1")],
            [("0", "1"), ("", "1")],
        ] {
            assert!(parse(&typed(&bad), (0.0, 200.0), (0.0, 3.5)).is_err(), "{bad:?}");
        }
    }
}
