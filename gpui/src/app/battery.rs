//! Persistent battery history: sampled while the app runs, saved across restarts
//! in `<config_dir>/openmouse/battery-history.json`, and drawn on a fixed
//! calendar/clock timeline (`24h` / `7d` / `30d`) on the device's Overview tab.

use super::*;
use super::widgets::panel;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// How often connected mice are read again for their battery.
const REFRESH: Duration = Duration::from_secs(300);
/// Shorter retry cadence while a connected wireless mouse is asleep (e.g.
/// Razer `status 0x04` timeout), so its battery updates promptly once woken
/// instead of waiting up to `REFRESH`.
const SLEEP_RETRY_ACTIVE: Duration = Duration::from_secs(15);
const SLEEP_RETRY_IDLE: Duration = Duration::from_secs(60);
/// Keep up to 30 days of battery history per device.
const RETENTION_SECS: u64 = 30 * 86_400;
/// Upper bound per device (30 days at 5-minute intervals is 8,640 samples).
const MAX_SAMPLES: usize = 9_000;
/// Cap interactive hover targets so 7d/30d views stay light to lay out.
const MAX_HOVER_TARGETS: usize = 96;
const HEIGHT: f32 = 96.0;
const HISTORY_FILE: &str = "battery-history.json";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct BatterySample {
    /// Unix timestamp in seconds.
    pub(super) at: u64,
    pub(super) percent: f64,
    #[serde(default)]
    pub(super) charging: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BatteryRange {
    #[default]
    Day,
    Week,
    Month,
}

impl BatteryRange {
    const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    fn label(self) -> &'static str {
        match self {
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
        }
    }

    fn empty_label(self) -> &'static str {
        match self {
            Self::Day => "No readings in the last 24 hours.",
            Self::Week => "No readings in the last 7 days.",
            Self::Month => "No readings in the last 30 days.",
        }
    }

    fn secs(self) -> u64 {
        match self {
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
            Self::Month => 30 * 86_400,
        }
    }

    /// Larger gaps between samples break the line so offline/closed periods read
    /// as gaps instead of straight bridges.
    fn gap_secs(self) -> u64 {
        match self {
            Self::Day => 30 * 60,
            Self::Week => 3 * 3600,
            Self::Month => 12 * 3600,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct StoredBatteryHistory {
    #[serde(default)]
    devices: HashMap<String, Vec<BatterySample>>,
}

#[derive(Default)]
pub(super) struct BatteryLog {
    /// Samples per device key, oldest first.
    samples: HashMap<String, VecDeque<BatterySample>>,
    /// Selected time window for the graph.
    range: BatteryRange,
    /// The hovered sample `(device_key, unix_timestamp)`.
    hover: Option<(String, u64)>,
    /// Devices that already fired a low-battery alert; cleared once they
    /// start charging or rise comfortably above the threshold.
    alerted: std::collections::HashSet<String>,
    /// Whether changes should be written to disk (off in `Default::default()` for tests).
    persist: bool,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn history_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join(HISTORY_FILE))
}

impl BatteryLog {
    /// Loads saved battery history from disk, pruning entries older than 30 days.
    pub(super) fn load() -> Self {
        let mut log = history_path()
            .map(|p| Self::load_from(&p, now_unix()))
            .unwrap_or_default();
        log.persist = true;
        log
    }

    fn load_from(path: &Path, now: u64) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(stored) = serde_json::from_str::<StoredBatteryHistory>(&raw) else {
            return Self::default();
        };
        let cutoff = now.saturating_sub(RETENTION_SECS);
        let mut samples = HashMap::new();
        for (key, mut list) in stored.devices {
            list.sort_by_key(|s| s.at);
            list.retain(|s| s.at >= cutoff && s.at <= now.saturating_add(300));
            if list.len() > MAX_SAMPLES {
                let drop = list.len() - MAX_SAMPLES;
                list.drain(..drop);
            }
            if !list.is_empty() {
                samples.insert(key, VecDeque::from(list));
            }
        }
        Self {
            samples,
            ..Self::default()
        }
    }

    fn save(&self) {
        if let Some(path) = history_path() {
            self.save_to(&path);
        }
    }

    fn save_to(&self, path: &Path) {
        let stored = StoredBatteryHistory {
            devices: self
                .samples
                .iter()
                .map(|(k, v)| (k.clone(), v.iter().copied().collect()))
                .collect(),
        };
        let Ok(json) = serde_json::to_string(&stored) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            if std::fs::rename(&tmp, path).is_err() {
                let _ = std::fs::write(path, &json);
                let _ = std::fs::remove_file(&tmp);
            }
        } else {
            let _ = std::fs::write(path, &json);
        }
    }

    /// Keeps a reading if the level moved, charging changed, or the last one is
    /// old. Says whether it was kept.
    pub(super) fn record(&mut self, key: &str, at: u64, percent: f64, charging: bool) -> bool {
        let percent = percent.clamp(0.0, 100.0);
        let cutoff = at.saturating_sub(RETENTION_SECS);
        let history = self.samples.entry(key.to_string()).or_default();
        while history.front().is_some_and(|s| s.at < cutoff) {
            history.pop_front();
        }
        let due = history.back().is_none_or(|last| {
            at.saturating_sub(last.at) >= REFRESH.as_secs()
                || (last.percent - percent).abs() >= 1.0
                || last.charging != charging
        });
        if due {
            if history.back().is_some_and(|last| last.at == at) {
                history.pop_back();
            }
            history.push_back(BatterySample { at, percent, charging });
            while history.len() > MAX_SAMPLES {
                history.pop_front();
            }
            if self.persist {
                self.save();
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CalendarTime {
    year: i32,
    /// 1..=12
    month: u8,
    /// 1..=31
    day: u8,
    /// 0 = Sun .. 6 = Sat
    weekday: u8,
    hour: u8,
    minute: u8,
}

/// Padded ISO C `struct tm` layout: the first 9 `i32` fields are standardized
/// across Windows UCRT, glibc, musl, and macOS, while the trailing padding
/// leaves ample room for BSD/glibc `tm_gmtoff` and `tm_zone`.
#[repr(C)]
struct CTm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    _pad: [u64; 8],
}

fn utc_calendar(unix: u64) -> CalendarTime {
    let (days, rest) = ((unix / 86_400) as i64, unix % 86_400);
    let weekday = (days + 4).rem_euclid(7) as u8; // 1970-01-01 was Thursday (4)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    CalendarTime {
        year,
        month,
        day,
        weekday,
        hour: (rest / 3600) as u8,
        minute: ((rest % 3600) / 60) as u8,
    }
}

fn local_calendar(unix: u64) -> CalendarTime {
    let time = unix as i64;
    let mut tm = CTm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 1,
        tm_mon: 0,
        tm_year: 70,
        tm_wday: 4,
        tm_yday: 0,
        tm_isdst: 0,
        _pad: [0; 8],
    };

    #[cfg(windows)]
    let ok = {
        extern "C" {
            fn _localtime64_s(tm: *mut CTm, time: *const i64) -> i32;
        }
        unsafe { _localtime64_s(&mut tm, &time) == 0 }
    };

    #[cfg(unix)]
    let ok = {
        extern "C" {
            fn localtime_r(time: *const i64, tm: *mut CTm) -> *mut CTm;
        }
        unsafe { !localtime_r(&time, &mut tm).is_null() }
    };

    #[cfg(not(any(windows, unix)))]
    let ok = false;

    if ok {
        CalendarTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1).clamp(1, 12) as u8,
            day: tm.tm_mday.clamp(1, 31) as u8,
            weekday: tm.tm_wday.rem_euclid(7) as u8,
            hour: tm.tm_hour.clamp(0, 23) as u8,
            minute: tm.tm_min.clamp(0, 59) as u8,
        }
    } else {
        utc_calendar(unix)
    }
}

