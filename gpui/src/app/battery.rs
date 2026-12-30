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
/// Cap interactive hover targets (unused now that the chart is bucketed, kept
/// compact via fixed bar counts per range).
const HEIGHT: f32 = 96.0;
const HISTORY_FILE: &str = "battery-history.json";

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct BatterySample {
    /// Unix timestamp in seconds.
    pub(super) at: u64,
    pub(super) percent: f64,
    #[serde(default)]
    pub(super) charging: bool,
    /// True when this reading was taken right after the mouse woke from a
    /// detected sleep timeout, so awake-mode drain estimation excludes the
    /// sleep interval.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) after_sleep: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) full: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) used: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) polling_hz: Option<u32>,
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
        // Translated at the call site via `t`.
        match self {
            Self::Day => "No readings in this 24-hour window.",
            Self::Week => "No readings in this 7-day window.",
            Self::Month => "No readings in this 30-day window.",
        }
    }

    fn bucket_count(self) -> usize {
        match self {
            Self::Day => 24,
            Self::Week => 28,
            Self::Month => 30,
        }
    }

    /// Generates `bucket_count() + 1` local calendar-aligned bucket edges so
    /// Week (6-hour blocks) and Month (local days) stay aligned across DST
    /// offset transitions, while Day spans 24 whole-hour buckets ending at the
    /// next local hour boundary.
    fn bucket_edges(self, now: u64) -> Vec<u64> {
        let cal = local_calendar(now);
        let count = self.bucket_count();
        match self {
            Self::Day => {
                let secs_into_hour = u64::from(cal.minute) * 60 + (now % 60);
                let end = now.saturating_sub(secs_into_hour).saturating_add(3600);
                (0..=count)
                    .map(|i| end.saturating_sub((count - i) as u64 * 3600))
                    .collect()
            }
            Self::Week => {
                let end_block = i64::from(cal.hour / 6) + 1;
                let fallback_step = 6 * 3600u64;
                let fallback_end = now
                    .saturating_sub(
                        u64::from(cal.hour % 6) * 3600 + u64::from(cal.minute) * 60 + (now % 60),
                    )
                    .saturating_add(fallback_step);
                let mut edges = Vec::with_capacity(count + 1);
                for i in 0..=count {
                    let blocks_back = (count - i) as i64;
                    let total_blocks = end_block - blocks_back;
                    let day_delta = total_blocks.div_euclid(4);
                    let hour = (total_blocks.rem_euclid(4) * 6) as u8;
                    let (y, m, d) = add_calendar_days(cal.year, cal.month, cal.day, day_delta);
                    let edge = local_to_unix(y, m, d, hour, 0)
                        .unwrap_or_else(|| fallback_end.saturating_sub(blocks_back as u64 * fallback_step));
                    edges.push(edge);
                }
                edges
            }
            Self::Month => {
                let fallback_step = 86_400u64;
                let fallback_end = now
                    .saturating_sub(
                        u64::from(cal.hour) * 3600 + u64::from(cal.minute) * 60 + (now % 60),
                    )
                    .saturating_add(fallback_step);
                let mut edges = Vec::with_capacity(count + 1);
                for i in 0..=count {
                    let days_back = (count - i) as i64;
                    let (y, m, d) = add_calendar_days(cal.year, cal.month, cal.day, 1 - days_back);
                    let edge = local_to_unix(y, m, d, 0, 0)
                        .unwrap_or_else(|| fallback_end.saturating_sub(days_back as u64 * fallback_step));
                    edges.push(edge);
                }
                edges
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct StoredBatteryHistory {
    #[serde(default)]
    devices: HashMap<String, Vec<BatterySample>>,
}

struct ChargeState {
    low: u8,
    plugged: bool,
    alerted_peak: Option<u8>,
}

impl Default for ChargeState {
    fn default() -> Self {
        Self { low: 100, plugged: false, alerted_peak: None }
    }
}

#[derive(Default)]
pub(super) struct BatteryLog {
    /// Samples per device key, oldest first.
    samples: HashMap<String, VecDeque<BatterySample>>,
    /// Selected time window for the graph.
    range: BatteryRange,
    /// The hovered bucket `(device_key, bucket_index)`.
    hover: Option<(String, usize)>,
    /// Devices that already fired a low-battery alert; cleared once they
    /// start charging or rise comfortably above the threshold.
    alerted: std::collections::HashSet<String>,
    charges: HashMap<String, ChargeState>,
    use_base: HashMap<String, u64>,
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

    /// Keeps a reading if the level moved, charging or full changed, the device
    /// just woke from sleep, or the last reading is old. Says whether it was kept.
    #[allow(clippy::too_many_arguments)]
    /// Records a battery sample and tags the latest entry with `polling_hz`
    /// when known, enabling per-polling-rate drain breakdowns.
    pub(super) fn record_sample_with_polling(
        &mut self,
        key: &str,
        at: u64,
        percent: f64,
        charging: bool,
        full: bool,
        after_sleep: bool,
        used_total: Option<u64>,
        polling_hz: Option<u32>,
    ) -> bool {
        let recorded = self.record_sample(key, at, percent, charging, full, after_sleep, used_total);
        if recorded && polling_hz.is_some() {
            if let Some(last) = self.samples.get_mut(key).and_then(|q| q.back_mut()) {
                last.polling_hz = polling_hz;
            }
            self.save();
        }
        recorded
    }

    pub(super) fn record_sample(
        &mut self,
        key: &str,
        at: u64,
        percent: f64,
        charging: bool,
        full: bool,
        after_sleep: bool,
        used_total: Option<u64>,
    ) -> bool {
        let percent = percent.clamp(0.0, 100.0);
        let cutoff = at.saturating_sub(RETENTION_SECS);
        let history = self.samples.entry(key.to_string()).or_default();
        while history.front().is_some_and(|s| s.at < cutoff) {
            history.pop_front();
        }
        let due = after_sleep
            || history.back().is_none_or(|last| {
                at.saturating_sub(last.at) >= REFRESH.as_secs()
                    || (last.percent - percent).abs() >= 1.0
                    || last.charging != charging
                    || last.full != full
            });
        if due {
            let base = self.use_base.get(key).copied();
            let mut used = used_total.zip(base).map(|(total, base)| total.saturating_sub(base));
            if history.back().is_some_and(|last| last.at == at) {
                let replaced = history.pop_back().and_then(|last| last.used);
                used = used.zip(replaced).map(|(now, before)| now + u64::from(before));
            }
            self.use_base.insert(key.to_string(), used_total.or(base).unwrap_or(0));
            history.push_back(BatterySample {
                at,
                percent,
                charging,
                after_sleep,
                full,
                used: used.map(|secs| u32::try_from(secs).unwrap_or(u32::MAX)),
                polling_hz: None,
            });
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

    fn note_charging(&mut self, key: &str) {
        self.alerted.remove(key);
        self.charges.entry(key.to_string()).or_default().plugged = true;
    }

    pub(super) fn forget_charge_start(&mut self, key: &str) {
        if let Some(charge) = self.charges.get_mut(key) {
            charge.low = 100;
        }
    }

    pub(super) fn should_alert_full(&mut self, key: &str, percent: u8, charging: bool, full: bool, threshold: u8, show: bool) -> bool {
        let charge = self.charges.entry(key.to_string()).or_default();
        if charge.alerted_peak.is_some_and(|peak| percent + 5 < peak) {
            charge.alerted_peak = None;
            charge.low = percent;
        }
        charge.low = if charging { charge.low.min(percent) } else { percent };
        let done = full && charge.plugged && percent >= 95;
        charge.plugged = charging || full && charge.plugged && !show;
        let reached = charging && (percent >= 100 || percent >= threshold && charge.low < threshold);
        let due = (reached || done) && charge.alerted_peak.is_none_or(|peak| peak < threshold);
        let alert = due && show;
        if alert {
            charge.alerted_peak = Some(if full { 100 } else { percent });
        } else if !due {
            charge.alerted_peak = charge.alerted_peak.map(|peak| peak.max(percent));
        }
        alert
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

fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

fn add_calendar_days(year: i32, month: u8, day: u8, delta: i64) -> (i32, u8, u8) {
    civil_from_days(days_from_civil(year, month, day) + delta)
}

fn local_to_unix(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Option<u64> {
    let mut tm = CTm {
        tm_sec: 0,
        tm_min: i32::from(minute),
        tm_hour: i32::from(hour),
        tm_mday: i32::from(day),
        tm_mon: i32::from(month) - 1,
        tm_year: year - 1900,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: -1,
        _pad: [0; 8],
    };

    #[cfg(windows)]
    let unix = {
        extern "C" {
            fn _mktime64(tm: *mut CTm) -> i64;
        }
        unsafe { _mktime64(&mut tm) }
    };

    #[cfg(unix)]
    let unix = {
        extern "C" {
            fn mktime(tm: *mut CTm) -> i64;
        }
        unsafe { mktime(&mut tm) }
    };

    #[cfg(not(any(windows, unix)))]
    let unix = -1i64;

    (unix >= 0).then_some(unix as u64)
}

fn short_month(month: u8) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    crate::i18n::t(MONTHS.get(month.saturating_sub(1) as usize).copied().unwrap_or(""))
}

fn short_weekday(weekday: u8) -> &'static str {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    crate::i18n::t(DAYS.get(weekday as usize).copied().unwrap_or(""))
}

fn format_hour_12h(hour: u8) -> String {
    let (h, template) = match hour {
        0 => (12, "{h} AM"),
        1..=11 => (hour, "{h} AM"),
        12 => (12, "{h} PM"),
        _ => (hour - 12, "{h} PM"),
    };
    crate::i18n::tf(template, &[("h", &h.to_string())])
}

fn format_clock_12h(hour: u8, minute: u8) -> String {
    let (h, template) = match hour {
        0 => (12, "{h}:{minute} AM"),
        1..=11 => (hour, "{h}:{minute} AM"),
        12 => (12, "{h}:{minute} PM"),
        _ => (hour - 12, "{h}:{minute} PM"),
    };
    crate::i18n::tf(template, &[("h", &h.to_string()), ("minute", &format!("{minute:02}"))])
}

fn format_axis_tick(unix: u64, range: BatteryRange, is_end: bool) -> String {
    if is_end && matches!(range, BatteryRange::Week | BatteryRange::Month) {
        return crate::i18n::t("Today").to_string();
    }
    let cal = local_calendar(unix);
    match range {
        BatteryRange::Day => {
            if cal.minute == 0 {
                format_hour_12h(cal.hour)
            } else {
                format_clock_12h(cal.hour, cal.minute)
            }
        }
        BatteryRange::Week => crate::i18n::tf(
            "{weekday} {day}",
            &[("weekday", short_weekday(cal.weekday)), ("day", &cal.day.to_string())],
        ),
        BatteryRange::Month => crate::i18n::tf(
            "{month} {day}",
            &[("month", short_month(cal.month)), ("day", &cal.day.to_string())],
        ),
    }
}

fn format_sample_time(at: u64, now: u64) -> String {
    let diff = now.saturating_sub(at);
    if diff < 60 {
        return crate::i18n::t("just now").to_string();
    }
    let cal = local_calendar(at);
    let clock = format_clock_12h(cal.hour, cal.minute);
    let today = local_calendar(now);
    if cal.year == today.year && cal.month == today.month && cal.day == today.day {
        return crate::i18n::tf("Today {clock}", &[("clock", &clock)]);
    }
    let yesterday = add_calendar_days(today.year, today.month, today.day, -1);
    if (cal.year, cal.month, cal.day) == yesterday {
        return crate::i18n::tf("Yesterday {clock}", &[("clock", &clock)]);
    }
    crate::i18n::tf(
        "{month} {day}, {clock}",
        &[("month", short_month(cal.month)), ("day", &cal.day.to_string()), ("clock", &clock)],
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BatteryBucket {
    index: usize,
    start: u64,
    end: u64,
    count: usize,
    min: f64,
    max: f64,
    last: f64,
    charging: bool,
}

/// Groups samples into fixed calendar-aligned buckets for the selected range,
/// rejecting readings further in the future than the 1-minute clock-skew
/// tolerance even if they fall before the current bucket's end edge.
fn build_buckets(samples: &[BatterySample], range: BatteryRange, now: u64) -> (Vec<u64>, Vec<BatteryBucket>) {
    let edges = range.bucket_edges(now);
    let mut buckets: Vec<BatteryBucket> = edges
        .windows(2)
        .enumerate()
        .map(|(index, w)| BatteryBucket {
            index,
            start: w[0],
            end: w[1],
            count: 0,
            min: 100.0,
            max: 0.0,
            last: 0.0,
            charging: false,
        })
        .collect();

    let max_at = now.saturating_add(60);
    for &s in samples {
        if s.at > max_at {
            continue;
        }
        if let Some(b) = buckets.iter_mut().find(|b| s.at >= b.start && s.at < b.end) {
            if b.count == 0 {
                b.min = s.percent;
                b.max = s.percent;
            } else {
                b.min = b.min.min(s.percent);
                b.max = b.max.max(s.percent);
            }
            b.last = s.percent;
            b.charging |= s.charging;
            b.count += 1;
        }
    }
    (edges, buckets)
}

fn format_bucket_label(bucket: &BatteryBucket, range: BatteryRange, now: u64) -> String {
    let s_cal = local_calendar(bucket.start);
    let e_cal = local_calendar(bucket.end);
    let today = local_calendar(now);
    let yesterday = add_calendar_days(today.year, today.month, today.day, -1);
    let day_prefix = |c: CalendarTime| -> String {
        if c.year == today.year && c.month == today.month && c.day == today.day {
            crate::i18n::t("Today").to_string()
        } else if (c.year, c.month, c.day) == yesterday {
            crate::i18n::t("Yesterday").to_string()
        } else {
            crate::i18n::tf("{month} {day}", &[("month", short_month(c.month)), ("day", &c.day.to_string())])
        }
    };

    match range {
        BatteryRange::Day => {
            crate::i18n::tf(
                "{day} {from}–{to}",
                &[
                    ("day", &day_prefix(s_cal)),
                    ("from", &format_hour_12h(s_cal.hour)),
                    ("to", &format_hour_12h(e_cal.hour)),
                ],
            )
        }
        BatteryRange::Week => {
            let prefix = if s_cal.year == today.year && s_cal.month == today.month && s_cal.day == today.day {
                crate::i18n::t("Today").to_string()
            } else {
                crate::i18n::tf(
                    "{weekday} {day}",
                    &[("weekday", short_weekday(s_cal.weekday)), ("day", &s_cal.day.to_string())],
                )
            };
            crate::i18n::tf(
                "{day} {from}–{to}",
                &[
                    ("day", &prefix),
                    ("from", &format_hour_12h(s_cal.hour)),
                    ("to", &format_hour_12h(e_cal.hour)),
                ],
            )
        }
        BatteryRange::Month => day_prefix(s_cal),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BatteryInsights {
    /// Active discharge rate in percentage points per hour.
    drain_per_hour: Option<f64>,
    /// Estimated remaining active time in seconds at current discharge rate.
    est_remaining_secs: Option<u64>,
    /// Active charge rate in percentage points per hour.
    charge_per_hour: Option<f64>,
    /// Estimated time to reach 100% in seconds while charging.
    est_to_full_secs: Option<u64>,
    /// Timestamp of the most recent observed charging reading or charge jump.
    last_charged: Option<u64>,
}

const MAX_ACTIVE_GAP_SECS: u64 = 30 * 60;

fn drain_secs(a: &BatterySample, b: &BatterySample, use_mode: bool) -> Option<u64> {
    if a.charging || a.full || b.charging || b.full || b.percent > a.percent + 10.0 {
        return None;
    }
    if use_mode {
        return b.used.map(u64::from);
    }
    let dt = b.at.saturating_sub(a.at);
    (!b.after_sleep && dt <= MAX_ACTIVE_GAP_SECS).then_some(dt)
}

fn finest_step(window: &[BatterySample], keep: impl Fn(&BatterySample) -> bool) -> f64 {
    let mut levels: Vec<f64> = window.iter().filter(|s| keep(s)).map(|s| s.percent).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    levels.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min)
}

fn drain_rate(window: &[BatterySample], use_mode: bool, step: f64) -> Option<f64> {
    let (mut drop, mut used, mut edges) = (0.0_f64, 0_u64, 0_u32);
    for pair in window.windows(2).rev() {
        let (a, b) = (&pair[0], &pair[1]);
        let Some(dt) = drain_secs(a, b, use_mode) else { continue };
        drop += a.percent - b.percent;
        used += dt;
        if a.percent > b.percent {
            edges += 1;
            if drop >= 20.0 && edges >= 5 {
                drop -= (a.percent - b.percent).min(step) / 2.0;
                break;
            }
        }
    }
    if edges < 3 || drop < 10.0 || used < 3600 {
        return None;
    }
    let rate = drop / (used as f64 / 3600.0);
    (0.1..=50.0).contains(&rate).then_some(rate)
}

fn level_now(window: &[BatterySample], use_mode: bool, reading: f64, rate: f64) -> f64 {
    let mut since = 0_u64;
    for pair in window.windows(2).rev() {
        let (a, b) = (&pair[0], &pair[1]);
        let Some(dt) = drain_secs(a, b, use_mode) else { break };
        if a.percent > b.percent {
            if b.percent == reading && b.at.saturating_sub(a.at) <= 600 {
                let mid = (a.percent + b.percent) / 2.0;
                let half = (a.percent - b.percent) / 2.0;
                return (mid - rate * since as f64 / 3600.0).clamp(reading - half, mid);
            }
            break;
        }
        since += dt;
    }
    reading
}

fn charge_bands(window: &[BatterySample]) -> [Option<f64>; 10] {
    let mut secs_per_point: [Vec<f64>; 10] = Default::default();
    let mut edge: Option<(u64, f64)> = None;
    for pair in window.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let run = a.charging
            && b.charging
            && b.at.saturating_sub(a.at) <= MAX_ACTIVE_GAP_SECS
            && b.percent >= a.percent - 2.0;
        if !run {
            edge = None;
        } else if b.percent > a.percent {
            if let Some((at, percent)) = edge.filter(|&(at, percent)| b.at > at && b.percent > percent) {
                let band = (((percent + b.percent) / 20.0) as usize).min(9);
                secs_per_point[band].push(b.at.saturating_sub(at) as f64 / (b.percent - percent));
            }
            edge = Some((b.at, b.percent));
        }
    }
    secs_per_point.map(|values| (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64))
}

fn band_secs(bands: &[Option<f64>; 10], band: usize) -> Option<f64> {
    bands[band].or_else(|| {
        (1..10)
            .flat_map(|d| [band.checked_sub(d), Some(band + d)])
            .flatten()
            .find_map(|k| {
                let secs = (*bands.get(k)?)?;
                Some(match (band >= 8, k >= 8) {
                    (true, false) => secs * 2.5,
                    (false, true) => secs / 2.5,
                    _ => secs,
                })
            })
    })
}

/// Computes drain/charge rates, estimated time remaining or to full, and
/// last-charged time from recorded samples.
/// Computes average drain rate (`%/hr`) per polling rate from consecutive
/// discharging samples tagged with the same `polling_hz`. Requires at least
/// 15 minutes and 1% total drop per rate so noisy bursts are ignored.
fn drain_by_polling_rate(samples: &[BatterySample]) -> Vec<(u32, f64)> {
    let mut totals: std::collections::BTreeMap<u32, (f64, f64)> = std::collections::BTreeMap::new();
    for pair in samples.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a.charging || b.charging || a.full || b.full || b.after_sleep {
            continue;
        }
        let (Some(ha), Some(hb)) = (a.polling_hz, b.polling_hz) else { continue };
        if ha != hb {
            continue;
        }
        let dt = b.at.saturating_sub(a.at);
        if dt == 0 || dt > 3600 {
            continue;
        }
        let drop = a.percent - b.percent;
        if drop < 0.0 || drop > 25.0 {
            continue;
        }
        let entry = totals.entry(ha).or_insert((0.0, 0.0));
        entry.0 += drop;
        entry.1 += dt as f64;
    }
    totals
        .into_iter()
        .filter_map(|(hz, (drop, secs))| {
            if secs >= 900.0 && drop >= 1.0 {
                Some((hz, drop / (secs / 3600.0)))
            } else {
                None
            }
        })
        .collect()
}

fn compute_battery_insights(
    samples: &[BatterySample],
    now: u64,
    current_percent: Option<f64>,
    charging: bool,
) -> BatteryInsights {
    let window: Vec<BatterySample> = samples
        .iter()
        .copied()
        .filter(|s| s.at >= now.saturating_sub(RETENTION_SECS) && s.at <= now.saturating_add(60))
        .collect();
    let step = finest_step(&window, |s| !s.charging && !s.full);
    let use_mode = window.iter().rev().take(2).any(|s| s.used.is_some()) || drain_rate(&window, true, step).is_some();
    let drain_per_hour = drain_rate(&window, use_mode, step).filter(|_| step <= 10.0);
    let est_remaining_secs = match (charging, current_percent, drain_per_hour) {
        (false, Some(pct), Some(rate)) => {
            Some((level_now(&window, use_mode, pct, rate).max(0.0) / rate * 3600.0).round() as u64)
        }
        _ => None,
    };

    let bands = charge_bands(&window);
    let (charge_per_hour, est_to_full_secs) = match current_percent {
        Some(pct) if charging && finest_step(&window, |s| !s.full) <= 10.0 && pct < 99.5 && bands.iter().any(Option::is_some) => {
            let band = ((pct.max(0.0) / 10.0) as usize).min(9);
            let to_full: f64 = (band..10)
                .map(|b| {
                    let floor = b as f64 * 10.0;
                    (floor + 10.0 - pct.max(floor)) * band_secs(&bands, b).unwrap_or(0.0)
                })
                .sum();
            (band_secs(&bands, band).map(|secs| 3600.0 / secs), Some(to_full.round() as u64))
        }
        _ => (None, None),
    };

    let mut last_charged = None;
    for i in (0..samples.len()).rev() {
        let s = samples[i];
        if s.charging {
            last_charged = Some(s.at);
            break;
        }
        if i > 0 && s.percent - samples[i - 1].percent >= 10.0 {
            last_charged = Some(s.at);
            break;
        }
    }

    BatteryInsights {
        drain_per_hour,
        est_remaining_secs,
        charge_per_hour,
        est_to_full_secs,
        last_charged,
    }
}

fn format_duration_short(secs: u64) -> String {
    let step = if secs < 3600 {
        600
    } else if secs < 3 * 3600 {
        900
    } else {
        3600
    };
    let mins = ((secs + step / 2) / step).max(1) * step / 60;
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if hours >= 48 {
        crate::i18n::tf("{n}d", &[("n", &(hours / 24).to_string())])
    } else if hours >= 24 {
        let days = hours / 24;
        let rem_hours = hours % 24;
        if rem_hours == 0 {
            crate::i18n::tf("{n}d", &[("n", &days.to_string())])
        } else {
            crate::i18n::tf("{n}d {h}h", &[("n", &days.to_string()), ("h", &rem_hours.to_string())])
        }
    } else if hours >= 1 {
        if rem_mins == 0 {
            crate::i18n::tf("{n}h", &[("n", &hours.to_string())])
        } else {
            crate::i18n::tf("{n}h {m}m", &[("n", &hours.to_string()), ("m", &rem_mins.to_string())])
        }
    } else {
        crate::i18n::tf("{n}m", &[("n", &mins.to_string())])
    }
}

const USE_SHORT: [&str; 3] = ["less than 1h", "~{n}h", "500h+"];
const USE_LEFT: [&str; 3] = ["less than 1h of use left", "about {n}h of use left", "500h+ of use left"];

fn format_use_hours(secs: u64, [under, about, over]: [&'static str; 3]) -> String {
    const HOURS: [u32; 29] = [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15, 20, 25, 30, 40, 50, 60, 70, 80, 90, 100, 120, 150, 200, 250, 300, 400, 500,
    ];
    let hours = secs as f64 / 3600.0;
    if hours < 1.0 {
        return crate::i18n::t(under).to_string();
    }
    if hours > 500.0 {
        return crate::i18n::t(over).to_string();
    }
    let off = |h: u32| (hours / f64::from(h)).ln().abs();
    let nearest = HOURS.into_iter().min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(1);
    crate::i18n::tf(about, &[("n", &nearest.to_string())])
}

fn tray_estimate(samples: &[BatterySample], now: u64, percent: f64, charging: bool) -> Option<String> {
    let insights = compute_battery_insights(samples, now, Some(percent), charging);
    if charging {
        insights.est_to_full_secs.map(|secs| {
            crate::i18n::tf("full in about {duration}", &[("duration", &format_duration_short(secs))])
        })
    } else {
        insights.est_remaining_secs.map(|secs| format_use_hours(secs, USE_LEFT))
    }
}

fn changed_vendors(before: &[String], after: &[String]) -> Vec<String> {
    let mut vendors: Vec<String> = before
        .iter()
        .filter(|key| !after.contains(key))
        .chain(after.iter().filter(|key| !before.contains(key)))
        .filter_map(|key| key.split(':').next().map(str::to_string))
        .collect();
    vendors.sort();
    vendors.dedup();
    vendors
}

/// Picks the mouse whose battery should be shown in the system tray.
///
/// Each entry is `(key, is_connected_mouse, has_battery)`.
/// - When active-mouse tracking is supported and the last-used mouse is known,
///   only that mouse is shown: `None` if it is wired, has no battery, is not
///   connected or is not in the list, so another mouse's battery is never shown
///   in its place.
/// - Otherwise (before any mouse moves, on platforms without raw-input tracking,
///   or when the last-used mouse's identity could not be read), falls back to the
///   open mouse if it has a battery, or the first connected mouse with a battery.
fn choose_tray_battery(
    tiles: &[(&str, bool, bool)],
    active: Option<&str>,
    open: Option<&str>,
    follows: bool,
) -> Option<usize> {
    if let Some(active_key) = active.filter(|key| follows && !key.is_empty()) {
        // Count only connected tiles for composite-key ambiguity so an idle or
        // failed sibling does not hide a connected mouse's battery, while a
        // connected battery-less mouse still blocks borrowing a sibling's.
        let connected: Vec<(usize, &str, bool)> = tiles
            .iter()
            .enumerate()
            .filter(|&(_, &(_, connected, _))| connected)
            .map(|(i, &(key, _, has_battery))| (i, key, has_battery))
            .collect();
        let ready: Vec<(&str, bool)> = connected
            .iter()
            .map(|&(_, key, has_battery)| (key, has_battery))
            .collect();
        return crate::active_mouse::pick_active(&ready, active_key).map(|idx| connected[idx].0);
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
            let level = r.battery?;
            let percent = level.round().clamp(0.0, 100.0) as u8;
            let samples: Vec<BatterySample> = self
                .battery
                .samples
                .get(&tile.key)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            Some(crate::tray::BatteryStatus {
                name: tile.name.clone(),
                percent,
                charging: r.charging,
                theme: self.settings.tray_battery_theme,
                alert_threshold: self.settings.low_battery_threshold,
                estimate: (self.settings.tray_battery_estimate && !r.full)
                    .then(|| tray_estimate(&samples, now_unix(), level, r.charging))
                    .flatten(),
                light_taskbar: crate::tray::light_taskbar(),
                ink: crate::tray::tray_ink_color().filter(|_| cfg!(target_os = "linux")),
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

    /// Fires a one-shot alert for any connected wireless device at or below the
    /// configured low-battery threshold.
    pub(super) fn notify_full_charge(&mut self, name: &str, percent: u8, cx: &mut Context<Self>) {
        self.overlay = crate::overlay::show_charged(cx, self.overlay.take(), name.to_string(), percent, self.settings.overlay_corner);
        if self.settings.overlay_sound {
            crate::audio::play(crate::audio::Chime::Success);
        }
    }

    fn fresh_levels(&self) -> Vec<(String, String, u8, bool, bool)> {
        self.devices
            .tiles
            .iter()
            .filter_map(|t| {
                let TileStatus::Connected(r) = &t.status else { return None };
                let percent = r.battery.filter(|_| !r.level_due)?.round().clamp(0.0, 100.0) as u8;
                Some((t.key.clone(), t.name.clone(), percent, r.charging, r.full))
            })
            .collect()
    }

    pub(super) fn check_low_battery_alerts(&mut self, cx: &mut Context<Self>) {
        let threshold = self.settings.low_battery_threshold;
        let charged_at = self.settings.full_charge_threshold;
        let readings = self.fresh_levels();
        if !self.settings.low_battery_alert {
            self.battery.reset_alerts();
        }
        for (key, name, percent, charging, full) in readings {
            let overlay_open = self.overlay.is_some_and(|handle| handle.update(cx, |_, _, _| ()).is_ok());
            let show = self.settings.full_charge_alert && !overlay_open;
            if self.battery.should_alert_full(&key, percent, charging, full, charged_at, show) {
                self.notify_full_charge(&name, if full { 100 } else { percent }, cx);
            }
            if self.settings.low_battery_alert && self.battery.should_alert(&key, percent, charging, threshold) {
                self.notify_low_battery(&name, percent, cx);
            }
        }
        self.reconcile_battery_autopilot(cx);
    }

    /// Shows an on-screen notification for a Battery Autopilot transition.
    pub(super) fn notify_autopilot(&mut self, message: String, cx: &mut Context<Self>) {
        if !self.settings.autopilot_notifications {
            return;
        }
        self.overlay = crate::overlay::show(
            cx,
            self.overlay.take(),
            message.into(),
            false,
            self.settings.overlay_corner,
        );
        if self.settings.overlay_sound {
            crate::audio::play(crate::audio::Chime::Success);
        }
    }

    /// Applies recommended Battery Autopilot defaults (500 Hz low-battery
    /// saver at 20%, notifications enabled) and reconciles immediately.
    pub(super) fn auto_configure_autopilot(&mut self, cx: &mut Context<Self>) {
        self.settings.battery_autopilot_enabled = true;
        self.settings.autopilot_low_battery_threshold = 20;
        self.settings.autopilot_saver_polling_hz = 500;
        self.settings.autopilot_notifications = true;
        self.settings.save();

        self.notify_autopilot("Battery Autopilot enabled (500 Hz ≤ 20%)".to_string(), cx);
        self.reconcile_battery_autopilot(cx);
        cx.notify();
    }

    /// Evaluates Battery Autopilot for every connected wireless mouse:
    /// - Steps down polling rate on low battery (when not charging)
    /// - Restores the saved polling rate when charging or recovered above threshold + 5%
    pub(super) fn reconcile_battery_autopilot(&mut self, cx: &mut Context<Self>) {
        if self.devices.writing.is_some() {
            return;
        }
        let enabled = self.settings.battery_autopilot_enabled;
        let threshold = self.settings.autopilot_low_battery_threshold;
        let saver_hz = self.settings.autopilot_saver_polling_hz;

        struct Plan {
            key: String,
            brand: String,
            target_hz: u32,
            save_original: Option<u32>,
            clear_saved: bool,
            notice: String,
        }

        let mut plans: Vec<Plan> = Vec::new();
        for tile in &self.devices.tiles {
            if tile.keyboard {
                continue;
            }
            let TileStatus::Connected(r) = &tile.status else { continue };
            if r.polling_read_only || r.polling_rates.is_empty() {
                continue;
            }
            let Some(battery) = r.battery else { continue };
            let percent = battery.round().clamp(0.0, 100.0) as u8;
            let Some(current_hz) = r.polling_hz.map(|v| v.round() as u32) else { continue };
            let saved = self.autopilot_saved_polling.get(&tile.key).copied();

            let pick_rate = |cap: u32| -> Option<u32> {
                r.polling_rates
                    .iter()
                    .map(|&v| v as u32)
                    .filter(|&v| v <= cap)
                    .max()
                    .or_else(|| r.polling_rates.iter().map(|&v| v as u32).min())
            };

            if !enabled {
                if let Some(orig) = saved {
                    if current_hz != orig {
                        plans.push(Plan {
                            key: tile.key.clone(),
                            brand: tile.brand.clone(),
                            target_hz: orig,
                            save_original: None,
                            clear_saved: true,
                            notice: format!("Battery Autopilot · {} restored to {} Hz", tile.name, orig),
                        });
                    } else {
                        self.autopilot_saved_polling.remove(&tile.key);
                    }
                }
                continue;
            }

            let low_battery = r.is_low(threshold);

            if low_battery {
                if let Some(target) = pick_rate(saver_hz) {
                    if current_hz > target {
                        plans.push(Plan {
                            key: tile.key.clone(),
                            brand: tile.brand.clone(),
                            target_hz: target,
                            save_original: saved.is_none().then_some(current_hz),
                            clear_saved: false,
                            notice: format!("Battery Autopilot · {} → {} Hz ({}%)", tile.name, target, percent),
                        });
                    }
                }
            } else if let Some(orig) = saved {
                // Restore when charging or recovered above threshold + 5% hysteresis.
                let recovered = r.charging || percent >= threshold.saturating_add(5);
                if recovered {
                    if current_hz != orig {
                        plans.push(Plan {
                            key: tile.key.clone(),
                            brand: tile.brand.clone(),
                            target_hz: orig,
                            save_original: None,
                            clear_saved: true,
                            notice: format!("Battery Autopilot · {} restored to {} Hz", tile.name, orig),
                        });
                    } else {
                        self.autopilot_saved_polling.remove(&tile.key);
                    }
                }
            }
        }

        if plans.is_empty() {
            return;
        }
        let service = self.hid_service();
        for plan in plans {
            if let Some(orig) = plan.save_original {
                self.autopilot_saved_polling.insert(plan.key.clone(), orig);
            }
            if plan.clear_saved {
                self.autopilot_saved_polling.remove(&plan.key);
            }
            let rx = service.write(&plan.key, &plan.brand, "pollingRate", serde_json::json!(plan.target_hz));
            let key = plan.key;
            let target_hz = plan.target_hz;
            let notice = plan.notice;
            cx.spawn(async move |view, cx| {
                if let Ok(Ok(_)) = rx.await {
                    let _ = view.update(cx, |v: &mut Self, cx| {
                        for tile in &mut v.devices.tiles {
                            if tile.key == key {
                                if let TileStatus::Connected(r) = &mut tile.status {
                                    r.polling_hz = Some(target_hz as f64);
                                }
                            }
                        }
                        v.notify_autopilot(notice, cx);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// Logs the level a device's readout holds now.
    pub(super) fn sample_battery(&mut self, key: &str, after_sleep: bool) {
        let reading = self
            .connected_battery_devices()
            .into_iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, r)| {
                r.battery
                    .map(|level| (level, r.charging, r.full, r.polling_hz.map(|hz| hz.round() as u32)))
            });
        if let Some((level, charging, full, polling_hz)) = reading {
            self.battery.record_sample_with_polling(
                key,
                now_unix(),
                level,
                charging,
                full,
                after_sleep,
                crate::active_mouse::used_secs(key),
                polling_hz,
            );
        } else if self.awaits_battery(key) {
            if let Some(due) = &self.battery_due {
                let _ = due.unbounded_send(key.to_string());
            }
        }
    }

    fn is_connecting(&self, key: &str) -> bool {
        self.devices.tiles.iter().any(|t| t.key == key && matches!(t.status, TileStatus::Connecting))
    }

    fn awaits_battery(&self, key: &str) -> bool {
        self.connected_battery_devices().iter().any(|(k, r)| k == key && r.awaits_battery)
    }

    fn still_without_battery(&mut self, key: &str, awaits: bool) -> bool {
        let tile = self.devices.tiles.iter_mut().find(|t| t.key == key);
        let Some(TileStatus::Connected(r)) = tile.map(|t| &mut t.status) else { return false };
        if r.battery.is_none() {
            r.awaits_battery = awaits;
        }
        r.battery.is_none()
    }

    pub(super) fn recheck_battery(&self, before: &[String], after: &[String], skip: Option<&str>) {
        let vendors = changed_vendors(before, after);
        let Some(due) = self.battery_due.as_ref().filter(|_| !vendors.is_empty()) else { return };
        for (key, readout) in self.connected_battery_devices() {
            if readout.battery.is_some()
                && Some(key.as_str()) != skip
                && key.split(':').next().is_some_and(|vendor| vendors.iter().any(|v| v == vendor))
            {
                let _ = due.unbounded_send(key);
            }
        }
    }

    pub(super) fn queue_battery_read(&self, key: &str) -> bool {
        let has_battery = self.connected_battery_devices().iter().any(|(k, r)| k == key && r.battery.is_some());
        has_battery && self.battery_due.as_ref().is_some_and(|due| due.unbounded_send(key.to_string()).is_ok())
    }

    pub(super) fn watch_charging(&mut self, cx: &mut Context<Self>) {
        use futures::StreamExt as _;
        let mut charges = crate::logitech_wake::subscribe_charge();
        cx.spawn(async move |view, cx| {
            while let Some(charge) = charges.next().await {
                let shown = view.update(cx, |v: &mut Self, cx| {
                    if v.take_charge(&charge) {
                        v.notify_plugins();
                        v.refresh_tray_battery();
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn take_charge(&mut self, charge: &crate::logitech_wake::Charge) -> bool {
        let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == charge.key && !t.keyboard) else { return false };
        let TileStatus::Connected(r) = &mut tile.status else { return false };
        if r.battery.is_none() || (r.charging, r.full) == (charge.charging, charge.full) {
            return false;
        }
        (r.charging, r.full, r.level_due) = (charge.charging, charge.full, true);
        r.charge_heard = Some(Instant::now());
        if charge.charging {
            self.battery.note_charging(&charge.key);
        }
        crate::logging::log(&format!("[logitech] {} says it is {}", charge.key, match (charge.charging, charge.full) {
            (true, _) => "charging",
            (_, true) => "full",
            _ => "not charging",
        }));
        if let Some(due) = &self.battery_due {
            let _ = due.unbounded_send(charge.key.clone());
        }
        true
    }

    /// Reads connected wireless devices again from time to time: their level is
    /// otherwise only as new as the last connect or write.
    pub(super) fn watch_battery(&mut self, cx: &mut Context<Self>) {
        use futures::future::{select, Either};
        use futures::StreamExt as _;
        let (due_tx, mut due) = futures::channel::mpsc::unbounded::<String>();
        self.battery_due = Some(due_tx);
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let mut sleeping: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut kicked: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut last_full = Instant::now();
            let mut deferred = false;
            loop {
                let remaining = REFRESH.saturating_sub(last_full.elapsed());
                let retry = !sleeping.is_empty() || !kicked.is_empty();
                if !std::mem::take(&mut deferred) && (retry || !remaining.is_zero()) {
                    let wait = async {
                        if !retry {
                            executor.timer(remaining).await;
                        } else {
                            let active = SLEEP_RETRY_ACTIVE.min(remaining.max(Duration::from_secs(1)));
                            let idle = SLEEP_RETRY_IDLE.min(remaining.max(Duration::from_secs(1)));
                            crate::activity::ACTIVITY.sleep(&executor, active, idle).await;
                        }
                    };
                    match select(std::pin::pin!(wait), std::pin::pin!(due.next())).await {
                        Either::Left(_) => {}
                        Either::Right((Some(key), _)) => {
                            kicked.insert(key);
                        }
                        Either::Right((None, wait)) => wait.await,
                    }
                }
                while let Ok(key) = due.try_recv() {
                    kicked.insert(key);
                }
                let full_due = last_full.elapsed() >= REFRESH;
                // Not while the app is writing, or streaming a mouse's travel.
                // Also not while a game profile is in force: even a battery
                // re-read opens the receiver and waits on it, and on the X11
                // a full connect used to run its whole configuration scan —
                // seconds of feature exchanges that stalled movement and
                // clicks mid-game every REFRESH. The poll stays due and
                // catches up as soon as the profile is restored.
                let Ok(Some((service, keys, defer))) = view.update(cx, |v: &mut Self, _| {
                    let busy = v.devices.writing.is_some() || v.devices.tab == DeviceTab::Buttons && v.devices.open.is_some();
                    let in_game = v.focused_game.is_some() || !v.profile_overrides.is_empty();
                    let devices = v.connected_battery_devices();
                    sleeping.retain(|key| devices.iter().any(|(k, _)| k == key));
                    kicked.retain(|key| devices.iter().any(|(k, r)| k == key && r.reads_battery()));
                    let connected: Vec<String> = devices
                        .into_iter()
                        .filter(|(key, r)| r.reads_battery() || sleeping.contains(key))
                        .map(|(key, _)| key)
                        .collect();
                    let keys: Vec<String> = if busy || in_game {
                        Vec::new()
                    } else if full_due {
                        connected
                    } else {
                        connected.into_iter().filter(|k| sleeping.contains(k) || kicked.contains(k)).collect()
                    };
                    let service = v.hid_service();
                    Some((service, keys, in_game || busy))
                }) else {
                    return;
                };
                if defer {
                    crate::activity::ACTIVITY
                        .sleep(&executor, Duration::from_secs(15), Duration::from_secs(60))
                        .await;
                    deferred = true;
                    continue;
                }
                if full_due {
                    last_full = Instant::now();
                }
                if !keys.is_empty() {
                    // Opening the receiver at all can stall it briefly;
                    // land the poll between slides, not mid-slide. Capped
                    // so a constantly-moving mouse cannot starve the poll.
                    let started = Instant::now();
                    while started.elapsed() < Duration::from_secs(2)
                        && !crate::active_mouse::quiet_for(Duration::from_millis(600))
                    {
                        executor.timer(Duration::from_millis(100)).await;
                    }
                }
                for key in keys {
                    // The idle wait (and any earlier key's read) takes
                    // seconds, so the conditions sampled above may be
                    // stale by now: a game may have come to the front or
                    // a write may have started. Recheck before each
                    // connection, and keep the refresh due when deferring.
                    let blocked = view.update(cx, |v: &mut Self, _| {
                        v.devices.writing.is_some()
                            || v.devices.tab == DeviceTab::Buttons && v.devices.open.is_some()
                            || v.focused_game.is_some()
                            || !v.profile_overrides.is_empty()
                    });
                    if !matches!(blocked, Ok(false)) {
                        if full_due {
                            if let Some(t) = last_full.checked_sub(REFRESH) {
                                last_full = t;
                            }
                        }
                        break;
                    }
                    kicked.remove(&key);
                    let read_since = Instant::now();
                    let read = service.connect_battery(&key).await;
                    if matches!(view.update(cx, |v: &mut Self, _| v.is_connecting(&key)), Ok(true)) {
                        continue;
                    }
                    let error = match read {
                        Ok(Ok(device)) => {
                            let mut readout = DeviceReadout::from_status(&device.status, None, Default::default());
                            let awaits = readout.awaits_battery;
                            if readout.battery.is_none()
                                && !sleeping.contains(&key)
                                && matches!(view.update(cx, |v: &mut Self, _| v.still_without_battery(&key, awaits)), Ok(true))
                            {
                                if awaits {
                                    kicked.insert(key);
                                }
                                continue;
                            }
                            let woke = readout.battery.is_some() && sleeping.remove(&key);
                            let missed_again = readout.battery.is_none() && !sleeping.insert(key.clone());
                            let updated = view.update(cx, |v: &mut Self, cx| {
                                let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else {
                                    return;
                                };
                                let keyboard = tile.keyboard;
                                let TileStatus::Connected(r) = &mut tile.status else {
                                    return;
                                };
                                if readout.battery.is_none() && (!missed_again || r.battery.is_none()) {
                                    return;
                                }
                                readout.keep_newer_charge(r, read_since);
                                r.battery = readout.battery;
                                r.awaits_battery = false;
                                r.charging = readout.charging;
                                r.full = readout.full;
                                r.level_due = readout.level_due;
                                if keyboard {
                                    if let Some(fresh) = device.tabs.as_ref().and_then(|tabs| {
                                        tabs.advanced
                                            .iter()
                                            .flat_map(|section| section.controls.iter())
                                            .find(|control| control.label == "Battery")
                                    }) {
                                        let mut updated_control = false;
                                        for section in &mut r.tabs.advanced {
                                            for control in &mut section.controls {
                                                if control.label == "Battery" {
                                                    control.current = fresh.current.clone();
                                                    updated_control = true;
                                                }
                                            }
                                        }
                                        if !updated_control {
                                            if let Some(section) = r.tabs.advanced.iter_mut().find(|s| s.title == "Keyboard") {
                                                section.controls.push(fresh.clone());
                                            } else {
                                                r.tabs.advanced.insert(0, crate::hid::Section {
                                                    title: "Keyboard".into(),
                                                    controls: vec![fresh.clone()],
                                                });
                                            }
                                        }
                                    }
                                }
                                if let Some(percent) = readout.battery {
                                    v.battery.record_sample(&key, now_unix(), percent, readout.charging, readout.full, woke, crate::active_mouse::used_secs(&key));
                                }
                                v.notify_plugins();
                                v.refresh_tray_battery();
                                v.check_low_battery_alerts(cx);
                                if !keyboard {
                                    v.reapply_host(&key, Some(&device.status), cx);
                                    if woke {
                                        v.mouse_is_back(&key, cx);
                                        v.sync_running_profiles(cx);
                                    }
                                }
                                cx.notify();
                            });
                            if updated.is_err() {
                                return;
                            }
                            continue;
                        }
                        Ok(Err(error)) if error.contains("already busy with another request") => {
                            kicked.insert(key);
                            continue;
                        }
                        Ok(Err(error)) => error,
                        Err(_) => {
                            sleeping.remove(&key);
                            continue;
                        }
                    };
                    if matches!(view.update(cx, |v: &mut Self, _| v.awaits_battery(&key)), Ok(true)) {
                        kicked.insert(key);
                        continue;
                    }
                    if sleeping.insert(key.clone()) {
                        continue;
                    }
                    sleeping.remove(&key);
                    let updated = view.update(cx, |v: &mut Self, cx| {
                        let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
                        if !matches!(tile.status, TileStatus::Connected(_)) {
                            return;
                        }
                        // Stored in English on purpose: `is_sleep_timeout_error`
                        // classifies this string to drive the sleeping-device
                        // retry, so it must not depend on the UI language.
                        // It is translated when displayed (see
                        // `device_io::display_failed_error`).
                        tile.status = TileStatus::Failed(if super::device_io::is_sleep_timeout_error(&error) {
                            error
                        } else if tile.keyboard {
                            format!("The keyboard did not answer: {error}")
                        } else {
                            format!("The mouse did not answer: {error}")
                        });
                        v.retry_sleeping(key.clone(), cx);
                        v.refresh_presence(cx);
                        cx.notify();
                    });
                    if updated.is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn render_battery_graph(&self, key: &str, r: &DeviceReadout, cx: &mut Context<Self>) -> Div {
        let charging = r.charging;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let danger = cx.theme().danger;
        let green = hsla(142.0 / 360.0, 0.72, 0.45, 1.0);
        let border = cx.theme().border;
        let grid = Hsla { a: 0.10, ..fg };
        let range = self.battery.range;
        let now = now_unix();
        let low_threshold = self.settings.low_battery_threshold;
        let show_threshold = self.settings.low_battery_alert && low_threshold > 0 && low_threshold < 100;

        let full_samples: Vec<BatterySample> = self
            .battery
            .samples
            .get(key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let (edges, buckets) = build_buckets(&full_samples, range, now);
        let start = *edges.first().unwrap_or(&now);
        let end = *edges.last().unwrap_or(&now);
        let has_visible = buckets.iter().any(|b| b.count > 0);

        let title = super::device_overview::card_title("Battery history", cx);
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
                    .child(crate::i18n::t(r.label()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.battery.range != r {
                            this.battery.range = r;
                            this.battery.hover = None;
                            cx.notify();
                        }
                    }))
            }));

        let hovered_idx = self
            .battery
            .hover
            .as_ref()
            .filter(|(device, _)| device == key)
            .map(|(_, idx)| *idx);
        let hovered_bucket = hovered_idx.and_then(|idx| buckets.get(idx).copied());

        let latest_level = full_samples.last().map(|s| s.percent);

        let reading = match (hovered_bucket, latest_level) {
            (Some(b), _) if b.count > 0 => {
                let level_str = if b.min.round() != b.max.round() {
                    format!("{:.0}–{:.0}%", b.min, b.max)
                } else {
                    format!("{:.0}%", b.last)
                };
                crate::i18n::tf(
                    "{level}{charging} · {when}",
                    &[
                        ("level", &level_str),
                        ("charging", if b.charging { crate::i18n::t(" · charging") } else { "" }),
                        ("when", &format_bucket_label(&b, range, now)),
                    ],
                )
            }
            (Some(b), _) => crate::i18n::tf("No readings · {when}", &[("when", &format_bucket_label(&b, range, now))]),
            (None, Some(level)) => crate::i18n::tf(
                "{level}%{charging}",
                &[
                    ("level", &format!("{level:.0}")),
                    ("charging", if charging { crate::i18n::t(" · charging") } else { "" }),
                ],
            ),
            (None, None) => String::new(),
        };

        let autopilot_banner = self.autopilot_saved_polling.get(key).copied().map(|saved_hz| {
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded_md()
                .border_1()
                .border_color(Hsla { a: 0.35, ..accent })
                .bg(Hsla { a: 0.10, ..accent })
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(IconName::BatteryCharging).size(px(14.)).text_color(accent))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(format!("Battery Autopilot active · saved {saved_hz} Hz")),
                        ),
                )
                .child(
                    Button::new("autopilot-restore-now")
                        .ghost()
                        .compact()
                        .label(crate::i18n::t("Restore"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.battery_autopilot_enabled = false;
                            this.settings.save();
                            this.reconcile_battery_autopilot(cx);
                            cx.notify();
                        })),
                )
        });

        let header = h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .child(h_flex().items_center().gap_3().child(title).child(range_pills))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(reading));

        let insights = compute_battery_insights(&full_samples, now, latest_level, charging);
        let is_low = !charging
            && latest_level.is_some_and(|pct| pct <= f64::from(low_threshold));
        let is_full = r.is_full(latest_level);

        let primary_stat: Option<Div> = if charging || is_full {
            if is_full {
                Some(
                    div().flex().flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Status")))
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(green)
                                .child(crate::i18n::t("Fully charged")),
                        ),
                )
            } else if let Some(to_full) = insights.est_to_full_secs {
                Some(
                    div().flex().flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Est. to full")))
                        .child(
                            h_flex()
                                .items_baseline()
                                .gap_1()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(green)
                                        .child(format!("~{}", format_duration_short(to_full))),
                                )
                                .child(div().text_xs().text_color(muted).child(crate::i18n::t("charging"))),
                        ),
                )
            } else {
                let charge_samples = full_samples.iter().filter(|s| s.charging && !s.full).count();
                let hint = if charge_samples < 2 {
                    format!("Estimating ({charge_samples}/2 readings)")
                } else {
                    "Estimating · waiting for % increase".to_string()
                };
                Some(
                    div().flex().flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Status")))
                        .child(
                            h_flex()
                                .items_baseline()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(green)
                                        .child(crate::i18n::t("Charging")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(hint),
                                ),
                        ),
                )
            }
        } else if let Some(rem) = insights.est_remaining_secs {
            Some(
                div().flex().flex_col()
                    .gap(px(2.))
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Est. remaining")))
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_1()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if is_low { danger } else { fg })
                                    .child(format_use_hours(rem, USE_SHORT)),
                            )
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("of use"))),
                    ),
            )
        } else {
            let discharge_samples = full_samples.iter().filter(|s| !s.charging && !s.full).count();
            let hint = if discharge_samples < 4 {
                format!("{discharge_samples}/4 readings")
            } else {
                "Waiting for battery drop".to_string()
            };
            Some(
                div().flex().flex_col()
                    .gap(px(2.))
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Est. remaining")))
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(crate::i18n::t("Calculating…")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(hint),
                            ),
                    ),
            )
        };

        let mut secondary_stats: Vec<Div> = Vec::new();
        for (hz, rate) in drain_by_polling_rate(&full_samples).into_iter().rev().take(2) {
            secondary_stats.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_xs().text_color(muted).child(format!("{hz} Hz drain")))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(format!("~{rate:.1}% / hr")),
                    ),
            );
        }
        if charging && !is_full {
            if let Some(rate) = insights.charge_per_hour {
                let label = if rate >= 10.0 {
                    crate::i18n::tf("~{rate}% / hr", &[("rate", &format!("{rate:.0}"))])
                } else {
                    crate::i18n::tf("~{rate}% / hr", &[("rate", &format!("{rate:.1}"))])
                };
                secondary_stats.push(
                    div().flex().flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Charge rate")))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(label),
                        ),
                );
            }
        }
        if let Some(rate) = insights.drain_per_hour {
            secondary_stats.push(
                div().flex().flex_col()
                    .gap(px(2.))
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Active drain")))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::tf("~{rate}% / hr", &[("rate", &format!("{rate:.1}"))])),
                    ),
            );
        }
        if !charging {
            if let Some(ts) = insights.last_charged {
                secondary_stats.push(
                    div().flex().flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Last charged")))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(format_sample_time(ts, now)),
                        ),
                );
            }
        }

        let summary_strip = if primary_stat.is_some() || !secondary_stats.is_empty() {
            let mut row = h_flex()
                .justify_between()
                .items_center()
                .gap_4()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(Hsla { a: 0.04, ..fg })
                .border_1()
                .border_color(if charging {
                    Hsla { a: 0.22, ..green }
                } else if is_low {
                    Hsla { a: 0.22, ..danger }
                } else {
                    Hsla { a: 0.08, ..fg }
                });
            if let Some(hero) = primary_stat {
                row = row.child(hero);
            }
            if !secondary_stats.is_empty() {
                row = row.child(h_flex().items_center().gap_5().children(secondary_stats));
            }
            Some(row)
        } else {
            None
        };

        let mut card = panel(cx).child(header).children(autopilot_banner);
        if let Some(strip) = summary_strip {
            card = card.child(strip);
        }

        if !has_visible {
            let msg = if full_samples.is_empty() {
                crate::i18n::t("No readings yet.")
            } else {
                crate::i18n::t(range.empty_label())
            };
            return card.child(div().text_xs().text_color(muted).child(msg));
        }

        let threshold_color = Hsla { a: 0.35, ..danger };
        let threshold_y = 1.0 - (f32::from(low_threshold) / 100.0).clamp(0.0, 1.0);
        let now_marker_x = (range == BatteryRange::Day && end > start)
            .then(|| ((now.saturating_sub(start)) as f32 / (end - start) as f32).clamp(0.0, 1.0));
        let now_marker_color = Hsla { a: 0.30, ..fg };
        let grid_canvas = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = |x: f32, y: f32| {
                    point(bounds.origin.x + bounds.size.width * x, bounds.origin.y + bounds.size.height * y)
                };
                for y in [0.0, 0.5, 1.0] {
                    window.paint_quad(fill(Bounds::new(at(0.0, y), size(bounds.size.width, px(1.))), grid));
                }
                if show_threshold {
                    let y = bounds.origin.y + bounds.size.height * threshold_y;
                    let width: f32 = bounds.size.width.into();
                    let dash = 4.0_f32;
                    let gap = 4.0_f32;
                    let mut x = 0.0_f32;
                    while x < width {
                        let seg_w = dash.min(width - x);
                        window.paint_quad(fill(
                            Bounds::new(point(bounds.origin.x + px(x), y), size(px(seg_w), px(1.))),
                            threshold_color,
                        ));
                        x += dash + gap;
                    }
                }
                if let Some(nx) = now_marker_x {
                    window.paint_quad(fill(
                        Bounds::new(at(nx, 0.0), size(px(1.), bounds.size.height)),
                        now_marker_color,
                    ));
                }
            },
        )
        .absolute()
        .size_full();

        let any_hovered = hovered_bucket.is_some();
        let bars = h_flex()
            .relative()
            .size_full()
            .items_end()
            .gap(px(3.))
            .children(buckets.iter().copied().map(|bucket| {
                let is_hovered = hovered_idx == Some(bucket.index);
                let device = key.to_string();
                let idx = bucket.index;
                let bar = if bucket.count > 0 {
                    let bar_h = ((bucket.last as f32 / 100.0) * HEIGHT).clamp(3.0, HEIGHT);
                    let base = if bucket.charging {
                        green
                    } else if bucket.last <= f64::from(low_threshold) {
                        danger
                    } else {
                        accent
                    };
                    let alpha = if is_hovered {
                        1.0
                    } else if any_hovered {
                        0.50
                    } else {
                        0.82
                    };
                    div()
                        .w_full()
                        .h(px(bar_h))
                        .rounded_t(px(3.))
                        .bg(Hsla { a: alpha, ..base })
                } else {
                    let alpha = if is_hovered { 0.24 } else { 0.08 };
                    div()
                        .w_full()
                        .h(px(3.))
                        .rounded_t(px(2.))
                        .bg(Hsla { a: alpha, ..fg })
                };

                div()
                    .id(SharedString::from(format!("battery-bar-{key}-{}-{idx}", range.label())))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_end()
                    .rounded_sm()
                    .when(is_hovered, |d| d.bg(Hsla { a: 0.06, ..fg }))
                    .child(bar)
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        let here = Some((device.clone(), idx));
                        if *over {
                            this.battery.hover = here;
                        } else if this.battery.hover == here {
                            this.battery.hover = None;
                        }
                        cx.notify();
                    }))
            }));

        let chart = div()
            .relative()
            .flex_1()
            .h(px(HEIGHT))
            .child(grid_canvas)
            .child(bars);

        let labels = [100, 50, 0].into_iter().map(|mark| {
            div()
                .absolute()
                .right_0()
                .top(px(HEIGHT * (100 - mark) as f32 / 100.0 - 7.0))
                .text_xs()
                .text_color(muted)
                .child(mark.to_string())
        });

        let edge_max = edges.len().saturating_sub(1);
        let ticks: Vec<String> = (0..=4)
            .map(|step| {
                let edge_idx = (edge_max * step) / 4;
                let tick_ts = edges.get(edge_idx).copied().unwrap_or(now);
                format_axis_tick(tick_ts, range, step == 4)
            })
            .collect();

        card.child(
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
        add_calendar_days, build_buckets, changed_vendors, choose_tray_battery, compute_battery_insights, format_axis_tick,
        format_clock_12h, format_duration_short, format_hour_12h, format_use_hours, tray_estimate, BatteryLog, BatteryRange,
        BatterySample, MAX_SAMPLES, REFRESH, RETENTION_SECS, USE_LEFT, USE_SHORT,
    };
    use self::Seg::*;

    #[test]
    fn a_plugged_or_unplugged_device_rechecks_its_vendor() {
        let keys = |list: &[&str]| list.iter().map(|key| key.to_string()).collect::<Vec<_>>();
        let dongle = keys(&["1532:00c8", "046d:c547"]);
        let cabled = keys(&["1532:00c8", "046d:c547", "1532:00c7"]);
        assert_eq!(changed_vendors(&dongle, &cabled), ["1532"]);
        assert_eq!(changed_vendors(&cabled, &dongle), ["1532"]);
        assert!(changed_vendors(&dongle, &dongle).is_empty());
    }

    #[test]
    fn a_mouse_that_says_it_charges_shows_it_at_once_and_is_read_again() {
        use super::super::{AppView, DeviceReadout, TileStatus};
        let key = "046d:c547";
        let status = |state: &str, percent: Option<u8>| {
            let status = serde_json::json!({ "brand": "Logitech", "batteryState": state, "batteryPercent": percent });
            TileStatus::Connected(DeviceReadout::from_status(&status, None, Default::default()))
        };
        let mut view = AppView::new();
        let found = serde_json::json!({ "info": { "key": key, "vendorId": 0x046d, "productId": 0xc547, "productString": "", "manufacturerString": "" }, "brands": ["Logitech"] });
        let mut tile = view.new_tile(&serde_json::from_value(found).unwrap());
        tile.status = status("Discharging", Some(60));
        view.devices.tiles = vec![tile];
        let (tx, mut due) = futures::channel::mpsc::unbounded();
        view.battery_due = Some(tx);
        let charge = |key: &str, charging, full| crate::logitech_wake::Charge { key: key.into(), charging, full };
        let shown = |view: &AppView| match &view.devices.tiles[0].status {
            TileStatus::Connected(r) => (r.battery, r.charging, r.full),
            _ => (None, false, false),
        };
        assert!(!view.take_charge(&charge(key, false, false)));
        assert!(!view.take_charge(&charge("046d:c539", true, false)));
        assert!(due.try_recv().is_err());
        assert!(view.take_charge(&charge(key, true, false)));
        assert_eq!((shown(&view), due.try_recv().ok().as_deref()), ((Some(60.0), true, false), Some(key)));
        assert!(!view.take_charge(&charge(key, true, false)));
        assert!(due.try_recv().is_err());
        assert!(view.take_charge(&charge(key, false, true)));
        assert_eq!((shown(&view), due.try_recv().ok().as_deref()), ((Some(60.0), false, true), Some(key)));
        assert!(view.fresh_levels().is_empty());
        view.devices.tiles[0].status = status("Full", Some(100));
        let [(_, _, percent, charging, full)] = view.fresh_levels().try_into().unwrap();
        assert!(view.battery.should_alert_full(key, percent, charging, full, 100, true));
        for unread in [status("Unknown", None), TileStatus::Idle] {
            view.devices.tiles[0].status = unread;
            assert!(!view.take_charge(&charge(key, true, false)));
        }
        assert!(due.try_recv().is_err());
    }

    #[test]
    fn a_mouse_that_connects_without_its_battery_is_read_again() {
        use super::super::{AppView, DeviceReadout, TileStatus};
        let key = "1d57:fa60";
        let mut view = AppView::new();
        view.battery = BatteryLog::default();
        let found = serde_json::json!({ "info": { "key": key, "vendorId": 0x1d57, "productId": 0xfa60, "productString": "", "manufacturerString": "" }, "brands": ["Attack Shark"] });
        view.devices.tiles = vec![view.new_tile(&serde_json::from_value(found).unwrap())];
        let (tx, mut due) = futures::channel::mpsc::unbounded();
        view.battery_due = Some(tx);
        let mut connect = |percent: Option<u8>, awaits: bool| {
            let status = serde_json::json!({ "brand": "Attack Shark", "batteryPercent": percent, "awaitsBattery": awaits });
            let readout = DeviceReadout::from_status(&status, None, Default::default());
            let reads = readout.reads_battery();
            view.devices.tiles[0].status = TileStatus::Connected(readout);
            view.sample_battery(key, false);
            let kicked = due.try_recv().ok();
            let still = view.still_without_battery(key, true) && view.awaits_battery(key);
            let done = view.still_without_battery(key, false) && !view.awaits_battery(key);
            (reads, kicked, still, done)
        };
        assert_eq!(connect(None, true), (true, Some(key.to_string()), true, true));
        assert_eq!(connect(None, false), (false, None, true, true));
        assert_eq!(connect(Some(60), false), (true, None, false, false));
        assert!(!view.still_without_battery("046d:c547", true) && !view.is_connecting(key));
        view.devices.tiles[0].status = TileStatus::Connecting;
        assert!(view.is_connecting(key) && !view.awaits_battery(key));
    }

    #[test]
    fn a_level_from_before_the_charge_says_neither_low_nor_full() {
        use super::super::DeviceReadout;
        let read = |state: &str, percent: u8| {
            let status = serde_json::json!({ "brand": "Logitech", "batteryState": state, "batteryPercent": percent });
            DeviceReadout::from_status(&status, None, Default::default())
        };
        let mut lifted = read("Discharging", 15);
        assert!(lifted.is_low(20) && !lifted.is_low(14));
        lifted.level_due = true;
        assert!(!lifted.is_low(20));
        let mut docked = read("Charging", 100);
        assert!(docked.is_full(Some(100.0)) && !docked.is_full(Some(98.0)));
        docked.level_due = true;
        assert!(!docked.is_full(Some(100.0)));
        let before = std::time::Instant::now();
        docked.charge_heard = Some(before);
        let mut old = read("Discharging", 15);
        old.keep_newer_charge(&docked, before);
        assert!(old.charging && old.level_due && !old.is_low(20));
        docked.level_due = false;
        let mut late = read("Discharging", 15);
        late.keep_newer_charge(&docked, before);
        assert!(late.charging && !late.level_due && late.battery == Some(100.0));
        let mut next = read("Discharging", 15);
        next.keep_newer_charge(&docked, before + std::time::Duration::from_millis(1));
        assert!(!next.charging && next.is_low(20));
        assert!(read("Full", 100).is_full(None));
        assert!(!read("Discharging", 100).is_full(Some(100.0)));
    }

    const T0: u64 = 1_800_000_000;

    #[derive(Clone, Copy, PartialEq)]
    enum Seg {
        Use,
        Idle,
        Charge,
        Full,
    }

    fn sample(at: u64, percent: f64, charging: bool) -> BatterySample {
        BatterySample { at, percent, charging, after_sleep: false, full: false, used: None, polling_hz: None }
    }

    fn used_sample(at: u64, percent: f64, used: u32) -> BatterySample {
        BatterySample { used: Some(used), ..sample(at, percent, false) }
    }

    fn trace(start: f64, segments: &[(Seg, f64, f64)], step: f64) -> Vec<BatterySample> {
        let quantize = |level: f64| (level / step).round() * step;
        let mut level = start;
        let mut samples = vec![sample(T0, quantize(level), false)];
        for &(seg, hours, rate) in segments {
            for _ in 0..(hours * 12.0).round() as u32 {
                for _ in 0..30 {
                    let charge = if level < 80.0 { 80.0 } else if level < 90.0 { 30.0 } else { 15.0 };
                    level = match seg {
                        Charge => (level + charge / 360.0).min(100.0),
                        Full => level,
                        Use | Idle => (level - rate / 360.0).max(0.0),
                    };
                }
                let at = samples.last().map_or(T0, |s| s.at) + 300;
                samples.push(BatterySample {
                    charging: seg == Charge && level < 100.0,
                    full: seg == Full || (seg == Charge && level >= 100.0),
                    used: Some(if seg == Use { 300 } else { 0 }),
                    ..sample(at, quantize(level), false)
                });
            }
        }
        samples
    }

    fn drain(samples: &[BatterySample]) -> Option<f64> {
        let last = samples.last().expect("samples");
        compute_battery_insights(samples, last.at, Some(last.percent), false).drain_per_hour
    }

    #[test]
    fn tray_estimate_reads_time_left_or_to_full() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        let mut samples: Vec<BatterySample> =
            (0..=12).map(|i| used_sample(T0 + i * 1800, 90.0 - i as f64, 1800)).collect();
        samples[0].used = None;
        let now = samples[12].at;
        assert_eq!(tray_estimate(&samples, now, 78.0, false).as_deref(), Some("about 40h of use left"));
        assert_eq!(tray_estimate(&samples, now, 1.0, false).as_deref(), Some("less than 1h of use left"));
        assert_eq!(tray_estimate(&samples[..3], now, 88.0, false), None);

        samples.extend((0..=2).map(|i| sample(now + 1800 + i * 900, 40.0 + i as f64 * 10.0, true)));
        let now = samples.last().map_or(now, |s| s.at);
        assert_eq!(tray_estimate(&samples, now, 60.0, true).as_deref(), Some("full in about 1h 45m"));

        let first_charge: Vec<BatterySample> = (0..10).map(|i| sample(T0 + i * 300, 20.0 + i as f64 * 6.0, true)).collect();
        assert_eq!(tray_estimate(&first_charge, T0 + 2700, 74.0, true).as_deref(), Some("full in about 50m"));
    }

    #[test]
    fn coarse_steps_count_sessions_without_a_step() {
        let mut plan = Vec::new();
        for _ in 0..7 {
            plan.extend([(Use, 0.5, 3.0), (Idle, 1.5, 0.0)].repeat(6));
            plan.push((Idle, 12.0, 0.0));
        }
        for step in [5.0, 10.0] {
            let rate = drain(&trace(100.0, &plan, step)).expect("drain rate");
            assert!((rate - 3.0).abs() <= 0.45, "{step}% steps: {rate}");
        }
    }

    #[test]
    fn full_on_the_cable_is_not_drain() {
        let samples = trace(40.0, &[(Charge, 3.0, 0.0), (Full, 8.0, 0.0), (Use, 8.0, 3.0)], 1.0);
        let rate = drain(&samples).expect("drain rate");
        assert!((rate - 3.0).abs() <= 0.15, "unexpected rate: {rate}");
    }

    #[test]
    fn idle_and_sleep_fold_into_the_use_rate() {
        let mut plan = [(Use, 0.5, 3.0), (Idle, 0.5, 0.2)].repeat(8);
        plan.push((Idle, 16.0, 0.2));
        let rate = drain(&trace(100.0, &plan, 1.0)).expect("drain rate");
        assert!((rate - 4.0).abs() <= 0.3, "unexpected rate: {rate}");
    }

    #[test]
    fn game_gap_keeps_its_drop() {
        let with_game = |before: &[(Seg, f64, f64)], secs: u32, points: f64, after: &[(Seg, f64, f64)]| {
            let mut samples = trace(100.0, before, 1.0);
            let last = *samples.last().expect("samples");
            let game_end = last.at + u64::from(secs);
            samples.push(used_sample(game_end, last.percent - points, secs));
            let after = trace(last.percent - points, after, 1.0);
            samples.extend(after.into_iter().skip(1).map(|s| BatterySample { at: s.at - T0 + game_end, ..s }));
            drain(&samples).expect("drain rate")
        };
        let rate = with_game(&[(Use, 1.0, 2.0)], 7200, 10.0, &[(Use, 1.0, 2.0)]);
        assert!((rate - 3.5).abs() <= 0.1, "unexpected rate: {rate}");
        let rate = with_game(&[(Use, 2.0, 2.0)], 10_800, 15.0, &[(Use, 1.0, 2.0), (Idle, 8.0, 0.0), (Use, 2.0, 2.0)]);
        assert!((rate - 3.5).abs() <= 0.2, "game ends the window: {rate}");
    }

    #[test]
    fn window_follows_a_drain_change() {
        let mut plan = [(Use, 4.0, 2.0), (Idle, 20.0, 0.0)].repeat(7);
        plan.push((Use, 4.0, 4.0));
        let day1 = drain(&trace(100.0, &plan, 1.0)).expect("day 1");
        plan.extend([(Idle, 20.0, 0.0), (Use, 4.0, 4.0)]);
        let day2 = drain(&trace(100.0, &plan, 1.0)).expect("day 2");
        assert!((day1 - 4.0).abs() <= 0.8, "day 1: {day1}");
        assert!((day2 - 4.0).abs() <= 0.2, "day 2: {day2}");
    }

    #[test]
    fn rises_up_to_10_do_not_split() {
        let mut samples = trace(100.0, &[(Use, 10.0, 3.0)], 1.0);
        for (i, s) in samples.iter_mut().enumerate() {
            s.percent += [0.0, 2.0, 0.0, -2.0][i % 4];
        }
        let rate = drain(&samples).expect("drain rate");
        assert!((rate - 3.0).abs() <= 0.3, "unexpected rate: {rate}");
    }

    #[test]
    fn hides_until_enough_data() {
        let series = |points: &[(f64, u32)]| -> Vec<BatterySample> {
            points
                .iter()
                .enumerate()
                .map(|(i, &(percent, used))| BatterySample {
                    used: (i > 0).then_some(used),
                    ..sample(T0 + i as u64 * 1200, percent, false)
                })
                .collect()
        };
        assert!(drain(&series(&[(100.0, 0), (97.0, 1200), (94.0, 1200), (90.0, 1200)])).is_some());
        assert!(drain(&series(&[(100.0, 0), (95.0, 1800), (90.0, 1800)])).is_none());
        assert!(drain(&series(&[(100.0, 0), (97.0, 1200), (94.0, 1200), (91.0, 1200)])).is_none());
        assert!(drain(&series(&[(100.0, 0), (97.0, 1000), (94.0, 1000), (90.0, 1000)])).is_none());
        assert!(drain(&series(&[(100.0, 0), (50.0, 36_000), (20.0, 36_000), (5.0, 36_000)])).is_none());
        let older = sample(T0 - 600, 41.0, false);
        let slow = [vec![older], series(&[(100.0, 0), (80.0, 2400), (60.0, 2400), (40.0, 2400)])].concat();
        assert!(drain(&slow).is_some());
        let fast = [vec![older], series(&[(100.0, 0), (80.0, 1200), (60.0, 1200), (40.0, 1200)])].concat();
        assert!(drain(&fast).is_none());
    }

    #[test]
    fn anchors_inside_a_coarse_step() {
        let mut samples = vec![sample(T0, 50.0, false)];
        for level in [40.0, 30.0, 20.0, 10.0, 0.0] {
            if level < 40.0 {
                let at = samples.last().map_or(T0, |s| s.at) + 19_875;
                samples.push(used_sample(at, level + 10.0, 19_875));
            }
            let at = samples.last().map_or(T0, |s| s.at) + 300;
            samples.push(used_sample(at, level, 300));
        }
        let now = samples.last().map_or(T0, |s| s.at);
        let insights = compute_battery_insights(&samples, now, Some(0.0), false);
        assert_eq!(insights.drain_per_hour, Some(2.0));
        let hours = insights.est_remaining_secs.expect("remaining") as f64 / 3600.0;
        assert!(hours >= 2.4, "unexpected hours: {hours}");
    }

    #[test]
    fn formats_coarse_hours() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        let secs = |hours: f64| (hours * 3600.0) as u64;
        assert_eq!(format_use_hours(secs(15.4), USE_SHORT), "~15h");
        assert_eq!(format_use_hours(secs(71.0), USE_SHORT), "~70h");
        assert_eq!(format_use_hours(secs(0.6), USE_SHORT), "less than 1h");
        assert_eq!(format_use_hours(secs(600.0), USE_SHORT), "500h+");
        assert_eq!(format_use_hours(secs(15.4), USE_LEFT), "about 15h of use left");
        assert_eq!(format_use_hours(secs(600.0), USE_LEFT), "500h+ of use left");
        assert_eq!(format_duration_short(secs(0.67)), "40m");
        assert_eq!(format_duration_short(secs(1.2)), "1h 15m");
        assert_eq!(format_duration_short(secs(4.4)), "4h");
    }

    #[test]
    fn to_full_follows_the_charge_curve() {
        let to_full = |samples: &[BatterySample], percent: f64| {
            let now = samples.last().map_or(T0, |s| s.at);
            let secs = compute_battery_insights(samples, now, Some(percent), true).est_to_full_secs;
            secs.expect("to full") as f64 / 3600.0
        };
        let full_charge = trace(40.0, &[(Use, 10.0, 3.0), (Charge, 2.0, 0.0)], 1.0);
        let hours = to_full(&full_charge, 85.0);
        assert!((hours / (5.0 / 30.0 + 10.0 / 15.0) - 1.0).abs() <= 0.15, "from 85: {hours}");
        let top_ups = trace(100.0, &[(Use, 2.0, 10.0), (Charge, 1.5, 0.0)].repeat(3), 1.0);
        let hours = to_full(&top_ups, 20.0);
        assert!((hours / (60.0 / 80.0 + 10.0 / 30.0 + 10.0 / 15.0) - 1.0).abs() <= 0.2, "from 20: {hours}");
    }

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
        // An active mouse that is unknown, unread or not connected never borrows another mouse's battery.
        assert_eq!(choose_tray_battery(&tiles, Some("other"), None, true), None);
        assert_eq!(choose_tray_battery(&tiles, Some("other"), Some("slx"), true), None);
        // A split receiver function keeps its #family key but the active
        // monitor only knows VID:PID; a keyboard key must not match.
        let split = [
            ("046d:c547#8&160c9d34", true, true),
            ("046d:c547#8&235a1e6b/keyboard", true, true),
        ];
        assert_eq!(choose_tray_battery(&split, Some("046d:c547"), None, true), Some(0));
        assert_eq!(
            choose_tray_battery(&[("046d:c547#8&235a1e6b/keyboard", true, true)], Some("046d:c547"), None, true),
            None
        );
        assert_eq!(
            choose_tray_battery(
                &[("046d:c547", true, true), ("046d:c547#8&160c9d34", true, true)],
                Some("046d:c547"),
                None,
                true
            ),
            None
        );
        let idle = [("moving", false, false), ("idle", true, true)];
        assert_eq!(choose_tray_battery(&idle, Some("moving"), Some("idle"), true), None);
        assert_eq!(choose_tray_battery(&tiles, Some(""), Some("ulx"), true), Some(2));
        assert_eq!(choose_tray_battery(&tiles, Some(""), None, true), Some(1));
    }

    #[test]
    fn keeps_changes_and_periodic_readings() {
        let mut log = BatteryLog::default();
        let start = 1_700_000_000u64;
        let step = REFRESH.as_secs();
        assert!(log.record_sample("m", start, 80.0, false, false, false, None));
        assert!(!log.record_sample("m", start + 60, 80.0, false, false, false, None));
        assert!(log.record_sample("m", start + 90, 79.0, false, false, false, None));
        assert!(log.record_sample("m", start + 120, 79.0, true, false, false, None));
        assert!(log.record_sample("m", start + 120 + step, 79.0, true, false, false, None));
        for i in 0..MAX_SAMPLES + 5 {
            log.record_sample("m", start + step * (i as u64 + 3), 50.0, false, false, false, None);
        }
        assert!(log.samples["m"].len() <= MAX_SAMPLES);
    }

    #[test]
    fn prunes_samples_older_than_retention_and_roundtrips_disk() {
        let mut log = BatteryLog::default();
        let now = 1_800_000_000u64;
        log.record_sample("m", now - RETENTION_SECS - 100, 95.0, false, false, false, None);
        log.record_sample("m", now - 3600, 72.0, false, false, false, None);
        log.record_sample("m", now, 70.0, true, false, false, None);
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
    fn record_sample_tracks_use() {
        let mut log = BatteryLog::default();
        let start = 1_700_000_000u64;
        assert!(log.record_sample("m", start, 80.0, false, false, false, Some(600)));
        assert!(log.record_sample("m", start + 300, 80.0, false, false, false, Some(660)));
        assert!(!log.record_sample("m", start + 360, 80.0, false, false, false, Some(720)));
        assert!(log.record_sample("m", start + 420, 79.0, false, false, false, Some(780)));
        assert!(log.record_sample("m", start + 420, 78.0, false, false, false, Some(840)));
        assert!(log.record_sample("m", start + 480, 78.0, false, true, false, Some(840)));
        assert!(!log.record_sample("m", start + 540, 78.0, false, true, false, Some(900)));
        assert!(log.record_sample("m", start + 600, 78.0, false, false, false, None));
        assert!(log.record_sample("m", start + 900, 78.0, false, false, false, Some(960)));
        let used: Vec<Option<u32>> = log.samples["m"].iter().map(|s| s.used).collect();
        assert_eq!(used, [None, Some(60), Some(180), Some(0), None, Some(120)]);
        assert!(log.samples["m"][3].full);
        assert!(log.record_sample("other", start, 50.0, false, false, false, Some(5_000)));
        assert_eq!(log.samples["other"][0].used, None);
    }

    #[test]
    fn use_counts_from_zero_when_the_first_reading_came_before_any_input() {
        let mut log = BatteryLog::default();
        assert!(log.record_sample("m", T0, 80.0, false, false, false, None));
        assert!(log.record_sample("m", T0 + 300, 80.0, false, false, false, None));
        assert!(log.record_sample("m", T0 + 10_800, 65.0, false, false, false, Some(9_000)));
        assert!(log.record_sample("n", T0, 80.0, false, false, false, None));
        assert!(log.record_sample("n", T0, 79.0, false, false, false, Some(60)));
        let used = |key: &str| log.samples[key].iter().map(|s| s.used).collect::<Vec<_>>();
        assert_eq!(used("m"), [None, None, Some(9_000)]);
        assert_eq!(used("n"), [None]);
    }

    #[test]
    fn history_without_new_fields_loads() {
        let now = 1_800_000_000u64;
        let old = format!(r#"{{"devices":{{"m":[{{"at":{now},"percent":50.0,"charging":false}}]}}}}"#);
        let path = std::env::temp_dir().join(format!("openmouse-battery-old-{now}.json"));
        std::fs::write(&path, &old).expect("write old history");
        let loaded = BatteryLog::load_from(&path, now);
        let _ = std::fs::remove_file(&path);
        let s = loaded.samples["m"][0];
        assert!(!s.full);
        assert_eq!(s.used, None);
        assert_eq!(
            serde_json::to_string(&sample(now, 50.0, false)).expect("serialize"),
            format!(r#"{{"at":{now},"percent":50.0,"charging":false}}"#)
        );
    }

    #[test]
    fn builds_calendar_aligned_buckets_and_preserves_gaps() {
        let now = 1_700_000_000u64;
        let edges = BatteryRange::Day.bucket_edges(now);
        assert_eq!(edges.len(), 25);
        let start = edges[0];
        let end = edges[24];
        assert_eq!(end - start, 24 * 3600);
        assert_eq!(BatteryRange::Week.bucket_edges(now).len(), 29);
        assert_eq!(BatteryRange::Month.bucket_edges(now).len(), 31);
        let samples = vec![
            sample(start + 600, 90.0, false),
            sample(start + 1800, 87.0, false),
            // Within 60s clock-skew tolerance of `now`: included in last bucket.
            sample(now + 30, 95.0, true),
            // Beyond `now + 60` even though still `< end`: must be rejected.
            sample(now + 120, 10.0, false),
        ];
        let (_, buckets) = build_buckets(&samples, BatteryRange::Day, now);
        assert_eq!(buckets.len(), 24);
        assert_eq!(buckets[0].count, 2);
        assert_eq!(buckets[0].min, 87.0);
        assert_eq!(buckets[0].max, 90.0);
        assert_eq!(buckets[0].last, 87.0);
        assert!(!buckets[0].charging);
        assert_eq!(buckets[1].count, 0);
        assert_eq!(buckets[23].count, 1);
        assert_eq!(buckets[23].last, 95.0);
        assert!(buckets[23].charging);
    }

    #[test]
    fn awake_fallback_without_use_counter() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        let now = 1_700_050_000u64;
        let mut samples = vec![sample(now - 8 * 3600, 80.0, true)];
        samples.extend((0..=10).map(|i| sample(now - 7 * 3600 - 1800 + i * 1800, 80.0 - i as f64, false)));
        samples.push(BatterySample { after_sleep: true, ..sample(now - 2 * 3600, 70.0, false) });
        samples.push(sample(now - 3600 - 1800, 70.0, false));
        samples.push(sample(now, 70.0, false));
        let insights = compute_battery_insights(&samples, now, Some(70.0), false);
        let rate = insights.drain_per_hour.expect("drain rate");
        assert!((rate - 10.0 / 5.5).abs() < 0.01, "unexpected rate: {rate}");
        assert_eq!(insights.last_charged, Some(now - 8 * 3600));
        let rem = insights.est_remaining_secs.expect("remaining");
        assert!((rem as i64 - 138_600).abs() < 300, "unexpected remaining: {rem}");
    }

    #[test]
    fn falls_back_to_awake_time_when_new_readings_carry_no_use() {
        let mut samples: Vec<BatterySample> = (0..=12).map(|i| sample(T0 + i * 1800, 90.0 - i as f64, false)).collect();
        samples[1].used = Some(1800);
        let rate = drain(&samples).expect("drain rate");
        assert!((rate - 2.0).abs() < 0.01, "unexpected rate: {rate}");
    }

    #[test]
    fn keeps_use_mode_over_the_first_reading_after_a_restart() {
        let mut samples = vec![sample(T0, 100.0, false)];
        samples.extend([97.0, 94.0, 90.0].iter().enumerate().map(|(i, &p)| used_sample(T0 + (i as u64 + 1) * 1200, p, 1000)));
        samples.push(sample(T0 + 4800, 89.0, false));
        assert_eq!(drain(&samples), None);
        samples.push(sample(T0 + 6000, 89.0, false));
        assert!(drain(&samples).is_some());
    }

    #[test]
    fn computes_charge_rate_and_time_to_full_ignoring_plateau() {
        let now = 1_700_100_000u64;
        let samples = vec![
            sample(now - 4 * 3600, 21.0, false),
            sample(now - 4 * 3600 + 300, 20.0, false),
            // Prior charge session: 20% -> 100% in 40 minutes (120%/h), followed by 20m at 100%.
            sample(now - 3 * 3600, 20.0, true),
            sample(now - 3 * 3600 + 20 * 60, 60.0, true),
            sample(now - 3 * 3600 + 40 * 60, 100.0, true),
            sample(now - 3 * 3600 + 60 * 60, 100.0, true),
            // Currently plugged in at 40%.
            sample(now, 40.0, true),
        ];
        let insights = compute_battery_insights(&samples, now, Some(40.0), true);
        let rate = insights.charge_per_hour.expect("charge rate");
        assert!((rate - 300.0).abs() < 0.5, "unexpected charge rate: {rate}");
        // 40 points below 80% at 2.5x the measured speed (12 s each), 20 above at 30 s -> 18 minutes.
        let to_full = insights.est_to_full_secs.expect("est to full");
        assert!((to_full as i64 - 1080).abs() < 30, "unexpected to_full: {to_full}");
        // At 100%, est_to_full_secs is None.
        let full_insights = compute_battery_insights(&samples, now, Some(100.0), true);
        assert_eq!(full_insights.est_to_full_secs, None);
    }

    #[test]
    fn clock_steps_back_while_charging_do_not_time_a_band() {
        let samples = [sample(T0, 40.0, true), sample(T0 + 600, 50.0, true), sample(T0 + 300, 60.0, true)];
        let insights = compute_battery_insights(&samples, T0 + 600, Some(60.0), true);
        assert_eq!((insights.charge_per_hour, insights.est_to_full_secs), (None, None));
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
    fn full_charge_alert_fires_once_and_rearms_below_95() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert_full("m", 99, true, false, 100, true));
        assert!(!log.should_alert_full("m", 100, false, false, 100, true));
        assert!(log.should_alert_full("m", 100, true, false, 100, true));
        assert!(!log.should_alert_full("m", 100, true, false, 100, true));
        assert!(!log.should_alert_full("m", 100, false, false, 100, true));
        assert!(!log.should_alert_full("m", 97, false, false, 100, true));
        assert!(!log.should_alert_full("m", 100, true, false, 100, true));
        assert!(!log.should_alert_full("m", 94, false, false, 100, true));
        assert!(log.should_alert_full("m", 100, true, false, 100, true));
        assert!(log.should_alert_full("other", 100, true, false, 100, true));
        assert!(!log.should_alert_full("ends-early", 98, true, false, 100, true));
        assert!(log.should_alert_full("ends-early", 99, false, true, 100, true));
        assert!(!log.should_alert_full("ends-early", 100, false, true, 100, true));
        assert!(!log.should_alert_full("full-at-start", 100, false, true, 100, true));
        log.note_charging("charged-unread");
        assert!(log.should_alert_full("charged-unread", 100, false, true, 100, true));
        assert!(log.should_alert("lifted-early", 15, false, 20));
        assert!(!log.should_alert("lifted-early", 15, false, 20));
        log.note_charging("lifted-early");
        assert!(log.should_alert("lifted-early", 15, false, 20));
        log.note_charging("taken-off");
        assert!(!log.should_alert_full("taken-off", 97, false, false, 100, true));
        assert!(!log.should_alert_full("taken-off", 100, false, true, 100, true));
    }

    #[test]
    fn charge_alert_fires_once_at_the_chosen_level() {
        let mut log = BatteryLog::default();
        let mut run = |key: &str, levels: &[(u8, bool)]| levels.iter().map(|(percent, charging)| log.should_alert_full(key, *percent, *charging, false, 80, true)).collect::<Vec<_>>();
        assert_eq!(run("passes", &[(60, false), (62, true), (79, true), (82, true), (90, true), (100, true)]), [false, false, false, true, false, false]);
        assert_eq!(run("wobbles", &[(79, true), (80, true), (79, false), (79, true), (80, true)]), [false, true, false, false, false]);
        assert_eq!(run("again", &[(78, true), (80, true), (74, false), (74, true), (81, true)]), [false, true, false, false, true]);
        assert_eq!(run("above", &[(85, false), (85, true), (99, true), (100, true), (100, true)]), [false, false, false, true, false]);
        assert_eq!(run("on battery", &[(100, false), (85, false), (80, false)]), [false; 3]);
        assert_eq!(run("plugged in between readings", &[(78, false), (84, true)]), [false, true]);
        assert_eq!(run("cable gone in between", &[(60, true), (82, true), (100, true), (85, true), (100, true)]), [false, true, false, false, true]);
        assert_eq!(run("slept", &[(85, true), (50, true), (79, true), (81, true)]), [false, false, false, true]);
        assert_eq!(run("first seen charging", &[(85, true), (100, true)]), [false, true]);
    }

    #[test]
    fn a_mouse_topping_up_on_its_dock_alerts_once() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert_full("m", 78, true, false, 80, true));
        assert!(log.should_alert_full("m", 82, true, false, 80, true));
        for _ in 0..3 {
            assert!(!log.should_alert_full("m", 97, false, true, 80, true));
            assert!(!log.should_alert_full("m", 96, true, false, 80, true));
        }
    }

    #[test]
    fn a_charge_alert_that_cannot_be_shown_yet_is_kept() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert_full("level", 60, true, false, 80, false));
        assert!(!log.should_alert_full("level", 82, true, false, 80, false));
        assert!(log.should_alert_full("level", 85, true, false, 80, true));
        assert!(!log.should_alert_full("full", 96, true, false, 100, false));
        assert!(!log.should_alert_full("full", 98, false, true, 100, false));
        assert!(log.should_alert_full("full", 98, false, true, 100, true));
        assert!(!log.should_alert_full("heard", 60, false, false, 80, true));
        log.note_charging("heard");
        assert!(log.should_alert_full("heard", 85, true, false, 80, true));
    }

    #[test]
    fn a_new_charge_alert_level_counts_for_the_charge_that_is_running() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert_full("lowered", 60, true, false, 100, true));
        assert!(!log.should_alert_full("lowered", 86, true, false, 100, true));
        assert!(log.should_alert_full("lowered", 86, true, false, 85, true));
        assert!(!log.should_alert_full("raised", 70, true, false, 80, true));
        assert!(log.should_alert_full("raised", 80, true, false, 80, true));
        assert!(!log.should_alert_full("raised", 81, true, false, 85, true));
        assert!(log.should_alert_full("raised", 85, true, false, 85, true));
        assert!(!log.should_alert_full("raised", 86, true, false, 80, true));
        assert!(log.should_alert_full("raised", 100, true, false, 100, true));
        assert!(!log.should_alert_full("tried", 70, true, false, 80, true));
        assert!(log.should_alert_full("tried", 82, true, false, 80, true));
        assert!(!log.should_alert_full("tried", 82, true, false, 90, true));
        assert!(!log.should_alert_full("tried", 82, true, false, 80, true));
        assert!(!log.should_alert_full("tried", 91, true, false, 90, false));
        assert!(log.should_alert_full("tried", 92, true, false, 90, true));
    }

    #[test]
    fn a_charge_that_ended_with_the_cable_does_not_count_for_the_next_one() {
        let mut log = BatteryLog::default();
        assert!(!log.should_alert_full("m", 40, true, false, 85, true));
        assert!(!log.should_alert_full("m", 70, true, false, 85, true));
        log.forget_charge_start("m");
        assert!(!log.should_alert_full("m", 92, true, false, 85, true));
        assert!(log.should_alert_full("m", 100, true, false, 85, true));
    }

    #[test]
    fn formats_axis_ticks_cleanly() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        let day_end = format_axis_tick(1_700_000_000, BatteryRange::Day, true);
        assert!(day_end.ends_with(" AM") || day_end.ends_with(" PM"));
        assert_eq!(format_axis_tick(1_700_000_000, BatteryRange::Week, true), "Today");
        assert_eq!(format_axis_tick(1_700_000_000, BatteryRange::Month, true), "Today");
        let day_tick = format_axis_tick(1_700_000_000, BatteryRange::Day, false);
        assert!(day_tick.ends_with(" AM") || day_tick.ends_with(" PM"));
        assert_eq!(add_calendar_days(2026, 3, 1, -1), (2026, 2, 28));
        assert_eq!(add_calendar_days(2024, 3, 1, -1), (2024, 2, 29));
        assert_eq!(add_calendar_days(2026, 1, 1, -1), (2025, 12, 31));
        assert_eq!(format_hour_12h(0), "12 AM");
        assert_eq!(format_hour_12h(12), "12 PM");
        assert_eq!(format_hour_12h(18), "6 PM");
        assert_eq!(format_clock_12h(0, 5), "12:05 AM");
        assert_eq!(format_clock_12h(9, 30), "9:30 AM");
        assert_eq!(format_clock_12h(12, 0), "12:00 PM");
        assert_eq!(format_clock_12h(16, 3), "4:03 PM");
    }
}
