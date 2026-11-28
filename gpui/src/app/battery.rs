//! Battery level over the session: sampled while the app runs, drawn as a line
//! on the device's Overview tab. Nothing is saved.

use super::*;
use super::widgets::panel;
use std::collections::VecDeque;
use std::time::Instant;

/// How often connected mice are read again for their battery.
const REFRESH: Duration = Duration::from_secs(300);
/// About twenty hours of samples.
const MOST: usize = 240;
const HEIGHT: f32 = 96.0;

#[derive(Default)]
pub(super) struct BatteryLog {
    /// Samples per device key, oldest first.
    samples: std::collections::HashMap<String, VecDeque<(Instant, f64)>>,
    /// The sample under the pointer.
    hover: Option<(String, usize)>,
}

impl BatteryLog {
    /// Keeps a reading if the level moved or the last one is old. Says whether
    /// it was kept.
    pub(super) fn record(&mut self, key: &str, at: Instant, percent: f64) -> bool {
        let history = self.samples.entry(key.to_string()).or_default();
        let due = history
            .back()
            .is_none_or(|(then, last)| at.duration_since(*then) >= REFRESH || (last - percent).abs() >= 1.0);
        if due {
            history.push_back((at, percent));
            while history.len() > MOST {
                history.pop_front();
            }
        }
        due
    }
}

/// "just now", "12 min ago", "1 h 5 min ago".
fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", seconds / 60),
        _ => format!("{} h {} min ago", seconds / 3600, (seconds % 3600) / 60),
    }
}

impl AppView {
    /// Logs the level a device's readout holds now.
    pub(super) fn sample_battery(&mut self, key: &str) {
        let level = self.connected_devices().into_iter().find(|(k, _)| k == key).and_then(|(_, r)| r.battery);
        if let Some(level) = level {
            self.battery.record(key, Instant::now(), level);
        }
    }

