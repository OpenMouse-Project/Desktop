use super::*;
use crate::profiles::GameProfile;
use futures::StreamExt as _;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const GAP: Duration = Duration::from_secs(10);
static ATTEMPTS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HostTry {
    Running(u64),
    Done(Instant),
    Failed(Instant),
}

fn may_try(entry: bool, writing: bool, game: bool, last: Option<HostTry>, now: Instant, event: bool) -> bool {
    entry
        && !writing
        && !game
        && match last {
            None => true,
            Some(HostTry::Running(_)) => false,
            Some(HostTry::Done(at)) => now.saturating_duration_since(at) >= GAP,
            Some(HostTry::Failed(at)) => event && now.saturating_duration_since(at) >= GAP,
        }
}

fn end_try(tries: &mut HashMap<String, HostTry>, key: &str, attempt: HostTry, next: Option<HostTry>) {
    if tries.get(key) != Some(&attempt) {
        return;
    }
    match next {
        Some(next) => tries.insert(key.to_string(), next),
        None => tries.remove(key),
    };
}

fn drifted(base: &GameProfile, status: &Value) -> bool {
    if status.pointer("/ui/settingsReady").and_then(Value::as_bool) == Some(false) {
        return false;
    }
    let num = |k: &str| status.get(k).and_then(Value::as_f64);
    status.get("deviceMode").and_then(Value::as_str) == Some("Onboard")
        || base.dpi.zip(num("dpi")).is_some_and(|(a, b)| (a - b).abs() >= 0.5)
        || (status.get("supportsSeparateDpiAxes").and_then(Value::as_bool) == Some(true)
            && base.dpi_y.or(base.dpi).zip(num("dpiY")).is_some_and(|(a, b)| (a - b).abs() >= 0.5))
        || base.lod.as_deref().zip(status.get("liftOffDistance").and_then(Value::as_str)).is_some_and(|(a, b)| a != b)
}

fn host_key(key: &str, unit: Option<&str>) -> String {
    unit.map_or_else(|| key.to_string(), |unit| format!("{key}/{unit}"))
}

fn remember(p: &mut GameProfile, action: &str, applied: &Value, zones: usize, first: Option<&str>) -> bool {
    let zone = applied.get("zone").and_then(Value::as_str);
    match action {
        "mode" => {}
        "dpi" => {
            let Some(x) = applied.as_f64().or_else(|| applied.get("x").and_then(Value::as_f64)) else { return false };
            p.dpi = Some(x);
            p.dpi_y = applied.get("y").and_then(Value::as_f64);
        }
        "pollingRate" => {
            let Some(hz) = applied.as_f64() else { return false };
            p.polling = Some(hz.round() as u32);
        }
        "liftOff" => {
            let Some(lod) = applied.as_str() else { return false };
            p.lod = Some(lod.to_string());
        }
        "control:x.lg.hostHop" => {
            p.controls.insert("x.lg.hostHop".into(), applied.clone());
        }
        "lighting" if zones <= 1 || zone == Some(super::controls::ALL_ZONES) || (zone.is_some() && zone == first) => {
            let light: serde_json::Map<String, Value> = ["zone", "mode", "color", "color2", "speed"]
                .into_iter()
                .filter_map(|f| applied.get(f).filter(|v| !v.is_null()).map(|v| (f.to_string(), v.clone())))
                .collect();
            p.lighting = Some(Value::Object(light));
        }
        "lighting" => return p.lighting.take().is_some(),
        _ => return false,
    }
    true
}

pub(super) fn watch_link(key: &str, status: &Value) {
    let index = |k: &str| status.get(k).and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok());
    let battery = |k: &str| status.get("batteryFeature")?.get(k)?.as_u64();
    let battery = battery("id").and_then(|id| u16::try_from(id).ok()).zip(battery("index").and_then(|n| u8::try_from(n).ok()));
    if let (Some(slot), Some(feature)) = (index("hidppIndex"), index("wirelessStatusIndex")) {
        crate::logitech_wake::watch(key, slot, feature, battery);
    }
}

