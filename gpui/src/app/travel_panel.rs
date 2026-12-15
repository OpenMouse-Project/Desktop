//! Live travel of the two magnetic buttons, with each trigger point marked. The
//! mouse is only read while this is on screen and nothing is being written.

use super::*;
use std::collections::VecDeque;
use std::time::Instant;

/// How much history the graphs show.
const WINDOW: Duration = Duration::from_secs(3);
const HEIGHT: f32 = 120.0;

/// What the graphs need to know about a mouse with live travel.
#[derive(Clone, PartialEq)]
pub(super) struct Travel {
    /// Keychron counts travel in levels 0-12; others show a percentage.
    levels: bool,
    /// Each button's trigger point on the graph's scale; none while optical.
    triggers: [Option<f32>; 2],
}

impl Travel {
    pub(super) fn from_panel(panel: &crate::hid::MagneticPanel) -> Option<Self> {
        if !panel.live_depth {
            return None;
        }
        let levels = panel.brand == "Keychron";
        let most = panel.trigger.map(|r| r.max).filter(|n| *n > 0)? as f32;
        let trigger = |side: usize| {
            let button = panel.buttons.get(side)?;
            if button.switch_type.as_deref() == Some("optical") {
                return None;
            }
            let point = button.trigger_point? as f32;
            Some(if levels { point } else { point / most * 100.0 })
        };
        Some(Self { levels, triggers: [trigger(0), trigger(1)] })
    }

    pub(super) fn from_hits(hits: &crate::hid::HitsTravel) -> Self {
        let trigger = |side: usize| hits.triggers.get(side).copied().flatten();
        Self { levels: false, triggers: [trigger(0), trigger(1)] }
    }

    fn top(&self) -> f32 {
        if self.levels {
            12.0
        } else {
            100.0
        }
    }

    /// A reading (percent of full travel) on the graph's scale.
    fn scaled(&self, percent: f32) -> f32 {
        let percent = percent.clamp(0.0, 100.0);
        if self.levels {
            (((percent * 0.65).round() - 5.0) / 5.0).clamp(0.0, 12.0)
        } else {
            percent
        }
    }
}

/// The running graphs.
#[derive(Default)]
pub(super) struct LiveTravel {
    /// The device being read.
    reading: Option<String>,
    samples: VecDeque<(Instant, [f32; 2])>,
    failed: Option<String>,
}

impl AppView {
    /// The device whose travel should be read right now, if any.
    fn travel_wanted(&self) -> Option<String> {
        if !matches!(self.devices.tab, DeviceTab::Buttons | DeviceTab::Advanced) || self.devices.writing.is_some() {
            return None;
        }
        let open = if self.page == Page::Overview {
            self.devices.open.clone()?
        } else if let Some((_, dev)) = self.editing_profile() {
            dev
        } else {
            return None;
        };
        let tile = self.devices.tiles.get(self.devices.selected).filter(|t| t.key == open)?;
        let TileStatus::Connected(r) = &tile.status else { return None };
        let shown = match self.devices.tab {
            DeviceTab::Buttons => r.tabs.magnetic.as_ref().is_some_and(|m| m.live_depth),
            _ => r.tabs.hits_travel.is_some() && self.editing_profile().is_none(),
        };
        (shown && crate::activity::ACTIVITY.is_active()).then(|| tile.key.clone())
    }

