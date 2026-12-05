//! Battery level over the session: sampled while the app runs, drawn as a line
//! on the device's Overview tab. Nothing is saved.

use super::*;
use super::widgets::panel;
use std::collections::VecDeque;
use std::time::Instant;

/// How often connected mice are read again for their battery.
const REFRESH: Duration = Duration::from_secs(300);
/// Shorter retry cadence while a connected wireless mouse is asleep (e.g.
/// Razer `status 0x04` timeout), so its battery updates promptly once woken
/// instead of waiting up to `REFRESH`.
const SLEEP_RETRY_ACTIVE: Duration = Duration::from_secs(15);
const SLEEP_RETRY_IDLE: Duration = Duration::from_secs(60);
/// About twenty hours of samples.
const MOST: usize = 240;
const HEIGHT: f32 = 96.0;

#[derive(Default)]
pub(super) struct BatteryLog {
    /// Samples per device key, oldest first.
    samples: std::collections::HashMap<String, VecDeque<(Instant, f64)>>,
    /// The sample under the pointer.
    hover: Option<(String, usize)>,
    /// Devices that already fired a low-battery alert; cleared once they
    /// start charging or rise comfortably above the threshold.
    alerted: std::collections::HashSet<String>,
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

    /// Returns `true` the first time `key` drops to or below `threshold` while
    /// discharging. Re-arms once the device starts charging or rises above
    /// `threshold + 5` so noisy readings near the boundary do not spam alerts.
    pub(super) fn should_alert(&mut self, key: &str, percent: u8, charging: bool, threshold: u8) -> bool {
        if charging || percent > threshold.saturating_add(5) {
            self.alerted.remove(key);
            return false;
        }
        if percent <= threshold {
            return self.alerted.insert(key.to_string());
        }
        false
    }

