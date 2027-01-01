use super::*;

const CHECK: Duration = Duration::from_millis(500);
const MAX_PROBE_RETRIES: u32 = 3;
const RETRY_BASE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct MouseTwins {
    watching: bool,
    probing: std::collections::HashSet<String>,
    failed: std::collections::HashMap<String, (u32, std::time::Instant)>,
    pair: Option<(String, String)>,
}

impl MouseTwins {
    fn exhausted(&self, key: &str) -> bool {
        self.failed.get(key).is_some_and(|(attempts, _)| *attempts >= MAX_PROBE_RETRIES)
    }

    pub(super) fn clear_pair_unless(&mut self, key: &str) {
        if self.pair.as_ref().is_some_and(|(wired, _)| wired != key) {
            self.pair = None;
        }
    }
}

fn readout(t: &Tile) -> Option<&DeviceReadout> {
    match &t.status {
        TileStatus::Connected(r) if !t.keyboard => Some(r),
        _ => None,
    }
}

pub(super) fn unit_id(t: &Tile) -> Option<&String> {
    readout(t).and_then(|r| r.unit_id.as_ref())
}

/// Razer lists one mouse under two product IDs: on its cable as
/// "... (Wired)", on the dongle as the plain model name. Twin matching must
/// ignore that suffix or both tiles stay on screen at once.
fn twin_stem(name: &str) -> &str {
    let name = name.trim();
    for suffix in [" (Wired)", " (Wireless)"] {
        if let Some(stem) = name.strip_suffix(suffix) {
            return stem.trim();
        }
    }
    name
}

fn same_mouse(a: &Tile, b: &Tile) -> bool {
    if a.key == b.key || a.keyboard || b.keyboard || a.brand != b.brand {
        return false;
    }
    match (readout(a).is_some(), readout(b).is_some()) {
        (true, true) => matches!((unit_id(a), unit_id(b)), (Some(x), Some(y)) if x == y),
        (true, false) => unit_id(a).is_some() && twin_stem(&a.default_name) == twin_stem(&b.default_name),
        (false, true) => unit_id(b).is_some() && twin_stem(&a.default_name) == twin_stem(&b.default_name),
        (false, false) => false,
    }
}

impl AppView {
    pub(super) fn hidden_twin(&self, i: usize) -> bool {
        if self.wired_twin(i).is_some() {
            return true;
        }
        let tiles = &self.devices.tiles;
        let Some(tile) = tiles.get(i) else { return false };
        if self.twins.exhausted(&tile.key) {
            return false;
        }
        matches!(tile.status, TileStatus::Idle | TileStatus::Connecting)
            && self.devices.open.as_deref() != Some(tile.key.as_str())
            && tiles.iter().any(|t| readout(t).is_some() && same_mouse(tile, t))
    }

    pub(super) fn wired_twin(&self, i: usize) -> Option<usize> {
        let tiles = &self.devices.tiles;
        let tile = tiles.get(i)?;
        if tile.keyboard || readout(tile).is_some_and(|r| r.connection.as_deref() == Some("Wired")) {
            return None;
        }
        tiles.iter().position(|t| same_mouse(tile, t) && readout(t).and_then(|r| r.connection.as_deref()) == Some("Wired"))
    }

