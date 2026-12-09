//! A device whose driver announces its own changes (a DPI-button press, a
//! pairing change) is followed while its page is open: the readout updates as
//! the mouse reports, with no reconnect.

use super::*;

/// How often to ask between answers; each ask waits briefly for a change itself.
const PAUSE: Duration = Duration::from_millis(250);

impl AppView {
    /// The open device to follow right now, if any.
    fn live_status_wanted(&self) -> Option<String> {
        // Button travel holds the device open on its own tabs.
        if self.page != Page::Overview
            || matches!(self.devices.tab, DeviceTab::Buttons | DeviceTab::Advanced)
            || self.devices.writing.is_some()
            || !crate::activity::ACTIVITY.is_active()
        {
            return None;
        }
        let open = self.devices.open.as_ref()?;
        let tile = self.devices.tiles.get(self.devices.selected).filter(|t| &t.key == open)?;
        let TileStatus::Connected(r) = &tile.status else { return None };
        r.live_status.then(|| tile.key.clone())
    }

    /// Starts following when the device's page comes into view; the loop ends
    /// itself when it leaves.
    pub(super) fn ensure_live_status(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.live_status_wanted() else { return };
        if self.live_status.is_some() {
            return;
        }
        self.live_status = Some(key.clone());
        let service = self.hid_service();
        cx.spawn(async move |view, cx| loop {
            if !matches!(view.update(cx, |v: &mut Self, _| v.live_status_wanted().as_ref() == Some(&key)), Ok(true)) {
                service.stop_live_status();
                let _ = view.update(cx, |v: &mut Self, _| v.live_status = None);
                return;
            }
            match service.live_status(&key).await {
                Ok(Ok(Some(device))) => {
                    let _ = view.update(cx, |v: &mut Self, cx| {
                        let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
                        if matches!(tile.status, TileStatus::Connected(_)) {
                            let tabs = device.tabs.clone().unwrap_or_default();
                            tile.status = TileStatus::Connected(DeviceReadout::from_status(&device.status, device.controls.clone(), tabs));
                            cx.notify();
                        }
                    });
                }
                Ok(Ok(None)) => {}
                // Something else may have the device for a moment; try again shortly.
                Ok(Err(_)) => cx.background_executor().timer(Duration::from_secs(1)).await,
                Err(_) => return,
            }
            cx.background_executor().timer(PAUSE).await;
        })
        .detach();
    }

    /// Puts each Bluetooth-only battery level (see `ble_battery`) on its tile as
    /// it arrives or changes, page open or not, and logs it in the battery history.
    pub(super) fn refresh_bluetooth_batteries(&mut self, cx: &mut Context<Self>) {
        let mut changed = Vec::new();
        for tile in &mut self.devices.tiles {
            let TileStatus::Connected(r) = &mut tile.status else { continue };
            let level = r.bluetooth_battery.as_deref().and_then(crate::ble_battery::level);
            if level.is_some() && level != r.battery {
                r.battery = level;
                changed.push(tile.key.clone());
            }
        }
        for key in &changed {
            self.sample_battery(key);
        }
        if !changed.is_empty() {
            cx.notify();
        }
    }
}