fn short_month(month: u8) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS.get(month.saturating_sub(1) as usize).copied().unwrap_or("")
}

fn short_weekday(weekday: u8) -> &'static str {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    DAYS.get(weekday as usize).copied().unwrap_or("")
}

fn format_clock_12h(hour: u8, minute: u8) -> String {
    let (h, suffix) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{h}:{minute:02} {suffix}")
}

fn format_axis_tick(unix: u64, range: BatteryRange, is_now: bool) -> String {
    if is_now {
        return match range {
            BatteryRange::Day => "Now".to_string(),
            BatteryRange::Week | BatteryRange::Month => "Today".to_string(),
        };
    }
    let cal = local_calendar(unix);
    match range {
        BatteryRange::Day => format_clock_12h(cal.hour, cal.minute),
        BatteryRange::Week => format!("{} {}", short_weekday(cal.weekday), cal.day),
        BatteryRange::Month => format!("{} {}", short_month(cal.month), cal.day),
    }
}

fn format_sample_time(at: u64, now: u64) -> String {
    let diff = now.saturating_sub(at);
    if diff < 60 {
        return "just now".to_string();
    }
    let cal = local_calendar(at);
    let clock = format_clock_12h(cal.hour, cal.minute);
    let today = local_calendar(now);
    if cal.year == today.year && cal.month == today.month && cal.day == today.day {
        return format!("Today {clock}");
    }
    let yesterday = local_calendar(now.saturating_sub(86_400));
    if cal.year == yesterday.year && cal.month == yesterday.month && cal.day == yesterday.day {
        return format!("Yesterday {clock}");
    }
    format!("{} {}, {clock}", short_month(cal.month), cal.day)
}