    pub(super) fn watch_twins(&mut self, cx: &mut Context<Self>) {
        if self.twins.watching {
            return;
        }
        self.twins.watching = true;
        cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(CHECK).await;
            let Ok(()) = view.update(cx, |v: &mut Self, cx| {
                let present: std::collections::HashSet<String> = v.devices.tiles.iter().map(|t| t.key.clone()).collect();
                v.twins.failed.retain(|k, _| present.contains(k));
                v.follow_wired_twin(cx);
                let connected_brands: Vec<String> = v
                    .devices
                    .tiles
                    .iter()
                    .filter(|t| readout(t).is_some())
                    .map(|t| t.brand.clone())
                    .collect();
                let now = std::time::Instant::now();
                let to_probe: Vec<String> = v
                    .devices
                    .tiles
                    .iter()
                    .filter(|t| {
                        !t.keyboard
                            && matches!(t.status, TileStatus::Idle)
                            && connected_brands.contains(&t.brand)
                            && !v.twins.probing.contains(&t.key)
                            && v.twins
                                .failed
                                .get(&t.key)
                                .is_none_or(|(attempts, next)| *attempts < MAX_PROBE_RETRIES && now >= *next)
                    })
                    .map(|t| t.key.clone())
                    .collect();
                for key in to_probe {
                    v.probe_twin(key, cx);
                }
            }) else {
                return;
            };
        })
        .detach();
    }

    fn probe_twin(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
        if !matches!(tile.status, TileStatus::Idle) {
            return;
        }
        tile.status = TileStatus::Connecting;
        self.twins.probing.insert(key.clone());
        let service = self.hid_service();
        service.set_prefs(self.settings.link_left_right);
        cx.notify();
        cx.spawn(async move |view, cx| {
            crate::logging::log(&format!("[device] probing {key} for a twin"));
            let result = service.connect(&key).await;
            let mut new_name = None;
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.twins.probing.remove(&key);
                let custom_name = v.settings.device_overrides.get(&key).and_then(|o| o.name.clone());
                let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
                match result {
                    Ok(Ok(device)) => {
                        v.twins.failed.remove(&key);
                        if let Some(name) = super::reconnect::changed_name(&device.status, &tile.default_name) {
                            tile.default_name = name.to_string();
                            tile.name = custom_name.unwrap_or_else(|| name.to_string());
                            new_name = Some(tile.default_name.clone());
                        }
                        tile.brand = device.brand.clone();
                        tile.display_brand = device
                            .display_brand
                            .clone()
                            .filter(|b| !b.is_empty())
                            .unwrap_or_else(|| device.brand.clone());
                        tile.status = TileStatus::Connected(DeviceReadout::from_status(
                            &device.status,
                            device.controls.clone(),
                            device.tabs.clone().unwrap_or_default(),
                        ));
                        crate::logging::log(&format!("[device] checked {key} for a cable twin"));
                        host_reapply::watch_link(&key, &device.status);
                        v.remember_name(&key);
                        v.sample_battery(&key, false);
                        v.sync_running_profiles(cx);
                        v.refresh_presence(cx);
                        v.follow_wired_twin(cx);
                        cx.notify();
                    }
                    Ok(Err(error)) => {
                        crate::logging::log(&format!("[device] twin probe {key} failed: {error}"));
                        let attempts = v.twins.failed.get(&key).map_or(0, |(n, _)| *n) + 1;
                        let backoff = RETRY_BASE * (1u32 << (attempts - 1).min(4));
                        v.twins.failed.insert(key.clone(), (attempts, std::time::Instant::now() + backoff));
                        if matches!(tile.status, TileStatus::Connecting) {
                            if v.devices.open.as_deref() == Some(key.as_str()) {
                                tile.status = TileStatus::Failed(error);
                            } else {
                                tile.status = TileStatus::Idle;
                            }
                        }
                        cx.notify();
                    }
                    Err(_) => {
                        let attempts = v.twins.failed.get(&key).map_or(0, |(n, _)| *n) + 1;
                        let backoff = RETRY_BASE * (1u32 << (attempts - 1).min(4));
                        v.twins.failed.insert(key.clone(), (attempts, std::time::Instant::now() + backoff));
                        if matches!(tile.status, TileStatus::Connecting) {
                            if v.devices.open.as_deref() == Some(key.as_str()) {
                                tile.status = TileStatus::Failed("device runtime stopped".into());
                            } else {
                                tile.status = TileStatus::Idle;
                            }
                        }
                        cx.notify();
                    }
                }
            });
            if let Some(name) = new_name {
                Self::load_art(&service, &key, &name, &view, cx).await;
            }
        })
        .detach();
    }

    pub(super) fn follow_wired_twin(&mut self, cx: &mut Context<Self>) -> Option<String> {
        if let Some((wired, wireless)) = self.twins.pair.clone() {
            if self.devices.open.as_deref() != Some(wired.as_str()) {
                self.twins.pair = None;
            } else if !self.devices.tiles.iter().any(|t| t.key == wired) {
                self.twins.pair = None;
                if self.devices.tiles.iter().any(|t| t.key == wireless) {
                    crate::logging::log(&format!("[device] {wired} came off its cable; back to {wireless}"));
                    if self.handoff_device(&wired, &wireless, true, cx) {
                        return Some(wireless);
                    }
                }
                return None;
            }
        }
        let open = self.devices.open.clone()?;
        let i = self.devices.tiles.iter().position(|t| t.key == open)?;
        if let Some(wired) = self.wired_twin(i) {
            let key = self.devices.tiles[wired].key.clone();
            crate::logging::log(&format!("[device] {open} is on its cable now; showing {key}"));
            self.twins.pair = Some((key.clone(), open.clone()));
            self.handoff_device(&open, &key, false, cx);
            return None;
        }
        if self.twins.pair.is_none() {
            let wired = &self.devices.tiles[i];
            if let Some(twin) = (0..self.devices.tiles.len()).find(|&j| self.wired_twin(j) == Some(i)) {
                self.twins.pair = Some((wired.key.clone(), self.devices.tiles[twin].key.clone()));
            }
        }
        None
    }

    fn handoff_device(&mut self, from: &str, to: &str, refresh: bool, cx: &mut Context<Self>) -> bool {
        let staged = self.devices.staged.clone();
        let unlinked_axes = self.devices.unlinked_axes;
        let mut queued = std::mem::take(&mut self.devices.queued);
        for edit in &mut queued {
            edit.rekey(from, to);
        }
        self.open_device(to, cx);
        self.devices.staged = staged;
        self.devices.unlinked_axes = unlinked_axes;
        self.devices.queued = queued;
        self.rekey_light_writing(from, to);
        let refreshed = refresh
            && self
                .devices
                .tiles
                .iter()
                .any(|t| t.key == to && matches!(t.status, TileStatus::Connected(_)));
        if refreshed {
            self.connect_tile(to, true, cx);
        }
        self.next_write(cx);
        refreshed
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DeviceReadout, Tile, TileStatus};
    use super::{same_mouse, twin_stem};

    fn mouse_tile(key: &str, name: &str) -> Tile {
        let mut tile = Tile::test_mouse(key, None);
        tile.brand = "Razer".into();
        tile.default_name = name.into();
        tile
    }

    #[test]
    fn twin_stem_strips_the_connection_suffix() {
        assert_eq!(twin_stem("Razer Viper Ultimate (Wired)"), "Razer Viper Ultimate");
        assert_eq!(twin_stem("Razer Viper Ultimate (Wireless)"), "Razer Viper Ultimate");
        assert_eq!(twin_stem("Razer Viper Ultimate"), "Razer Viper Ultimate");
        // A parenthetical that is not a connection marker stays part of the name.
        assert_eq!(twin_stem("DeathAdder V3 Pro (SE)"), "DeathAdder V3 Pro (SE)");
    }

    #[test]
    fn the_two_ids_of_one_viper_ultimate_are_twins() {
        // 1532:007a and 1532:007b are the same mouse: the cable enumerates it
        // as "(Wired)", the dongle as the plain model name. The connected tile
        // carries the serial; the idle one must still match on the stem.
        let mut wired = mouse_tile("1532:007a", "Razer Viper Ultimate (Wired)");
        wired.status = TileStatus::Connected(DeviceReadout::from_status(
            &serde_json::json!({ "unitId": "SERIAL-REDACTED", "connectionType": "Wired" }),
            None,
            Default::default(),
        ));
        let mut wireless = mouse_tile("1532:007b", "Razer Viper Ultimate");
        wireless.status = TileStatus::Idle;
        assert!(same_mouse(&wired, &wireless));

        // A different mouse of the same brand is not a twin.
        let other = mouse_tile("1532:00c1", "Razer Viper V3 Pro");
        assert!(!same_mouse(&wired, &other));
    }
}