    pub(super) fn reset_alerts(&mut self) {
        self.alerted.clear();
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

/// Picks the mouse whose battery should be shown in the system tray.
///
/// Each entry is `(key, is_connected_mouse, has_battery)`.
/// - When active-mouse tracking is supported and the last-used mouse matches a
///   connected mouse, that mouse wins (returning `None` if it is wired / has no
///   battery so another mouse's battery is not shown in its place).
/// - Otherwise (before any mouse moves, on platforms without raw-input tracking,
///   or when the last-used mouse is not in the list), falls back to the open
///   mouse if it has a battery, or the first connected mouse with a battery.
fn choose_tray_battery(
    tiles: &[(&str, bool, bool)],
    active: Option<&str>,
    open: Option<&str>,
    follows: bool,
) -> Option<usize> {
    if follows {
        if let Some(active_key) = active {
            if let Some((i, &(_, _, has_battery))) =
                tiles.iter().enumerate().find(|(_, (key, connected, _))| *connected && *key == active_key)
            {
                return has_battery.then_some(i);
            }
        }
    }
    let with_battery = |wanted: Option<&str>| {
        tiles.iter().position(|(key, connected, has_battery)| *connected && *has_battery && Some(*key) == wanted)
    };
    with_battery(open).or_else(|| tiles.iter().position(|(_, connected, has_battery)| *connected && *has_battery))
}

impl AppView {
    /// Pushes the active mouse's battery readout to the system tray.
    pub fn refresh_tray_battery(&self) {
        if !self.settings.tray_battery_enabled {
            crate::tray::set_battery(None);
            return;
        }
        let tiles: Vec<(&str, bool, bool)> = self
            .devices
            .tiles
            .iter()
            .map(|t| match &t.status {
                TileStatus::Connected(r) if !t.keyboard => (t.key.as_str(), true, r.battery.is_some()),
                _ => (t.key.as_str(), false, false),
            })
            .collect();
        let active = crate::active_mouse::last_key();
        let chosen = choose_tray_battery(&tiles, active.as_deref(), self.devices.open.as_deref(), crate::active_mouse::SUPPORTED);
        let status = chosen.and_then(|i| {
            let tile = &self.devices.tiles[i];
            let TileStatus::Connected(r) = &tile.status else { return None };
            let percent = r.battery?.round().clamp(0.0, 100.0) as u8;
            Some(crate::tray::BatteryStatus {
                name: tile.name.clone(),
                percent,
                charging: r.charging,
                theme: self.settings.tray_battery_theme,
                alert_threshold: self.settings.low_battery_threshold,
            })
        });
        crate::tray::set_battery(status);
    }

    /// Name of the active (or first connected) wireless mouse, for alert previews.
    pub(super) fn active_battery_mouse_name(&self) -> Option<String> {
        let tiles: Vec<(&str, bool, bool)> = self
            .devices
            .tiles
            .iter()
            .map(|t| match &t.status {
                TileStatus::Connected(r) if !t.keyboard => (t.key.as_str(), true, r.battery.is_some()),
                _ => (t.key.as_str(), false, false),
            })
            .collect();
        let active = crate::active_mouse::last_key();
        choose_tray_battery(&tiles, active.as_deref(), self.devices.open.as_deref(), crate::active_mouse::SUPPORTED)
            .or_else(|| tiles.iter().position(|(_, connected, has_battery)| *connected && *has_battery))
            .map(|i| self.devices.tiles[i].name.clone())
    }

    /// Shows an on-screen low-battery warning card (and optional chime).
    pub(super) fn notify_low_battery(&mut self, name: &str, percent: u8, cx: &mut Context<Self>) {
        self.overlay = crate::overlay::show_battery(
            cx,
            self.overlay.take(),
            name.to_string(),
            percent,
            self.settings.overlay_corner,
        );
        if self.settings.overlay_sound {
            crate::audio::play(crate::audio::Chime::Error);
        }
    }

    /// Fires a one-shot alert for any connected wireless mouse at or below the
    /// configured low-battery threshold.
    pub(super) fn check_low_battery_alerts(&mut self, cx: &mut Context<Self>) {
        if !self.settings.low_battery_alert {
            self.battery.reset_alerts();
            return;
        }
        let threshold = self.settings.low_battery_threshold;
        let readings: Vec<(String, String, u8, bool)> = self
            .devices
            .tiles
            .iter()
            .filter_map(|t| {
                let TileStatus::Connected(r) = &t.status else { return None };
                if t.keyboard {
                    return None;
                }
                let percent = r.battery?.round().clamp(0.0, 100.0) as u8;
                Some((t.key.clone(), t.name.clone(), percent, r.charging))
            })
            .collect();
        for (key, name, percent, charging) in readings {
            if self.battery.should_alert(&key, percent, charging, threshold) {
                self.notify_low_battery(&name, percent, cx);
            }
        }
    }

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
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let mut sleeping: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut last_full = Instant::now();
            loop {
                if sleeping.is_empty() {
                    let wait = REFRESH.saturating_sub(last_full.elapsed());
                    if !wait.is_zero() {
                        executor.timer(wait).await;
                    }
                } else {
                    let remaining = REFRESH.saturating_sub(last_full.elapsed());
                    let active = SLEEP_RETRY_ACTIVE.min(remaining.max(Duration::from_secs(1)));
                    let idle = SLEEP_RETRY_IDLE.min(remaining.max(Duration::from_secs(1)));
                    crate::activity::ACTIVITY.sleep(&executor, active, idle).await;
                }
                let full_due = last_full.elapsed() >= REFRESH;
                // Not while the app is writing, or streaming a mouse's travel.
                let Ok(Some((service, keys))) = view.update(cx, |v: &mut Self, _| {
                    let busy = v.devices.writing.is_some() || v.devices.tab == DeviceTab::Buttons && v.devices.open.is_some();
                    let connected: Vec<String> = v
                        .connected_devices()
                        .into_iter()
                        .filter(|(_, r)| r.battery.is_some())
                        .map(|(key, _)| key)
                        .collect();
                    let keys: Vec<String> = if busy {
                        Vec::new()
                    } else if full_due {
                        connected
                    } else {
                        connected.into_iter().filter(|k| sleeping.contains(k)).collect()
                    };
                    let service = v.hid_service();
                    Some((service, keys))
                }) else {
                    return;
                };
                if full_due {
                    last_full = Instant::now();
                }
                for key in keys {
                    match service.connect(&key).await {
                        Ok(Ok(device)) => {
                            sleeping.remove(&key);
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
                                v.refresh_tray_battery();
                                v.check_low_battery_alerts(cx);
                                cx.notify();
                            });
                            if updated.is_err() {
                                return;
                            }
                        }
                        Ok(Err(error)) if super::device_io::is_sleep_timeout_error(&error) => {
                            sleeping.insert(key);
                        }
                        _ => {
                            sleeping.remove(&key);
                        }
                    }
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
    use super::{age, choose_tray_battery, BatteryLog, MOST, REFRESH};
    use std::time::{Duration, Instant};

    #[test]
    fn tray_battery_follows_active_mouse_and_falls_back_cleanly() {
        let tiles = [("wired", true, false), ("slx", true, true), ("ulx", true, true)];
        // Active wireless mouse wins over open mouse.
        assert_eq!(choose_tray_battery(&tiles, Some("ulx"), Some("slx"), true), Some(2));
        // Active wired mouse clears tray battery instead of showing another mouse.
        assert_eq!(choose_tray_battery(&tiles, Some("wired"), Some("slx"), true), None);
        // Before any mouse moves (or on macOS), prefer open mouse then first wireless.
        assert_eq!(choose_tray_battery(&tiles, None, Some("ulx"), true), Some(2));
        assert_eq!(choose_tray_battery(&tiles, None, None, true), Some(1));
        assert_eq!(choose_tray_battery(&tiles, Some("ulx"), Some("slx"), false), Some(1));
        // Unrecognized active mouse falls back to connected wireless mouse.
        assert_eq!(choose_tray_battery(&tiles, Some("other"), None, true), Some(1));
    }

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
    fn low_battery_alert_fires_once_and_rearms_after_recovery() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert("m", 25, false, 20));
        // Drops to threshold: fires once.
        assert!(log.should_alert("m", 20, false, 20));
        // Repeated readings at or below threshold do not re-fire.
        assert!(!log.should_alert("m", 18, false, 20));
        // Small bounce inside hysteresis band (21..=25) does not re-arm.
        assert!(!log.should_alert("m", 23, false, 20));
        assert!(!log.should_alert("m", 19, false, 20));
        // Charging re-arms the alert.
        assert!(!log.should_alert("m", 19, true, 20));
        assert!(log.should_alert("m", 19, false, 20));
        // Rising above threshold + 5 also re-arms.
        assert!(!log.should_alert("m", 26, false, 20));
        assert!(log.should_alert("m", 20, false, 20));
    }

    #[test]
    fn ages_read_plainly() {
        assert_eq!([age(5), age(720), age(3900)], ["just now", "12 min ago", "1 h 5 min ago"]);
    }
}
