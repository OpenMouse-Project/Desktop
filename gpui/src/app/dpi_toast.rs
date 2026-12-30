//! Shows the on-screen card when a mouse changes DPI with its own button.
//! Has its own switch in Settings, which leaves the tile and the plugins alone.

use super::*;

pub(super) const SWITCH_TITLE: &str = "DPI change notifications";
pub(super) const SWITCH_TEXT: &str = "Show the new DPI on screen when you press the DPI button on your mouse. Works with many Logitech and Razer mice.";
const STAGE_TITLE: &str = "DPI stage {n}";
const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
const FOLLOW_AFTER_ERROR: std::time::Duration = std::time::Duration::from_secs(15);
const HAND_STILL: std::time::Duration = std::time::Duration::from_millis(600);

fn card_title(dpi: Option<u32>, stage: Option<u32>) -> Option<String> {
    match (dpi, stage) {
        (Some(dpi), _) => Some(format!("{dpi} DPI")),
        (None, stage) => stage.map(|stage| crate::i18n::tf(STAGE_TITLE, &[("n", &(stage + 1).to_string())])),
    }
}

/// Returns whether the stage editor can follow a known active stage.
fn apply_button_dpi(
    r: &mut DeviceReadout,
    stage: Option<u32>,
    dpi: Option<u32>,
    dpi_y: Option<u32>,
    onboard: Option<&crate::hid::OnboardProfile>,
) -> bool {
    // A scalar notification cannot distinguish two stages with the same X.
    let stage = stage.or_else(|| {
        let x = f64::from(dpi?);
        let mut matches = r.tabs.controls().filter_map(|c| {
            let index = c.id.strip_prefix("perf.stage.x.")?;
            (c.current.as_f64()? == x).then_some(index)
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        first.parse().ok()
    });

    // A device read takes precedence. Use the stage cache only for missing
    // axes, and never replace an independent Y with a scalar X notification.
    let cached = |axis: &str| {
        let index = stage?;
        // Logitech keeps its table in the running profile, outside the generic stage editor.
        if let Some(profile) = onboard {
            return profile.dpi_stages.get(index as usize)?[axis].as_f64().filter(|v| *v > 0.);
        }
        let id = format!("perf.stage.{axis}.{index}");
        r.tabs.controls().find(|c| c.id == id)?.current.as_f64()
    };
    r.dpi = dpi.map(f64::from).or_else(|| cached("x"));
    r.dpi_y = if !r.separate_axes {
        r.dpi
    } else if dpi.is_some() && (onboard.is_some() || r.mode.as_deref() == Some("Onboard")) {
        // The running profile can change outside the app. Only a live pair is safe.
        dpi_y.map(f64::from)
    } else {
        dpi_y.map(f64::from).or_else(|| cached("y")).or(r.dpi_y)
    };

    let Some(active) = r.tabs.controls_mut().find(|c| c.id == "perf.dpiStage") else { return false };
    // Null is the panel's unknown state. Keep any manual selection in that case.
    active.current = serde_json::json!(stage);
    stage.is_some()
}

impl AppView {
    pub(super) fn watch_dpi_changes(&mut self, cx: &mut Context<Self>) {
        let service = self.hid_service();
        cx.spawn(async move |view, cx| loop {
            for change in service.next_dpi_changes().await {
                let shown = view.update(cx, |v: &mut Self, cx| {
                    let Some(card) = v.take_dpi_change(&change) else { return };
                    v.refresh_presence(cx);
                    cx.notify();
                    if let Some((name, title)) = card {
                        let corner = v.settings.overlay_corner;
                        v.overlay = crate::overlay::show_dpi(cx, v.overlay.take(), name, title, corner);
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn follow_open_mouse(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            loop {
                crate::activity::ACTIVITY.wait_until_active().await;
                let Ok(target) = view.update(cx, |v: &mut Self, _| Some((v.mouse_to_follow()?, v.hid_service()))) else { return };
                let mut wait = FOLLOW_EVERY;
                if let Some(((key, round), service)) = target.filter(|_| crate::active_mouse::quiet_for(HAND_STILL)) {
                    if let Ok(Ok(device)) = service.connect_battery(&key).await {
                        let shown = view.update(cx, |v: &mut Self, cx| {
                            if v.mouse_to_follow() == Some((key, round)) && v.show_followed(device) {
                                cx.notify();
                            }
                        });
                        if shown.is_err() {
                            return;
                        }
                    } else {
                        wait = FOLLOW_AFTER_ERROR;
                    }
                }
                executor.timer(wait).await;
            }
        })
        .detach();
    }

    fn mouse_to_follow(&self) -> Option<(String, u64)> {
        let d = &self.devices;
        let free = self.page == Page::Overview
            && d.tab != DeviceTab::Buttons
            && d.writing.is_none()
            && d.queued.is_empty()
            && self.focused_game.is_none()
            && self.profile_overrides.is_empty();
        let tile = d.tiles.iter().find(|t| d.open.as_deref() == Some(t.key.as_str())).filter(|_| free)?;
        let silent = tile.brand == "Attack Shark" && tile.default_name.ends_with("V2 Air") && matches!(tile.status, TileStatus::Connected(_));
        silent.then(|| (tile.key.clone(), d.write_rounds.get(&tile.key).copied().unwrap_or_default()))
    }

    fn show_followed(&mut self, device: crate::hid::ConnectedDevice) -> bool {
        let new = DeviceReadout::from_status(&device.status, None, device.tabs.unwrap_or_default());
        let Some(TileStatus::Connected(r)) = self.devices.tiles.iter_mut().find(|t| t.key == device.key).map(|t| &mut t.status) else { return false };
        if !new.values_verified || new.dpi.is_none() {
            return false;
        }
        let stage = |r: &DeviceReadout| r.tabs.controls().find(|c| c.id == "perf.dpiStage").map(|c| c.current.clone());
        let (before, now) = (stage(r), stage(&new));
        if (r.dpi, r.dpi_y, &before) == (new.dpi, new.dpi_y, &now) {
            return false;
        }
        (r.dpi, r.dpi_y) = (new.dpi, new.dpi_y);
        if let (Some(active), Some(now)) = (r.tabs.controls_mut().find(|c| c.id == "perf.dpiStage"), now) {
            if active.current != now {
                active.current = now;
                self.devices.stage_picked = None;
            }
        }
        true
    }

    fn take_dpi_change(&mut self, change: &crate::hid::DpiChange) -> Option<Option<(String, String)>> {
        let (index, tile) = self.devices.tiles.iter_mut().enumerate().find(|(_, t)| t.key == change.key)?;
        let TileStatus::Connected(r) = &mut tile.status else { return None };
        let onboard = self.devices.onboard.as_ref()
            .filter(|_| self.devices.onboard_key.as_ref() == Some(&change.key) && r.mode.as_deref() == Some("Onboard"))
            .and_then(|list| list.profiles.iter().find(|p| p.is_current && p.crc_valid));
        if apply_button_dpi(r, change.stage, change.dpi, change.dpi_y, onboard) && index == self.devices.selected {
            self.devices.stage_picked = None;
        }
        let title = card_title(change.dpi, change.stage).filter(|_| self.settings.dpi_notifications);
        Some(title.map(|title| (tile.name.clone(), title)))
    }

    pub(super) fn rewatch_dpi(&mut self, candidates: &[crate::hid::Candidate], cx: &mut Context<Self>) {
        for key in self.lost_dpi_watches(candidates) {
            if self.queue_battery_read(&key) {
                continue;
            }
            let service = self.hid_service();
            cx.spawn(async move |view, cx| {
                let Ok(Ok(device)) = service.connect_battery(&key).await else { return };
                let _ = view.update(cx, |v: &mut Self, cx| {
                    if v.host_chosen(&key) {
                        v.reapply_host(&key, Some(&device.status), cx);
                    } else if v.mode_changed(&key, &device.status) {
                        v.read_back(&key, Vec::new(), cx);
                    }
                });
            })
            .detach();
        }
    }

    fn mode_changed(&self, key: &str, status: &serde_json::Value) -> bool {
        let mode = status.get("deviceMode").and_then(|mode| mode.as_str());
        mode.is_some() && self.host_readout(key).is_some_and(|r| r.mode.as_deref() != mode)
    }

    fn lost_dpi_watches(&self, candidates: &[crate::hid::Candidate]) -> Vec<String> {
        let connected = |key: &str| self.devices.tiles.iter().any(|t| t.key == key && matches!(t.status, TileStatus::Connected(_)));
        candidates.iter().filter(|c| c.dpi_lost && connected(&c.info.key)).map(|c| c.info.key.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_button_dpi, card_title, AppView, DeviceReadout, Tile, TileStatus, STAGE_TITLE, SWITCH_TEXT, SWITCH_TITLE};
    use serde_json::json;

    #[test]
    fn the_card_and_its_switch_are_translated_in_every_language() {
        assert_eq!(card_title(Some(800), Some(2)).as_deref(), Some("800 DPI"));
        assert!(card_title(None, Some(2)).unwrap().contains('3'));
        assert_eq!(card_title(None, None), None);
        for (name, table) in crate::i18n::tests::ALL_TABLES {
            for text in [STAGE_TITLE, SWITCH_TITLE, SWITCH_TEXT] {
                let (_, translated) = table.iter().find(|(key, _)| *key == text).unwrap_or_else(|| panic!("{name}: {text}"));
                assert!(*translated != text && translated.contains("DPI"), "{name}: {translated}");
                assert_eq!(translated.contains("{n}"), text.contains("{n}"), "{name}: {translated}");
            }
        }
    }

    #[test]
    fn the_switch_hides_only_the_card() {
        let mut view = AppView::new();
        let mut tile = Tile::test_mouse("a", None);
        tile.status = TileStatus::Connected(mouse(false));
        let name = tile.name.clone();
        view.devices.tiles = vec![tile];
        let mut press = |shown, game, dpi| {
            (view.settings.dpi_notifications, view.settings.overlay_enabled) = (shown, game);
            let change = serde_json::from_value(json!({"key": "a", "dpi": dpi})).unwrap();
            let card = view.take_dpi_change(&change).expect("the tile is there");
            let TileStatus::Connected(r) = &view.devices.tiles[0].status else { panic!() };
            assert_eq!(r.dpi, Some(f64::from(dpi)));
            card
        };
        assert_eq!(press(true, false, 1600), Some((name, "1600 DPI".into())));
        assert_eq!(press(false, true, 3200), None);
        let gone = serde_json::from_value(json!({"key": "b", "dpi": 800})).unwrap();
        assert_eq!(view.take_dpi_change(&gone), None);
    }

    #[test]
    fn only_the_open_v2_air_is_followed() {
        let mut view = AppView::new();
        let named = |key: &str, brand: &str, name: &str| {
            let mut tile = Tile::test_mouse(key, None);
            (tile.brand, tile.default_name) = (brand.into(), name.into());
            tile.status = TileStatus::Connected(mouse(false));
            tile
        };
        view.devices.tiles = vec![named("air", "Attack Shark", "V2 Air"), named("x3", "Attack Shark", "X3"), named("g", "Logitech", "V2 Air")];
        let mut open = |key: Option<&str>| {
            view.devices.open = key.map(str::to_string);
            view.mouse_to_follow()
        };
        assert_eq!(open(None), None);
        assert_eq!(open(Some("x3")), None);
        assert_eq!(open(Some("g")), None);
        assert_eq!(open(Some("air")), Some(("air".to_string(), 0)));
        view.devices.write_rounds.insert("air".into(), 2);
        assert_eq!(view.mouse_to_follow(), Some(("air".to_string(), 2)));
        view.devices.writing = Some("Saving".into());
        assert_eq!(view.mouse_to_follow(), None);
        view.devices.writing = None;
        view.devices.tab = super::DeviceTab::Buttons;
        assert_eq!(view.mouse_to_follow(), None);
        view.devices.tab = super::DeviceTab::Overview;
        view.devices.tiles[0].status = TileStatus::Idle;
        assert_eq!(view.mouse_to_follow(), None);
    }

    #[test]
    fn a_followed_mouse_shows_its_new_stage_but_never_a_guess() {
        let read = |dpi: u32, stage: u32, verified: bool| -> crate::hid::ConnectedDevice {
            serde_json::from_value(json!({
                "key": "air", "brand": "Attack Shark", "driver": "test",
                "status": { "dpi": dpi, "dpiY": dpi, "ui": { "valuesVerified": verified } },
                "tabs": { "performance": [{ "title": "DPI stages", "controls": [{ "id": "perf.dpiStage", "kind": "choice", "label": "Active stage", "current": stage }] }] },
            })).unwrap()
        };
        let mut view = AppView::new();
        let mut tile = Tile::test_mouse("air", None);
        let first = read(800, 0, true);
        tile.status = TileStatus::Connected(DeviceReadout::from_status(&first.status, None, first.tabs.unwrap()));
        view.devices.tiles = vec![tile];
        view.devices.stage_picked = Some(3);
        assert!(!view.show_followed(read(800, 0, true)));
        assert!(!view.show_followed(read(400, 1, false)));
        assert_eq!(view.devices.stage_picked, Some(3));
        assert!(view.show_followed(read(1600, 2, true)));
        assert_eq!(view.devices.stage_picked, None);
        let TileStatus::Connected(r) = &view.devices.tiles[0].status else { panic!() };
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.0), Some(1600.0)));
        assert_eq!(r.tabs.controls().find(|c| c.id == "perf.dpiStage").unwrap().current, json!(2));
    }

    #[test]
    fn only_a_connected_mouse_is_read_again_after_a_replug() {
        let mut view = AppView::new();
        let connected = |key| {
            let mut tile = Tile::test_mouse(key, None);
            tile.status = TileStatus::Connected(mouse(false));
            tile
        };
        let mut idle = Tile::test_mouse("c", None);
        idle.status = TileStatus::Idle;
        view.devices.tiles = vec![connected("a"), connected("b"), idle];
        let listed = |key: &str, lost: Option<bool>| {
            let info = json!({"key": key, "vendorId": 1, "productId": 2, "productString": "", "manufacturerString": ""});
            serde_json::from_value(match lost {
                Some(lost) => json!({"info": info, "brands": [], "dpiLost": lost}),
                None => json!({"info": info, "brands": []}),
            }).unwrap()
        };
        let found = [listed("a", Some(false)), listed("b", Some(true)), listed("c", Some(true)), listed("d", None)];
        assert_eq!(view.lost_dpi_watches(&found), ["b"]);
    }

    #[test]
    fn a_replugged_mouse_with_a_battery_waits_for_the_battery_check() {
        let (tx, mut due) = futures::channel::mpsc::unbounded();
        let mut view = AppView::new();
        view.battery_due = Some(tx);
        let connected = |key, battery| {
            let mut tile = Tile::test_mouse(key, None);
            tile.brand = "Logitech".into();
            tile.status = TileStatus::Connected(DeviceReadout { battery, mode: Some("Host".into()), ..mouse(false) });
            tile
        };
        view.devices.tiles = vec![connected("wireless", Some(80.0)), connected("wired", None)];
        assert!(view.queue_battery_read("wireless"));
        assert!(!view.queue_battery_read("wired"));
        assert_eq!(due.try_recv().ok().as_deref(), Some("wireless"));
        assert!(due.try_recv().is_err());
        assert!(view.mode_changed("wired", &json!({"deviceMode": "Onboard"})));
        assert!(!view.mode_changed("wired", &json!({"deviceMode": "Host"})));
        assert!(!view.mode_changed("wired", &json!({})));
    }

    fn mouse(separate: bool) -> DeviceReadout {
        let tabs = serde_json::from_value(json!({
            "performance": [{"title": "Stages", "controls": [
                {"id": "perf.dpiStage", "kind": "choice", "label": "Active", "current": 0},
                {"id": "perf.stage.x.0", "kind": "number", "label": "X", "current": 800},
                {"id": "perf.stage.x.1", "kind": "number", "label": "X", "current": 1600},
                {"id": "perf.stage.y.1", "kind": "number", "label": "Y", "current": 1700},
                {"id": "perf.stage.x.2", "kind": "number", "label": "X", "current": 800}
            ]}]
        })).unwrap();
        DeviceReadout::from_status(&json!({"dpi": 800, "dpiY": 900, "supportsSeparateDpiAxes": separate}), None, tabs)
    }

    #[test]
    fn stage_only_uses_cached_axes_and_live_x_wins() {
        let mut r = mouse(true);
        assert!(apply_button_dpi(&mut r, Some(1), None, None, None));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), Some(1700.)));
        assert!(apply_button_dpi(&mut r, Some(1), Some(1650), None, None));
        assert_eq!((r.dpi, r.dpi_y), (Some(1650.), Some(1700.)));
    }

    #[test]
    fn duplicate_x_does_not_guess_a_stage_or_overwrite_y() {
        let mut r = mouse(true);
        assert!(!apply_button_dpi(&mut r, None, Some(800), None, None));
        assert!(r.tabs.performance[0].controls[0].current.is_null());
        assert_eq!(r.dpi_y, Some(900.));
        assert!(apply_button_dpi(&mut r, Some(2), Some(800), None, None));
        assert_eq!(r.tabs.performance[0].controls[0].current, json!(2));
        assert_eq!(r.dpi_y, Some(900.));
    }

    #[test]
    fn unique_x_identifies_stage_and_linked_axes_follow_x() {
        let mut r = mouse(false);
        assert!(apply_button_dpi(&mut r, None, Some(1600), None, None));
        assert_eq!(r.tabs.performance[0].controls[0].current, json!(1));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), Some(1600.)));
    }

    #[test]
    fn logitech_stage_uses_running_profile_without_editor_controls() {
        let mut r = mouse(true);
        r.tabs.performance.clear();
        let profile = serde_json::from_value(json!({
            "sector": 1, "enabled": true, "isCurrent": true,
            "dpiStages": [{"x": 400, "y": 450}, {"x": 1000, "y": 1200}]
        })).unwrap();
        apply_button_dpi(&mut r, Some(1), None, None, Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1200.)));
        apply_button_dpi(&mut r, Some(1), Some(1000), Some(1200), Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1200.)));
        // An external profile switch can change Y even when X stays the same.
        apply_button_dpi(&mut r, Some(1), Some(1000), Some(1400), Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1400.)));
        apply_button_dpi(&mut r, Some(1), Some(1600), None, Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), None));
    }
}