    /// Reads connected mice again from time to time: their level is otherwise
    /// only as new as the last connect or write.
    pub(super) fn watch_battery(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(REFRESH).await;
            // Not while the app is writing, or streaming a mouse's travel.
            let Ok(Some((service, keys))) = view.update(cx, |v: &mut Self, _| {
                let busy = v.devices.writing.is_some() || v.devices.tab == DeviceTab::Buttons && v.devices.open.is_some();
                let keys: Vec<String> = v
                    .connected_devices()
                    .into_iter()
                    .filter(|(_, r)| r.battery.is_some())
                    .map(|(key, _)| key)
                    .collect();
                let service = v.hid_service();
                Some((service, if busy { Vec::new() } else { keys }))
            }) else {
                return;
            };
            for key in keys {
                // A sleeping mouse fails to answer; the next round tries again.
                let Ok(Ok(device)) = service.connect(&key).await else { continue };
                let readout = DeviceReadout::from_status(&device.status, None, Default::default());
                let updated = view.update(cx, |v: &mut Self, cx| {
                    let Some(Tile { status: TileStatus::Connected(r), .. }) =
                        v.devices.tiles.iter_mut().find(|t| t.key == key)
                    else {
                        return;
                    };
                    let Some(percent) = readout.battery else { return };
                    r.battery = Some(percent);
                    r.charging = readout.charging;
                    v.battery.record(&key, Instant::now(), percent);
                    v.refresh_obs();
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn render_battery_graph(&self, key: &str, charging: bool, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let grid = Hsla { a: 0.12, ..fg };
        let history: Vec<(Instant, f64)> =
            self.battery.samples.get(key).map(|s| s.iter().copied().collect()).unwrap_or_default();
        let title = super::device_overview::card_title("Battery usage", cx);
        let (Some(&(first, _)), Some(&(last, level))) = (history.first(), history.last()) else {
            return panel(cx).child(title).child(div().text_xs().text_color(muted).child("No readings yet."));
        };
        if history.len() < 2 {
            return panel(cx).child(title).child(div().text_xs().text_color(muted).child(
                "The graph appears after a second reading. The battery is read every five minutes while the app is open.",
            ));
        }
        let hovered = self
            .battery
            .hover
            .as_ref()
            .filter(|(device, _)| device == key)
            .and_then(|(_, i)| history.get(*i).map(|sample| (*i, *sample)));
        let reading = match hovered {
            Some((_, (at, percent))) => format!("{percent:.0}% · {}", age(at.elapsed().as_secs())),
            None => format!("{level:.0}%{}", if charging { " · charging" } else { "" }),
        };

        // Placed by time, so a gap while the mouse slept reads as one.
        let span = last.duration_since(first).as_secs_f32().max(1.0);
        let points: Vec<(f32, f32)> = history
            .iter()
            .map(|(at, percent)| {
                (at.duration_since(first).as_secs_f32() / span, 1.0 - (*percent as f32 / 100.0).clamp(0.0, 1.0))
            })
            .collect();
        let line = points.clone();
        let plot = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = |x: f32, y: f32| point(bounds.origin.x + bounds.size.width * x, bounds.origin.y + bounds.size.height * y);
                for y in [0.0, 0.5, 1.0] {
                    window.paint_quad(fill(Bounds::new(at(0.0, y), size(bounds.size.width, px(1.))), grid));
                }
                let mut path = PathBuilder::stroke(px(2.));
                for (i, &(x, y)) in line.iter().enumerate() {
                    if i == 0 {
                        path.move_to(at(x, y));
                    } else {
                        path.line_to(at(x, y));
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, accent);
                }
            },
        )
        .absolute()
        .size_full();

        let mut chart = div().relative().flex_1().h(px(HEIGHT)).child(plot);
        let newest = points.len() - 1;
        for (index, &(x, y)) in points.iter().enumerate() {
            let shown = hovered.map_or(index == newest, |(i, _)| i == index);
            let device = key.to_string();
            chart = chart.child(
                div()
                    .id(SharedString::from(format!("battery-{key}-{index}")))
                    .absolute()
                    .left(relative(x))
                    .top(px(y * HEIGHT - 7.0))
                    .ml(px(-7.))
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(shown, |dot| dot.child(div().size(px(7.)).rounded_full().bg(accent)))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        let here = Some((device.clone(), index));
                        if *over {
                            this.battery.hover = here;
                        } else if this.battery.hover == here {
                            this.battery.hover = None;
                        }
                        cx.notify();
                    })),
            );
        }
        let labels = [100, 50, 0].into_iter().map(|mark| {
            div()
                .absolute()
                .right_0()
                .top(px(HEIGHT * (100 - mark) as f32 / 100.0 - 7.0))
                .text_xs()
                .text_color(muted)
                .child(mark.to_string())
        });

        panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .child(title)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(reading)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .py_2()
                    .pr_2()
                    .child(div().relative().w(px(22.)).h(px(HEIGHT)).children(labels))
                    .child(chart),
            )
            .child(
                h_flex()
                    .justify_between()
                    .pl(px(34.))
                    .text_xs()
                    .text_color(muted)
                    .child(age(first.elapsed().as_secs()))
                    .child(age(last.elapsed().as_secs())),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{age, BatteryLog, MOST, REFRESH};
    use std::time::{Duration, Instant};

    #[test]
    fn keeps_changes_and_periodic_readings() {
        let mut log = BatteryLog::default();
        let start = Instant::now();
        assert!(log.record("m", start, 80.0));
        assert!(!log.record("m", start + Duration::from_secs(60), 80.0));
        assert!(log.record("m", start + Duration::from_secs(90), 79.0));
        assert!(log.record("m", start + Duration::from_secs(90) + REFRESH, 79.0));
        for i in 0..MOST + 5 {
            log.record("m", start + REFRESH * (i as u32 + 3), 50.0);
        }
        assert_eq!(log.samples["m"].len(), MOST);
    }

    #[test]
    fn ages_read_plainly() {
        assert_eq!([age(5), age(720), age(3900)], ["just now", "12 min ago", "1 h 5 min ago"]);
    }
}