impl AppView {
    pub(super) fn host_readout(&self, key: &str) -> Option<&DeviceReadout> {
        let tile = self.devices.tiles.iter().find(|t| t.key == key && t.brand == "Logitech" && !t.keyboard)?;
        match &tile.status {
            TileStatus::Connected(r) => Some(r),
            _ => None,
        }
    }

    pub(super) fn host_chosen(&self, key: &str) -> bool {
        let chosen = crate::profiles::host_settings();
        match self.host_readout(key) {
            Some(r) => chosen.contains_key(&host_key(key, r.unit_id.as_deref())),
            None => chosen.keys().any(|entry| entry.split('/').next() == Some(key)),
        }
    }

    pub(super) fn mouse_is_back(&mut self, key: &str, cx: &mut Context<Self>) {
        crate::macro_runner::global(&self.hid_service()).woke(key);
        self.mode_checked.remove(key);
        let owed = crate::macro_runner::HostMarks::load().get(key);
        let Some(mode) = owed.filter(|_| !self.lent_to_game.contains_key(key) && !self.host_chosen(key)) else { return };
        self.show_handed_back(key, mode, cx);
    }

    pub(super) fn show_handed_back(&mut self, key: &str, mode: String, cx: &mut Context<Self>) {
        if let Some(TileStatus::Connected(r)) = self.devices.tiles.iter_mut().find(|t| t.key == key).map(|t| &mut t.status) {
            r.mode = Some(mode);
        }
        self.devices.sync_after_read.insert(key.to_string());
        self.read_back(key, Vec::new(), cx);
    }

    pub(super) fn plays_host_macros(&self, key: &str) -> bool {
        let hosts = [key.to_string()].into();
        let plays = || self.app_macros(&hosts, &Default::default()).all.get(key).is_some_and(|m| m.keys().any(|c| crate::macro_runner::HOST_BUTTONS.contains(c)));
        self.host_chosen(key) && plays()
    }

    pub(super) fn game_owns(&self, key: &str) -> bool {
        self.profile_overrides.iter().any(|o| o.device == key) || self.profile_inflight.iter().any(|(_, d)| d == key)
    }

    pub(super) fn remember_host(&mut self, key: &str, action: &str, applied: &Value) {
        let Some(r) = self.host_readout(key) else { return };
        let entry = host_key(key, r.unit_id.as_deref());
        if r.mode.as_deref() != Some("Host") {
            if action == "mode" && crate::profiles::host_settings().contains_key(&entry) {
                crate::profiles::set_host_setting(&entry, None);
                self.host_tries.remove(key);
            }
            return;
        }
        let zones = r.tabs.lighting_zones.len().max(usize::from(r.tabs.lighting.is_some()));
        let first = r.tabs.lighting.as_ref().and_then(|l| l.zone.clone());
        let applied = if action == "dpi" && r.separate_axes { serde_json::json!({ "x": r.dpi, "y": r.dpi_y }) } else { applied.clone() };
        if action != "mode" && (self.game_owns(key) || crate::macro_runner::HostMarks::load().get(key).is_some()) {
            return;
        }
        let mut p = crate::profiles::host_settings().remove(&entry).unwrap_or_default();
        if remember(&mut p, action, &applied, zones, first.as_deref()) {
            crate::profiles::set_host_setting(&entry, Some(p));
            self.host_tries.remove(key);
        }
    }

    pub(super) fn host_lighting(&self, key: &str) -> Option<Value> {
        let r = self.host_readout(key)?;
        crate::profiles::host_settings().remove(&host_key(key, r.unit_id.as_deref()))?.lighting.filter(crate::profiles::has_light_mode)
    }

    fn host_base(&self, key: &str, last: Option<HostTry>, event: bool) -> Option<GameProfile> {
        let r = self.host_readout(key)?;
        let base = crate::profiles::host_settings().remove(&host_key(key, r.unit_id.as_deref()));
        let game = self.game_owns(key) || crate::profiles::restores().contains_key(key);
        if may_try(base.is_some(), self.devices.writing.is_some(), game, last, Instant::now(), event) {
            base
        } else {
            None
        }
    }