    /// Starts reading when the graphs come into view; the loop ends itself when
    /// they leave it.
    pub(super) fn ensure_travel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.travel_wanted() else { return };
        // The time axis slides on every frame, whether or not a reading has
        // arrived, so the line moves smoothly.
        window.request_animation_frame();
        if self.travel.reading.is_some() {
            return;
        }
        self.travel.reading = Some(key.clone());
        self.travel.samples.clear();
        self.travel.failed = None;
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
          // Held while the graphs are up: see `crate::fine_timer`.
          let _precise = crate::fine_timer::FineTimer::start();
          loop {
            if !matches!(view.update(cx, |v: &mut Self, _| v.travel_wanted().as_ref() == Some(&key)), Ok(true)) {
                service.stop_button_depth();
                let _ = view.update(cx, |v: &mut Self, _| v.travel.reading = None);
                return;
            }
            let read = service.button_depth(&key).await;
            let go_on = view.update(cx, |v: &mut Self, _| {
                let now = Instant::now();
                match read {
                    Ok(Ok(samples)) => {
                        v.travel.failed = None;
                        for s in samples {
                            let at = now.checked_sub(Duration::from_millis(s.age_ms.max(0.0) as u64)).unwrap_or(now);
                            v.travel.samples.push_back((at, s.depths));
                        }
                    }
                    // A write can take the device between two reads; try again.
                    Ok(Err(error)) => v.travel.failed = Some(crate::write_safety::problem(&error)),
                    Err(_) => return false,
                }
                while v.travel.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > WINDOW) {
                    v.travel.samples.pop_front();
                }
                true
            });
            if !matches!(go_on, Ok(true)) {
                return;
            }
            // Each call returns when a reading is in, so ask again straight
            // away; only a failing device is given a rest.
            if matches!(view.update(cx, |v: &mut Self, _| v.travel.failed.is_some()), Ok(true)) {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
          }
        })
        .detach();
    }

    pub(super) fn render_travel(&self, travel: &Travel, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let grid = Hsla { a: 0.35, ..cx.theme().border };
        let now = Instant::now();
        let graph = |side: usize, title: &'static str| {
            let trigger = travel.triggers[side];
            let top = travel.top();
            // Across: how long ago. Down: how far the button is pressed.
            let mut points: Vec<(f32, f32)> = self
                .travel
                .samples
                .iter()
                .map(|(at, depths)| {
                    let age = now.duration_since(*at).as_secs_f32() / WINDOW.as_secs_f32();
                    (1.0 - age.min(1.0), travel.scaled(depths[side]) / top)
                })
                .collect();
            if let Some(&(_, depth)) = points.last() {
                points.push((1.0, depth));
            }
            let latest = self.travel.samples.back().map(|(_, d)| travel.scaled(d[side]));
            let pressed = matches!((latest, trigger), (Some(now), Some(at)) if now >= at);
            let reading = match latest {
                None => "-".to_string(),
                Some(n) if travel.levels && n < 0.5 => "-".to_string(),
                Some(n) if travel.levels => format!("{n:.0}"),
                Some(n) => format!("{n:.0}%"),
            };
            let threshold = trigger.map(|t| t / top);
            let step = if travel.levels { 2 } else { 50 };
            let labels = (0..=top as u32).step_by(step).map(|mark| {
                div()
                    .absolute()
                    .right_0()
                    .top(px(HEIGHT * mark as f32 / top - 7.0))
                    .text_xs()
                    .text_color(muted)
                    .child(mark.to_string())
            });
            let lines = (top as u32) / step as u32;
            let plot = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = |x: f32, y: f32| {
                        point(bounds.origin.x + bounds.size.width * x, bounds.origin.y + bounds.size.height * y)
                    };
                    for line in 0..=lines {
                        let y = (line * step as u32) as f32 / top;
                        window.paint_quad(fill(Bounds::new(at(0.0, y), size(bounds.size.width, px(1.))), grid));
                    }
                    if let Some(y) = threshold {
                        // Dashed, so it is not mistaken for the reading.
                        let mut x = 0.0;
                        while x < 1.0 {
                            let dash = Bounds::new(at(x, y), size(px(5.), px(1.)));
                            window.paint_quad(fill(dash, accent));
                            x += 9.0 / f32::from(bounds.size.width).max(9.0);
                        }
                    }
                    // The stretch past the actuation point is drawn in the accent.
                    for pressed in [false, true] {
                        let mut path = PathBuilder::stroke(px(2.));
                        let mut drawing = false;
                        for pair in points.windows(2) {
                            let (from, to) = (pair[0], pair[1]);
                            if threshold.is_some_and(|at| to.1 >= at) != pressed {
                                drawing = false;
                                continue;
                            }
                            if !drawing {
                                path.move_to(at(from.0, from.1));
                                drawing = true;
                            }
                            path.line_to(at(to.0, to.1));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, if pressed { accent } else { fg });
                        }
                    }
                },
            )
            .flex_1()
            .h(px(HEIGHT));
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t(title)))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if pressed { accent } else { fg })
                                .child(reading),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .py_1p5()
                        .child(div().relative().w(px(22.)).h(px(HEIGHT)).children(labels))
                        .child(plot),
                )
        };
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(crate::i18n::t("Live travel")))
            .child(h_flex().gap_4().child(graph(0, "Left button")).child(graph(1, "Right button")));
        let note = match (&self.travel.failed, self.travel.samples.is_empty()) {
            (Some(problem), _) => Some(problem.clone()),
            (None, true) => Some(crate::i18n::t("Press a button to see its travel.").to_string()),
            _ => None,
        };
        card = card.children(note.map(|text| div().text_xs().text_color(muted).child(crate::i18n::lookup(&text).map(str::to_string).unwrap_or(text))));
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::Travel;
    use serde_json::json;

    #[test]
    fn readings_and_triggers_use_the_mouse_scale() {
        let panel = |brand: &str| -> crate::hid::MagneticPanel {
            serde_json::from_value(json!({ "brand": brand, "liveDepth": true, "trigger": { "min": 1, "max": 10 },
                "buttons": [{ "triggerPoint": 5 }, { "triggerPoint": 5, "switchType": "optical" }] }))
            .unwrap()
        };
        let percent = Travel::from_panel(&panel("Lamzu")).unwrap();
        assert_eq!(percent.triggers, [Some(50.0), None]);
        assert_eq!((percent.scaled(40.0), percent.scaled(180.0)), (40.0, 100.0));
        let levels = Travel::from_panel(&panel("Keychron")).unwrap();
        assert_eq!((levels.top(), levels.triggers[0]), (12.0, Some(5.0)));
        assert_eq!((levels.scaled(0.0), levels.scaled(100.0)), (0.0, 12.0));
        assert!(Travel::from_panel(&crate::hid::MagneticPanel::default()).is_none());
    }
}
