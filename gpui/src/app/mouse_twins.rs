use super::*;

const CHECK: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct MouseTwins {
    watching: bool,
    tried: std::collections::HashSet<String>,
    pair: Option<(String, String)>,
}

fn readout(t: &Tile) -> Option<&DeviceReadout> {
    match &t.status {
        TileStatus::Connected(r) if !t.keyboard => Some(r),
        _ => None,
    }
}

fn unit_id(t: &Tile) -> Option<&String> {
    readout(t).and_then(|r| r.unit_id.as_ref())
}

fn same_mouse(a: &Tile, b: &Tile) -> bool {
    if a.key == b.key || a.keyboard || b.keyboard || a.brand != b.brand {
        return false;
    }
    match (readout(a).is_some(), readout(b).is_some()) {
        (true, true) => matches!((unit_id(a), unit_id(b)), (Some(x), Some(y)) if x == y),
        (true, false) => unit_id(a).is_some() && a.default_name == b.default_name,
        (false, true) => unit_id(b).is_some() && a.default_name == b.default_name,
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
            let Ok(probe) = view.update(cx, |v: &mut Self, cx| {
                let present: std::collections::HashSet<String> = v.devices.tiles.iter().map(|t| t.key.clone()).collect();
                v.twins.tried.retain(|k| present.contains(k));
                v.follow_wired_twin(cx);
                let wireless: Vec<String> = v
                    .devices
                    .tiles
                    .iter()
                    .filter(|t| readout(t).is_some())
                    .map(|t| t.brand.clone())
                    .collect();
                let key = v
                    .devices
                    .tiles
                    .iter()
                    .find(|t| {
                        !t.keyboard
                            && matches!(t.status, TileStatus::Idle)
                            && wireless.contains(&t.brand)
                            && !v.twins.tried.contains(&t.key)
                    })
                    .map(|t| t.key.clone())?;
                v.twins.tried.insert(key.clone());
                Some((v.hid_service(), key))
            }) else {
                return;
            };
            let Some((service, key)) = probe else { continue };
            crate::logging::log(&format!("[device] probing {key} for a twin"));
            let device = match service.connect(&key).await {
                Ok(Ok(device)) => device,
                Ok(Err(error)) => {
                    crate::logging::log(&format!("[device] twin probe {key} failed: {error}"));
                    continue;
                }
                Err(_) => continue,
            };
            let _ = view.update(cx, |v: &mut Self, cx| {
                let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
                if !matches!(tile.status, TileStatus::Idle) {
                    return;
                }
                if let Some(name) = device.status.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
                    tile.default_name = name.to_string();
                }
                tile.brand = device.brand.clone();
                tile.status = TileStatus::Connected(DeviceReadout::from_status(
                    &device.status,
                    device.controls.clone(),
                    device.tabs.clone().unwrap_or_default(),
                ));
                crate::logging::log(&format!("[device] checked {key} for a cable twin"));
                v.follow_wired_twin(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn follow_wired_twin(&mut self, cx: &mut Context<Self>) {
        if let Some((wired, wireless)) = self.twins.pair.clone() {
            if !self.devices.tiles.iter().any(|t| t.key == wired) {
                self.twins.pair = None;
                if self.devices.tiles.iter().any(|t| t.key == wireless) {
                    crate::logging::log(&format!("[device] {wired} came off its cable; back to {wireless}"));
                    self.open_device(&wireless, cx);
                }
                return;
            }
        }
        let Some(open) = self.devices.open.clone() else { return };
        let Some(i) = self.devices.tiles.iter().position(|t| t.key == open) else { return };
        if let Some(wired) = self.wired_twin(i) {
            let key = self.devices.tiles[wired].key.clone();
            crate::logging::log(&format!("[device] {open} is on its cable now; showing {key}"));
            self.twins.pair = Some((key.clone(), open));
            self.open_device(&key, cx);
            return;
        }
        if self.twins.pair.is_none() {
            let wired = &self.devices.tiles[i];
            if let Some(twin) = (0..self.devices.tiles.len()).find(|&j| self.wired_twin(j) == Some(i)) {
                self.twins.pair = Some((wired.key.clone(), self.devices.tiles[twin].key.clone()));
            }
        }
    }
}