/// Splits plotted points into contiguous segments whenever adjacent samples are
/// separated by more than `max_gap_secs`.
fn split_segments(samples: &[BatterySample], start: u64, span: f32, max_gap_secs: u64) -> Vec<Vec<(f32, f32)>> {
    let mut segments: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    let mut prev_at: Option<u64> = None;

    for s in samples {
        if let Some(prev) = prev_at {
            if s.at.saturating_sub(prev) > max_gap_secs && !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        }
        let x = ((s.at.saturating_sub(start)) as f32 / span).clamp(0.0, 1.0);
        let y = 1.0 - (s.percent as f32 / 100.0).clamp(0.0, 1.0);
        current.push((x, y));
        prev_at = Some(s.at);
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

/// Downsamples visible samples to at most `max_targets` evenly distributed hover
/// targets across the chart, always retaining the newest sample.
fn downsample_hover_targets(samples: &[BatterySample], start: u64, span: f32, max_targets: usize) -> Vec<(BatterySample, f32, f32)> {
    let to_point = |s: BatterySample| {
        let x = ((s.at.saturating_sub(start)) as f32 / span).clamp(0.0, 1.0);
        let y = 1.0 - (s.percent as f32 / 100.0).clamp(0.0, 1.0);
        (s, x, y)
    };
    if samples.len() <= max_targets || max_targets < 2 {
        return samples.iter().copied().map(to_point).collect();
    }
    let last_idx = samples.len() - 1;
    let mut out = Vec::with_capacity(max_targets);
    let mut last_pushed = usize::MAX;
    for slot in 0..max_targets {
        let idx = if slot == max_targets - 1 {
            last_idx
        } else {
            (slot * last_idx) / (max_targets - 1)
        };
        if idx != last_pushed {
            out.push(to_point(samples[idx]));
            last_pushed = idx;
        }
    }
    out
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
        let reading = self
            .connected_devices()
            .into_iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, r)| r.battery.map(|level| (level, r.charging)));
        if let Some((level, charging)) = reading {
            self.battery.record(key, now_unix(), level, charging);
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
                                v.battery.record(&key, now_unix(), percent, readout.charging);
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
        let border = cx.theme().border;
        let grid = Hsla { a: 0.12, ..fg };
        let vgrid = Hsla { a: 0.07, ..fg };
        let range = self.battery.range;
        let now = now_unix();
        let span_secs = range.secs();
        let start = now.saturating_sub(span_secs);
        let span = span_secs as f32;

        let full_samples: Vec<BatterySample> = self
            .battery
            .samples
            .get(key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let visible: Vec<BatterySample> = full_samples
            .iter()
            .copied()
            .filter(|s| s.at >= start && s.at <= now.saturating_add(60))
            .collect();

        let title = super::device_overview::card_title("Battery usage", cx);
        let range_pills = h_flex()
            .gap_1()
            .p(px(2.))
            .rounded_md()
            .border_1()
            .border_color(border)
            .children(BatteryRange::ALL.into_iter().map(|r| {
                let active = r == range;
                div()
                    .id(SharedString::from(format!("battery-range-{}", r.label())))
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(Hsla { a: 0.18, ..accent })
                            .text_color(fg)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |d| d.text_color(muted))
                    .child(r.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.battery.range != r {
                            this.battery.range = r;
                            this.battery.hover = None;
                            cx.notify();
                        }
                    }))
            }));

        let hovered = self
            .battery
            .hover
            .as_ref()
            .filter(|(device, _)| device == key)
            .and_then(|(_, at)| visible.iter().copied().find(|s| s.at == *at));

        let latest_level = visible
            .last()
            .or_else(|| full_samples.last())
            .map(|s| s.percent);

        let reading = match (hovered, latest_level) {
            (Some(s), _) => format!(
                "{:.0}%{} · {}",
                s.percent,
                if s.charging { " · charging" } else { "" },
                format_sample_time(s.at, now)
            ),
            (None, Some(level)) => format!("{level:.0}%{}", if charging { " · charging" } else { "" }),
            (None, None) => String::new(),
        };

        let header = h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .child(h_flex().items_center().gap_3().child(title).child(range_pills))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(reading));

        if visible.is_empty() {
            let msg = if full_samples.is_empty() {
                "No readings yet."
            } else {
                range.empty_label()
            };
            return panel(cx)
                .child(header)
                .child(div().text_xs().text_color(muted).child(msg));
        }

        let segments = split_segments(&visible, start, span, range.gap_secs());
        let plot_segments = segments.clone();
        let plot = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = |x: f32, y: f32| {
                    point(bounds.origin.x + bounds.size.width * x, bounds.origin.y + bounds.size.height * y)
                };
                for y in [0.0, 0.5, 1.0] {
                    window.paint_quad(fill(Bounds::new(at(0.0, y), size(bounds.size.width, px(1.))), grid));
                }
                for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    window.paint_quad(fill(Bounds::new(at(x, 0.0), size(px(1.), bounds.size.height)), vgrid));
                }
                for seg in &plot_segments {
                    if seg.len() >= 2 {
                        let mut path = PathBuilder::stroke(px(2.));
                        for (i, &(x, y)) in seg.iter().enumerate() {
                            if i == 0 {
                                path.move_to(at(x, y));
                            } else {
                                path.line_to(at(x, y));
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, accent);
                        }
                    } else if let Some(&(x, y)) = seg.first() {
                        let p = at(x, y);
                        window.paint_quad(fill(
                            Bounds::new(point(p.x - px(2.5), p.y - px(2.5)), size(px(5.), px(5.))),
                            accent,
                        ));
                    }
                }
            },
        )
        .absolute()
        .size_full();

        let targets = downsample_hover_targets(&visible, start, span, MAX_HOVER_TARGETS);
        let newest_at = visible.last().map(|s| s.at);
        let mut chart = div().relative().flex_1().h(px(HEIGHT)).child(plot);
        for (index, &(sample, x, y)) in targets.iter().enumerate() {
            let shown = hovered.map_or(Some(sample.at) == newest_at, |h| h.at == sample.at);
            let device = key.to_string();
            let sample_at = sample.at;
            chart = chart.child(
                div()
                    .id(SharedString::from(format!("battery-{key}-{}-{index}", range.label())))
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
                        let here = Some((device.clone(), sample_at));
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

        let ticks: Vec<String> = (0..=4)
            .map(|step| {
                let tick_ts = start + (span_secs * step) / 4;
                format_axis_tick(tick_ts, range, step == 4)
            })
            .collect();

        panel(cx)
            .child(header)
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
                    .children(ticks.into_iter().map(|t| div().child(t))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        choose_tray_battery, downsample_hover_targets, format_axis_tick, format_clock_12h, split_segments, BatteryLog,
        BatteryRange, BatterySample, MAX_SAMPLES, REFRESH, RETENTION_SECS,
    };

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
        let start = 1_700_000_000u64;
        let step = REFRESH.as_secs();
        assert!(log.record("m", start, 80.0, false));
        assert!(!log.record("m", start + 60, 80.0, false));
        assert!(log.record("m", start + 90, 79.0, false));
        assert!(log.record("m", start + 120, 79.0, true));
        assert!(log.record("m", start + 120 + step, 79.0, true));
        for i in 0..MAX_SAMPLES + 5 {
            log.record("m", start + step * (i as u64 + 3), 50.0, false);
        }
        assert!(log.samples["m"].len() <= MAX_SAMPLES);
    }

    #[test]
    fn prunes_samples_older_than_retention_and_roundtrips_disk() {
        let mut log = BatteryLog::default();
        let now = 1_800_000_000u64;
        log.record("m", now - RETENTION_SECS - 100, 95.0, false);
        log.record("m", now - 3600, 72.0, false);
        log.record("m", now, 70.0, true);
        assert_eq!(log.samples["m"].len(), 2);

        let path = std::env::temp_dir().join(format!("openmouse-battery-test-{now}.json"));
        log.save_to(&path);
        let reloaded = BatteryLog::load_from(&path, now);
        let _ = std::fs::remove_file(&path);
        assert_eq!(reloaded.samples["m"].len(), 2);
        assert_eq!(reloaded.samples["m"][0].percent, 72.0);
        assert!(reloaded.samples["m"][1].charging);
    }

    #[test]
    fn splits_segments_on_gaps_and_downsamples_hover_targets() {
        let start = 1_700_000_000u64;
        let samples = vec![
            BatterySample { at: start + 600, percent: 90.0, charging: false },
            BatterySample { at: start + 1200, percent: 89.0, charging: false },
            // 2-hour gap (> 30 min Day gap threshold)
            BatterySample { at: start + 8400, percent: 85.0, charging: false },
        ];
        let segs = split_segments(&samples, start, BatteryRange::Day.secs() as f32, BatteryRange::Day.gap_secs());
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].len(), 2);
        assert_eq!(segs[1].len(), 1);

        let many: Vec<BatterySample> = (0..300)
            .map(|i| BatterySample { at: start + i * 300, percent: 50.0, charging: false })
            .collect();
        let targets = downsample_hover_targets(&many, start, BatteryRange::Day.secs() as f32, 96);
        assert_eq!(targets.len(), 96);
        assert_eq!(targets.last().unwrap().0.at, many.last().unwrap().at);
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
    fn formats_axis_ticks_cleanly() {
        assert_eq!(format_axis_tick(1_700_000_000, BatteryRange::Day, true), "Now");
        assert_eq!(format_axis_tick(1_700_000_000, BatteryRange::Week, true), "Today");
        assert_eq!(format_axis_tick(1_700_000_000, BatteryRange::Month, true), "Today");
        let day_tick = format_axis_tick(1_700_000_000, BatteryRange::Day, false);
        assert!(day_tick.ends_with(" AM") || day_tick.ends_with(" PM"));
        assert_eq!(format_clock_12h(0, 5), "12:05 AM");
        assert_eq!(format_clock_12h(9, 30), "9:30 AM");
        assert_eq!(format_clock_12h(12, 0), "12:00 PM");
        assert_eq!(format_clock_12h(16, 3), "4:03 PM");
    }
}