    pub(super) fn reapply_host(&mut self, key: &str, fresh: Option<&Value>, cx: &mut Context<Self>) {
        if let Some(status) = fresh {
            watch_link(key, status);
        }
        let event = fresh.is_none();
        let always = event && self.plays_host_macros(key);
        let Some(base) = self.host_base(key, self.host_tries.get(key).copied(), event) else { return };
        if fresh.is_some_and(|status| !drifted(&base, status)) {
            return;
        }
        let attempt = HostTry::Running(ATTEMPTS.fetch_add(1, Ordering::Relaxed));
        self.host_tries.insert(key.to_string(), attempt);
        let service = self.hid_service();
        let key = key.to_string();
        let fresh = fresh.cloned();
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let settle = async || {
                let started = Instant::now();
                while started.elapsed() < Duration::from_millis(2500) && !crate::active_mouse::quiet_for(Duration::from_millis(600)) {
                    executor.timer(Duration::from_millis(100)).await;
                }
            };
            let status = match fresh {
                Some(status) => Some(status),
                None => {
                    let mut status = None;
                    for wait in [1, 5, 10, 20] {
                        executor.timer(Duration::from_secs(wait)).await;
                        settle().await;
                        status = service.connect_battery(&key).await.ok().and_then(Result::ok).map(|d| d.status);
                        if status.is_some() || !always {
                            break;
                        }
                    }
                    status
                }
            };
            let Some(status) = status.filter(|s| always || drifted(&base, s)) else {
                let _ = view.update(cx, |v: &mut Self, _| end_try(&mut v.host_tries, &key, attempt, None));
                return;
            };
            let show = |k: &str| status.get(k).map_or("?".to_string(), |v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
            crate::logging::log(&format!(
                "[logitech] {key} host settings drifted (mode {}, {} DPI, {} Hz, lift-off {}), reapplying",
                show("deviceMode"),
                show("dpi"),
                show("pollingRateHz"),
                show("liftOffDistance"),
            ));
            settle().await;
            let still = view.update(cx, |v: &mut Self, cx| {
                let ok = v.host_tries.get(&key) == Some(&attempt) && v.host_base(&key, None, event).as_ref() == Some(&base);
                if ok {
                    v.devices.writing = Some("host".into());
                    cx.notify();
                }
                ok
            });
            if !matches!(still, Ok(true)) {
                crate::logging::log(&format!("[logitech] {key} host reapply skipped"));
                let _ = view.update(cx, |v: &mut Self, _| end_try(&mut v.host_tries, &key, attempt, None));
                return;
            }
            let mut profile = base.to_js();
            profile["hostMode"] = Value::Bool(true);
            if status.get("pollingRateHz").and_then(Value::as_f64) == base.polling.map(f64::from) {
                if let Some(fields) = profile.as_object_mut() {
                    fields.remove("pollingRateHz");
                }
            }
            let result = service.apply_profile(&key, profile).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.devices.writing.as_deref() == Some("host") {
                    v.devices.writing = None;
                }
                let ok = match &result {
                    Ok(Ok(applied)) => {
                        if let Some(Tile { status: TileStatus::Connected(r), .. }) = v.devices.tiles.iter_mut().find(|t| t.key == key) {
                            r.mode = Some("Host".to_string());
                        }
                        for (field, action) in [("dpi", "dpi"), ("pollingRateHz", "pollingRate"), ("liftOffDistance", "liftOff")] {
                            if let Some(value) = applied.get(field) {
                                v.patch_readout(&key, action, value, cx);
                            }
                        }
                        if let Some(y) = base.dpi_y.filter(|_| applied.get("dpi").is_some()) {
                            v.patch_dpi_y(&key, y);
                        }
                        !drifted(&base, applied)
                    }
                    _ => false,
                };
                crate::logging::log(&format!("[logitech] {key} host settings {}", if ok { "reapplied" } else { "reapply failed" }));
                end_try(&mut v.host_tries, &key, attempt, Some(if ok { HostTry::Done(Instant::now()) } else { HostTry::Failed(Instant::now()) }));
                if matches!(&result, Ok(Err(error)) if !super::device_io::is_transport_failure(error)) {
                    v.read_back(&key, Vec::new(), cx);
                }
                v.next_write(cx);
                v.refresh_presence(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn watch_wakes(&mut self, cx: &mut Context<Self>) {
        let mut wakes = crate::logitech_wake::subscribe();
        cx.spawn(async move |view, cx| {
            while let Some(key) = wakes.next().await {
                let woke = view.update(cx, |v: &mut Self, cx| {
                    v.hid_service().takeover_woke(&key);
                    v.reapply_host(&key, None, cx);
                    v.mouse_is_back(&key, cx);
                    v.sync_running_profiles(cx);
                });
                if woke.is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{drifted, end_try, host_key, may_try, remember, GameProfile, HostTry};
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn base() -> GameProfile {
        GameProfile { dpi: Some(1600.0), polling: Some(2000), lod: Some("Low".into()), ..Default::default() }
    }

    #[test]
    fn drift_is_onboard_mode_or_a_changed_value() {
        let host = json!({ "deviceMode": "Host", "dpi": 1600, "pollingRateHz": 2000, "liftOffDistance": "Low" });
        assert!(!drifted(&base(), &host));
        assert!(drifted(&base(), &json!({ "deviceMode": "Onboard", "dpi": 1600 })));
        assert!(drifted(&base(), &json!({ "deviceMode": "Host", "dpi": 1650 })));
        assert!(!drifted(&base(), &json!({ "deviceMode": "Host", "pollingRateHz": 1000 })));
        assert!(drifted(&base(), &json!({ "deviceMode": "Host", "liftOffDistance": "Medium" })));
        assert!(!drifted(&base(), &json!({ "deviceMode": "Host" })));
        assert!(!drifted(&base(), &json!({ "deviceMode": "Onboard", "dpi": 800, "ui": { "settingsReady": false } })));
        assert!(!drifted(&base(), &json!({ "dpi": 1600, "pollingRateHz": 2000 })));
        assert!(drifted(&base(), &json!({ "dpi": 800 })));
    }

    #[test]
    fn a_changed_y_axis_drifts_only_on_a_mouse_that_reports_it() {
        let split = GameProfile { dpi: Some(800.0), dpi_y: Some(400.0), ..Default::default() };
        let axes = |x: u32, y: u32| json!({ "deviceMode": "Host", "dpi": x, "dpiY": y, "supportsSeparateDpiAxes": true });
        assert!(drifted(&split, &axes(800, 800)));
        assert!(!drifted(&split, &axes(800, 400)));
        assert!(!drifted(&split, &json!({ "deviceMode": "Host", "dpi": 800, "dpiY": 0 })));
        assert!(drifted(&base(), &axes(1600, 800)));
        assert!(!drifted(&base(), &axes(1600, 1600)));
    }

    #[test]
    fn each_mouse_on_a_shared_receiver_keeps_its_own_entry() {
        assert_eq!(host_key("046d:c539", Some("1a2b3c4d")), "046d:c539/1a2b3c4d");
        assert_ne!(host_key("046d:c539", Some("1a2b3c4d")), host_key("046d:c539", Some("5e6f7a8b")));
        assert_eq!(host_key("046d:c539", None), "046d:c539");
    }

    #[test]
    fn remembers_only_host_mode_values() {
        let mut p = GameProfile::default();
        assert!(remember(&mut p, "dpi", &json!(800), 1, None));
        assert_eq!((p.dpi, p.dpi_y), (Some(800.0), None));
        assert!(remember(&mut p, "dpi", &json!({ "x": 800, "y": 400 }), 1, None));
        assert_eq!((p.dpi, p.dpi_y), (Some(800.0), Some(400.0)));
        assert!(remember(&mut p, "pollingRate", &json!(4000), 1, None));
        assert!(remember(&mut p, "liftOff", &json!("High"), 1, None));
        assert!(remember(&mut p, "control:x.lg.hostHop", &json!(30), 1, None));
        assert_eq!((p.polling, p.lod.as_deref(), &p.controls["x.lg.hostHop"]), (Some(4000), Some("High"), &json!(30)));
        assert!(!remember(&mut p, "surface", &json!("Mat"), 1, None));
        assert!(!remember(&mut p, "control:x.lg.name", &json!("x"), 1, None));
        assert!(p.surface.is_none() && p.controls.len() == 1);
        let light = json!({ "zone": "logo", "mode": "static", "color": "#ff0000", "color2": null, "modes": ["static"] });
        assert!(remember(&mut p, "lighting", &light, 1, None));
        assert_eq!(p.lighting, Some(json!({ "zone": "logo", "mode": "static", "color": "#ff0000" })));
        assert!(remember(&mut p, "lighting", &json!({ "zone": "*", "mode": "off" }), 3, None));
        assert_eq!(p.lighting, Some(json!({ "zone": "*", "mode": "off" })));
        assert!(remember(&mut p, "lighting", &light, 2, None));
        assert_eq!(p.lighting, None);
        let profile_light = json!({ "mode": "static", "color": "#0000ff" });
        assert!(remember(&mut p, "lighting", &json!({ "zone": "*", "mode": "off" }), 2, None));
        assert!(remember(&mut p, "lighting", &profile_light, 2, None));
        assert_eq!(p.lighting, None);
        assert!(!remember(&mut p, "lighting", &profile_light, 2, None));
        assert_eq!(p.lighting, None);
        assert!(remember(&mut p, "lighting", &profile_light, 1, None));
        assert_eq!(p.lighting, Some(profile_light));
    }

    #[test]
    fn the_first_of_several_zones_is_remembered_until_another_zone_is_changed() {
        let mut p = GameProfile::default();
        let combined = json!({ "zone": "Combined", "mode": "Static", "color": "#0000ff" });
        assert!(remember(&mut p, "lighting", &combined, 9, Some("Combined")));
        assert_eq!(p.lighting, Some(combined));
        assert!(remember(&mut p, "lighting", &json!({ "zone": "LED 1", "mode": "Static", "color": "#ff0000" }), 9, Some("Combined")));
        assert_eq!(p.lighting, None);
        assert!(!remember(&mut p, "lighting", &json!({ "mode": "Static" }), 9, None));
    }

    #[test]
    fn every_guard_blocks_and_a_failure_waits_for_a_link_event() {
        let now = Instant::now();
        let old = now - Duration::from_secs(11);
        let recent = now - Duration::from_secs(5);
        assert!(may_try(true, false, false, None, now, false));
        assert!(!may_try(false, false, false, None, now, true));
        assert!(!may_try(true, true, false, None, now, true));
        assert!(!may_try(true, false, true, None, now, true));
        assert!(!may_try(true, false, false, Some(HostTry::Running(0)), now, true));
        assert!(!may_try(true, false, false, Some(HostTry::Done(recent)), now, true));
        assert!(may_try(true, false, false, Some(HostTry::Done(old)), now, false));
        assert!(!may_try(true, false, false, Some(HostTry::Failed(recent)), now, true));
        assert!(!may_try(true, false, false, Some(HostTry::Failed(old)), now, false));
        assert!(may_try(true, false, false, Some(HostTry::Failed(old)), now, true));
    }

    #[test]
    fn only_the_attempt_that_owns_the_key_moves_its_state() {
        let (old, new) = (HostTry::Running(1), HostTry::Running(2));
        let done = HostTry::Done(Instant::now());
        let mut tries = std::collections::HashMap::from([("k".to_string(), new)]);
        end_try(&mut tries, "k", old, Some(HostTry::Failed(Instant::now())));
        end_try(&mut tries, "k", old, None);
        assert_eq!(tries.get("k"), Some(&new));
        end_try(&mut tries, "k", new, Some(done));
        assert_eq!(tries.get("k"), Some(&done));
        end_try(&mut tries, "k", new, None);
        assert_eq!(tries.get("k"), Some(&done));
        tries.clear();
        end_try(&mut tries, "k", new, Some(done));
        assert!(tries.is_empty());
    }
}
