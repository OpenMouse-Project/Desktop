//! Scanning, connecting to and writing to devices.

use super::*;
use futures::StreamExt as _;

// The JS connection error keeps the original non-mouse rejection and adds this
// marker when a newly identified keyboard needs to be listed.
const KEYBOARD_RESCAN: &str = "Keyboard discovered; rescan needed.";

impl AppView {
    pub(super) fn hid_service(&mut self) -> crate::hid::HidService {
        let hid = self.hid.get_or_insert_with(crate::hid::HidService::start).clone();
        crate::macro_runner::global(&hid);
        crate::macro_runner::triggers::global();
        hid
    }

    /// The rescue shortcut (`crate::rescue_hotkey`): gives the selected mouse's
    /// left button its click back, in the running onboard profile or in an
    /// MX-style remap. With a keyboard or nothing selected, the first connected
    /// mouse that has one is used. Goes through the ordinary write queue, so it
    /// lands after a write in flight and replaces a waiting edit of the same
    /// button, and the mouse is read back after.
    pub fn restore_left_click(&mut self, cx: &mut Context<Self>) {
        let writes_for = |tile: &Tile| {
            let mut writes = Vec::new();
            if let TileStatus::Connected(r) = &tile.status {
                if r.onboard_profiles_writable && r.mode.as_deref() == Some("Onboard") {
                    writes.push(("logi.button.primary.0", serde_json::json!("Left click")));
                }
                if r.tabs.controls().any(|c| c.id == "logi.remap.80") {
                    writes.push(("logi.remap.80", serde_json::json!(80)));
                }
            }
            writes
        };
        let target = self
            .devices
            .tiles
            .get(self.devices.selected)
            .filter(|t| !writes_for(t).is_empty())
            .or_else(|| self.devices.tiles.iter().find(|t| !writes_for(t).is_empty()));
        let Some(tile) = target else {
            self.show_toast("No connected mouse has a left button to restore.", false, cx);
            return;
        };
        let key = tile.key.clone();
        for (id, value) in writes_for(tile) {
            self.queue(Queued::Control { key: key.clone(), id: id.to_string(), value, rescue: true });
        }
        self.next_write(cx);
    }

    /// Lists supported devices, loads their artwork, and connects the first.
    /// Everything blocking runs on `crate::hid`'s threads or the background
    /// executor.
    pub(super) fn scan_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices.scanning {
            self.devices.rescan = true;
            return;
        }
        self.devices.scanning = true;
        self.devices.error = None;
        cx.notify();
        let service = self.hid_service();
        let udev_generation = self.udev_generation;
        cx.spawn(async move |view, cx| {
            let (blocked, outdated) = cx
                .background_executor()
                .spawn(async {
                    (
                        crate::hid_access::blocked_devices(),
                        crate::hid_access::rule_needs_update(),
                    )
                })
                .await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.udev_generation != udev_generation {
                    return;
                }
                let newly_blocked =
                    !blocked.is_empty() && blocked.iter().any(|b| !v.hid_blocked.contains(b));
                v.hid_blocked = blocked;
                v.udev_outdated = outdated;
                if newly_blocked {
                    v.udev_prompt_dismissed = false;
                }
                if v.hid_blocked.is_empty()
                    && !v.udev_outdated
                    && matches!(v.udev_fix, UdevFix::Failed { .. })
                {
                    v.udev_fix = UdevFix::Idle;
                }
                cx.notify();
            });
            let listed = service.list_candidates().await;
            let candidates = match listed {
                Ok(Ok(list)) => list,
                other => {
                    let message = match other {
                        Ok(Err(error)) => error,
                        _ => "device runtime stopped".to_string(),
                    };
                    let _ = view.update(cx, |v: &mut Self, cx| {
                        v.devices.scanning = false;
                        v.devices.error = Some(message);
                        cx.notify();
                        if std::mem::take(&mut v.devices.rescan) {
                            v.scan_devices(cx);
                        }
                    });
                    return;
                }
            };
            let _ = view.update(cx, |v: &mut Self, cx| {
                // Keep what is already known about devices that are still here.
                let keep = v.selected_key();
                let mut old: Vec<Tile> = std::mem::take(&mut v.devices.tiles);
                let before: Vec<String> = old.iter().map(|t| t.key.clone()).collect();
                v.devices.tiles = candidates
                    .iter()
                    .filter(|c| !v.devices.ignored_keys.contains(&c.info.key))
                    .map(|c| {
                        match old.iter().position(|t| t.key == c.info.key) {
                            Some(i) => old.swap_remove(i),
                            None => v.new_tile(c),
                        }
                    })
                    .collect();
                v.reselect(keep);
                v.devices.scanning = false;
                let after: Vec<String> = v.devices.tiles.iter().map(|t| t.key.clone()).collect();
                let refreshed = v.follow_wired_twin(cx);
                v.recheck_battery(&before, &after, refreshed.as_deref());
                v.close_unplugged_page(&old, cx);
                v.rewatch_dpi(&candidates, cx);
                for tile in &old {
                    crate::macro_runner::triggers::mouse_left(&tile.key);
                    v.battery.forget_charge_start(&tile.key);
                }
                cx.notify();
                if std::mem::take(&mut v.devices.rescan) {
                    v.scan_devices(cx);
                }
            });
            for c in &candidates {
                // Use the name the tile carries now: a receiver that was
                // connected is known by its mouse's name, and resolving the
                // receiver's generic product string would swap the mouse's
                // artwork for the placeholder.
                let current = view
                    .update(cx, |v: &mut Self, _| {
                        v.devices
                            .tiles
                            .iter()
                            .find(|t| t.key == c.info.key)
                            .map(|t| (t.default_name.clone(), t.art.is_some()))
                    })
                    .ok()
                    .flatten();
                let Some((name, has_art)) = current else { continue };
                if has_art {
                    continue;
                }
                Self::load_art(&service, &c.info.key, &name, &view, cx).await;
            }
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.reconnect(cx);
                if let Some(key) = v.idle_profile_mouse().filter(|_| v.devices.open.is_some()) {
                    v.connect_tile(&key, false, cx);
                }
                if let Some(key) = v.devices.wake_connect.take() {
                    let waiting = v.devices.tiles.iter().any(|t| t.key == key && !matches!(t.status, TileStatus::Connected(_) | TileStatus::Connecting));
                    if waiting {
                        let keep = v.selected_key();
                        let _ = v.connect_task(&key, false, cx).map(|task| task.detach());
                        if v.devices.open.is_some() {
                            v.reselect(keep);
                        }
                    }
                }
                v.ensure_usb_topology(cx);
                v.check_conflicting_apps(cx);
            });
        })
        .detach();
    }

    /// Looks again whenever a device is plugged in or removed.
    pub(super) fn watch_devices(&mut self, cx: &mut Context<Self>) {
        let changes = crate::hotplug::watch();
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let Some(mut changes) = changes else {
                // Nothing reports plug-ins here, so check on a timer.
                loop {
                    crate::activity::ACTIVITY
                        .sleep(&executor, Duration::from_secs(3), Duration::from_secs(15))
                        .await;
                    if view.update(cx, |v: &mut Self, cx| v.scan_devices(cx)).is_err() {
                        return;
                    }
                }
            };
            while changes.next().await.is_some() {
                // A device arrives one interface at a time: wait until it is quiet.
                loop {
                    executor.timer(Duration::from_millis(700)).await;
                    let mut more = false;
                    while changes.try_recv().is_ok() {
                        more = true;
                    }
                    if !more {
                        break;
                    }
                }
                if view
                    .update(cx, |v: &mut Self, cx| {
                        v.scan_devices(cx);
                        if v.page == Page::UsbMap {
                            v.scan_usb_topology(cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    /// Leaves the settings page of a device that is no longer there. `gone`
    /// holds the tiles the last scan did not find.
    fn close_unplugged_page(&mut self, gone: &[Tile], cx: &mut Context<Self>) {
        let Some(open) = self.devices.open.as_deref() else { return };
        let Some(name) = gone.iter().find(|t| t.key == open).map(|t| t.name.clone()) else { return };
        self.close_device();
        self.show_toast(crate::i18n::tf("{name} was disconnected.", &[("name", &name)]), false, cx);
    }

    pub(super) async fn load_art(
        service: &crate::hid::HidService,
        key: &str,
        name: &str,
        view: &WeakEntity<Self>,
        cx: &mut AsyncApp,
    ) {
        let (is_keyboard, custom_path) = view
            .update(cx, |v: &mut Self, _| {
                let keyboard = v.devices.tiles.iter().find(|t| t.key == key).is_some_and(|t| t.keyboard);
                let path = v.settings.device_overrides.get(key).and_then(|o| o.image_path.clone()).map(std::path::PathBuf::from);
                (keyboard, path)
            })
            .unwrap_or((false, None));
        if let Some(path) = custom_path.filter(|p| p.is_file()) {
            let key = key.to_string();
            let _ = view.update(cx, |v: &mut Self, cx| {
                if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) {
                    tile.art = Some(LoadedArt { path, placement: None });
                    cx.notify();
                }
            });
            if is_keyboard {
                return;
            }
        }
        let Ok(Ok(mut art)) = service.device_image(key, name).await else { return };
        if is_keyboard {
            // Keyboards keep their bundled `unknown-keyboard.png` placeholder
            // when no real photo is found, rather than the mouse silhouette.
            if art.filename == "unknown-device.png" {
                return;
            }
            art.fallbacks.retain(|c| c.filename != "unknown-device.png");
        }
        let Some((path, placement)) = cx.background_executor().spawn(async move { art.fetch_placed() }).await else {
            return;
        };
        let key = key.to_string();
        let side = super::button_map::side_view(&path);
        let top = path.clone();
        let _ = view.update(cx, |v: &mut Self, cx| {
            let custom = v
                .settings
                .device_overrides
                .get(&key)
                .and_then(|o| o.image_path.as_ref())
                .is_some_and(|p| std::path::Path::new(p).is_file());
            if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) {
                if tile.stock_art.as_ref() != Some(&path) {
                    tile.side_art = None;
                }
                tile.stock_art = Some(path.clone());
                if !custom {
                    tile.art = Some(LoadedArt { path, placement });
                }
                cx.notify();
            }
        });
        let Some(side) = side else { return };
        let Some(path) = cx.background_executor().spawn(async move { side.fetch() }).await else { return };
        let _ = view.update(cx, |v: &mut Self, cx| {
            if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key && t.stock_art.as_ref() == Some(&top)) {
                tile.side_art = Some(path);
                cx.notify();
            }
        });
    }

    pub(super) fn retry_sleeping(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.devices.retrying_sleep.insert(key.clone()) {
            return;
        }
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            loop {
                crate::activity::ACTIVITY
                    .sleep(&executor, Duration::from_secs(10), Duration::from_secs(30))
                    .await;
                let state = view.update(cx, |v: &mut Self, _| {
                    let tile = v.devices.tiles.iter().find(|t| t.key == key);
                    let failed_sleep = tile.is_some_and(|t| matches!(&t.status, TileStatus::Failed(err) if asleep(t.keyboard, err)));
                    let busy = v.devices.writing.is_some();
                    (failed_sleep, busy)
                });
                let Ok((failed_sleep, busy)) = state else {
                    return;
                };
                if !failed_sleep {
                    let _ = view.update(cx, |v: &mut Self, _| {
                        v.devices.retrying_sleep.remove(&key);
                    });
                    return;
                }
                if busy {
                    continue;
                }
                match service.connect(&key).await {
                    Ok(Ok(device)) => {
                        let mut new_name = None;
                        let _ = view.update(cx, |v: &mut Self, cx| {
                            v.devices.retrying_sleep.remove(&key);
                            let custom_name = v.settings.device_overrides.get(&key).and_then(|o| o.name.clone());
                            let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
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
                            let readout = DeviceReadout::from_status(
                                &device.status,
                                device.controls.clone(),
                                device.tabs.clone().unwrap_or_default(),
                            );
                            tile.status = TileStatus::Connected(readout);
                            v.remember_name(&key);
                            v.sample_battery(&key, true);
                            v.mouse_is_back(&key, cx);
                            v.sync_running_profiles(cx);
                            if matches!(v.host_tries.get(&key), Some(host_reapply::HostTry::Failed(_))) {
                                v.host_tries.remove(&key);
                            }
                            v.reapply_host(&key, Some(&device.status), cx);
                            if v.plays_host_macros(&key) {
                                v.reapply_host(&key, None, cx);
                            }
                            v.refresh_presence(cx);
                            cx.notify();
                        });
                        if let Some(name) = new_name {
                            Self::load_art(&service, &key, &name, &view, cx).await;
                        }
                        return;
                    }
                    Ok(Err(_)) => continue,
                    _ => {
                        let _ = view.update(cx, |v: &mut Self, _| {
                            v.devices.retrying_sleep.remove(&key);
                        });
                        return;
                    }
                }
            }
        })
        .detach();
    }

    fn retry_receiver(&mut self, key: String, cx: &mut Context<Self>) {
        enum Retry { Stop, Wait, Probe }
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            loop {
                crate::activity::ACTIVITY.sleep(&executor, Duration::from_secs(5), Duration::from_secs(15)).await;
                let state = view.update(cx, |v: &mut Self, _| {
                    if !v.devices.ignored_keys.contains(&key) {
                        return Retry::Stop;
                    }
                    let tiles: Vec<(&str, bool, bool)> = v
                        .devices
                        .tiles
                        .iter()
                        .map(|t| (t.key.as_str(), t.keyboard, matches!(t.status, TileStatus::Connected(_))))
                        .collect();
                    if should_wait_receiver_retry(&key, &tiles) {
                        return Retry::Wait;
                    }
                    Retry::Probe
                });
                match state {
                    Ok(Retry::Probe) => {}
                    Ok(Retry::Wait) => continue,
                    _ => return,
                }
                match service.connect(&key).await {
                    Ok(Ok(_)) => {
                        let _ = view.update(cx, |v: &mut Self, cx| {
                            crate::logging::log(&format!("[device] a mouse woke up behind receiver {key}"));
                            v.devices.ignored_keys.remove(&key);
                            v.devices.wake_connect = Some(key.clone());
                            v.scan_devices(cx);
                        });
                        return;
                    }
                    Ok(Err(error)) if error.to_ascii_lowercase().contains("is not a mouse") => {
                        if error.contains(KEYBOARD_RESCAN) {
                            let _ = view.update(cx, |v: &mut Self, cx| v.scan_devices(cx));
                        }
                        continue;
                    }
                    _ => {
                        let _ = view.update(cx, |v: &mut Self, _| v.devices.ignored_keys.remove(&key));
                        return;
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn selected_key(&self) -> Option<String> {
        self.devices.tiles.get(self.devices.selected).map(|t| t.key.clone())
    }

    pub(super) fn onboard(&self) -> Option<&crate::hid::OnboardProfiles> {
        let selected = self.devices.tiles.get(self.devices.selected)?;
        self.devices.onboard.as_ref().filter(|_| self.devices.onboard_key.as_deref() == Some(selected.key.as_str()))
    }

    pub(super) fn sync_selected(&mut self) {
        if self.editing_profile().is_some() {
            return;
        }
        if let Some(i) = self.devices.open.as_ref().and_then(|k| self.devices.tiles.iter().position(|t| &t.key == k)) {
            self.devices.selected = i;
        }
    }

    fn reselect(&mut self, key: Option<String>) {
        self.devices.selected = key
            .and_then(|k| self.devices.tiles.iter().position(|t| t.key == k))
            .unwrap_or_else(|| self.devices.selected.min(self.devices.tiles.len().saturating_sub(1)));
    }

    fn leave_applied(&mut self) {
        for edit in &mut self.devices.queued {
            if let Queued::Apply { left, .. } = edit {
                *left = true;
            }
        }
    }

    pub(super) fn close_device(&mut self) {
        self.leave_applied();
        self.devices.open = None;
        self.devices.write_error = None;
        self.drop_unsaved();
    }

    pub(super) fn drop_unsaved(&mut self) {
        if self.devices.open.is_none() {
            self.devices.staged = Staged::default();
        }
    }

    pub(super) fn revert_staged(&mut self) {
        self.devices.staged = Staged::default();
        self.devices.queued.retain(|edit| !matches!(edit, Queued::Apply { left: false, .. }));
        self.devices.write_error = None;
    }

    fn drop_repeated_apply(&mut self, written: &str, values: &Staged, lighting: &Option<serde_json::Value>) {
        let next = self.devices.queued.first();
        if matches!(next, Some(Queued::Apply { key, staged, light, left: true }) if key == written && staged == values && light == lighting) {
            self.devices.queued.remove(0);
        }
    }

    pub(super) fn relinked_dpi(&self, x: f64, y: f64) -> Option<f64> {
        let x = self.unsaved_dpi().0.unwrap_or(x);
        let waiting = self.devices.dpi_pending_y.filter(|_| self.editing_profile().is_none());
        ((waiting.unwrap_or(y) - x).abs() > 0.5).then_some(x)
    }

    pub(super) fn page_error(&self) -> Option<&String> {
        self.devices.write_error.as_ref().filter(|_| self.editing_profile().is_none())
    }

    pub(super) fn unsaved_dpi(&self) -> (Option<f64>, Option<f64>) {
        if self.editing_profile().is_some() {
            return (None, None);
        }
        let devices = &self.devices;
        (devices.dpi_pending.or(devices.staged.dpi), devices.dpi_pending_y.or(devices.staged.dpi_y))
    }

    fn splits_axes(&self) -> bool {
        let tile = self.devices.tiles.get(self.devices.selected);
        self.devices.unlinked_axes && matches!(tile.map(|t| &t.status), Some(TileStatus::Connected(r)) if r.separate_axes)
    }

    /// Opens a device's settings page, connecting it first if needed.
    pub(super) fn open_device(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(index) = self.devices.tiles.iter().position(|t| t.key == key) else { return };
        if self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.key != key) {
            self.flush_stages(cx);
        }
        self.remember_device(key);
        self.twins.clear_pair_unless(key);
        self.leave_applied();
        self.devices.open = Some(key.to_string());
        self.goxlr_device = None;
        self.devices.selected = index;
        self.devices.staged = Staged::default();
        self.devices.unlinked_axes = false;
        self.devices.dpi_pending = None;
        self.devices.dpi_pending_y = None;
        self.devices.dpi_seq += 1;
        self.devices.tab = DeviceTab::Overview;
        self.devices.expanded = None;
        self.devices.stage_picked = None;
        self.devices.stage_draft = None;
        self.stage_seq += 1;
        self.stage_sent = self.stage_seq;
        self.stage_unlinked.clear();
        self.stage_sliders.clear();
        self.stage_inputs.clear();
        self.profile_name = None;
        self.devices.magnetic_both = None;
        self.keyboard.reset();
        self.macros.reset();
        self.devices.onboard = None;
        self.devices.write_error = None;
        self.devices.queued.retain(|edit| edit.is_rescue() || matches!(edit, Queued::Apply { left: true, .. }));
        if matches!(
            self.devices.tiles[index].status,
            TileStatus::Idle | TileStatus::Failed(_)
        ) {
            self.connect_tile(key, false, cx);
        }
        cx.notify();
    }

    /// Records the Y sensitivity of a confirmed unlinked write.
    pub(super) fn patch_dpi_y(&mut self, key: &str, y: f64) {
        if let Some(Tile { status: TileStatus::Connected(r), .. }) = self.devices.tiles.iter_mut().find(|t| t.key == key) {
            r.dpi_y = Some(y);
        }
        if let Some(draft) = self.devices.stage_draft.as_mut().filter(|d| d.key == key) {
            draft.set_default_y(y.round() as i64);
        }
    }

    /// Reflects a confirmed write in the page. The value is what the driver
    /// reports the mouse applied (it can clamp or round), and it is used
    /// instead of a re-read: a Logitech mouse answers its get-report-rate call
    /// with a stale value after a live change (the driver only knows the real
    /// rate from the change notification it saw), so re-reading would show the
    /// old rate straight after a successful write. The Tauri app patches its
    /// status the same way.
    pub(super) fn patch_readout(&mut self, key: &str, action: &str, applied: &serde_json::Value, cx: &mut Context<Self>) {
        let mut left_onboard = false;
        let none_stored = self.devices.onboard_key.as_deref() == Some(key)
            && self.devices.onboard.as_ref().is_some_and(|list| list.profiles.is_empty());
        let selected = self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.key == key);
        let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
        let TileStatus::Connected(r) = &mut tile.status else { return };
        let into_profile = writes_into_profile(action, r.onboard_profiles_writable, r.mode.as_deref(), none_stored);
        if !into_profile
            && matches!(action, "dpi" | "pollingRate" | "liftOff")
            && r.onboard_profiles
            && r.connection.as_deref() == Some("Wireless")
            && r.mode.as_deref() == Some("Onboard")
        {
            r.mode = Some("Host".to_string());
            left_onboard = true;
        }
        match action {
            "dpi" => {
                r.dpi = applied.as_f64().or_else(|| applied.get("x").and_then(|x| x.as_f64())).or(r.dpi);
                r.dpi_y = applied.get("y").and_then(|y| y.as_f64()).or(r.dpi);
                r.note_stage_dpi();
            }
            "pollingRate" => r.polling_hz = applied.as_f64().or(r.polling_hz),
            "liftOff" => r.lod = applied.as_str().map(str::to_string).or_else(|| r.lod.take()),
            "surface" => r.surface = applied.as_str().map(str::to_string).or_else(|| r.surface.take()),
            "lighting" => patch_lighting(&mut r.tabs, applied),
            _ => {}
        }
        if left_onboard {
            // Which profile is running is no longer what we last read.
            self.devices.onboard = None;
        }
        if into_profile && selected && action == "dpi" {
            let x = applied.as_f64().or_else(|| applied.get("x").and_then(|x| x.as_f64()));
            let y = applied.get("y").and_then(|y| y.as_f64()).or(x);
            let indices = applied.get("stageIndices").and_then(|indices| indices.as_array()).map(|indices| {
                indices.iter().filter_map(|index| index.as_u64()).map(|index| index as usize).collect::<Vec<_>>()
            });
            if let (Some(dpi), Some(draft), Some(indices)) = (x, self.devices.stage_draft.as_mut(), indices) {
                let y = y.unwrap_or(dpi).round() as i64;
                for index in indices {
                    draft.set_stage_dpi(index, dpi.round() as i64, y);
                }
            }
        }
        if into_profile && selected && action == "liftOff" {
            let lod = match applied.as_str() {
                Some("Low") => Some(1),
                Some("Medium") => Some(2),
                Some("High") => Some(3),
                _ => None,
            };
            if let (Some(lod), Some(draft)) = (lod, self.devices.stage_draft.as_mut()) {
                draft.set_lod(lod);
            }
        }
        if into_profile && selected && matches!(action, "dpi" | "pollingRate" | "liftOff") {
            self.load_onboard_profiles(cx);
        }
    }

    /// Reads the open Logitech mouse's stored profiles. On demand: a full pass
    /// is dozens of HID++ round trips.
    pub(super) fn load_onboard_profiles(&mut self, cx: &mut Context<Self>) {
        self.load_macro_library();
        if self.devices.onboard_loading {
            return;
        }
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let key = tile.key.clone();
        self.devices.onboard_loading = true;
        cx.notify();
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let result = service.onboard_profiles(&key).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.devices.onboard_loading = false;
                let selected = v.devices.tiles.get(v.devices.selected);
                if selected.map(|t| t.key.as_str()) != Some(key.as_str()) {
                    let wants = selected.is_some_and(|t| matches!(&t.status, TileStatus::Connected(r) if r.onboard_profiles));
                    if wants && v.onboard().is_none() {
                        v.load_onboard_profiles(cx);
                    }
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok(mut list)) => {
                        v.show_own_buttons(&key, &mut list);
                        v.devices.onboard = Some(list);
                        v.devices.onboard_key = Some(key.clone());
                        if v.stage_seq == v.stage_sent && v.devices.writing.as_deref() != Some("stages") {
                            v.devices.stage_draft = None;
                        }
                    }
                    Ok(Err(error)) => v.write_failed(&key, &error, cx),
                    Err(_) => v.write_failed(&key, "device runtime stopped", cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `mode`: switch Onboard / Host. `useProfile`: run a stored profile (this
    /// also puts the mouse in Onboard mode, which is the only mode that runs
    /// them). Neither writes flash.
    pub(super) fn onboard_action(&mut self, action: &'static str, value: serde_json::Value, cx: &mut Context<Self>) {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        self.onboard_action_for(tile.key.clone(), action, value, cx);
    }

    pub(super) fn onboard_action_for(&mut self, key: String, action: &'static str, value: serde_json::Value, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        self.devices.writing = Some(action.to_string());
        self.devices.write_error = None;
        cx.notify();
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let result = service.onboard_action(&key, action, value.clone()).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.devices.writing = None;
                let failed = !matches!(result, Ok(Ok(_)));
                let transport_failed = match &result {
                    Ok(Err(error)) => is_transport_failure(error),
                    Err(_) => true,
                    Ok(Ok(_)) => false,
                };
                match result {
                    Ok(Ok(applied)) => {
                        if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key).filter(|_| !matches!(action, "enable" | "rename")) {
                            if let TileStatus::Connected(r) = &mut tile.status {
                                r.mode = Some(if action == "mode" {
                                    applied.as_str().unwrap_or("Host").to_string()
                                } else {
                                    "Onboard".to_string()
                                });
                            }
                        }
                        if !matches!(action, "enable" | "rename") {
                            v.remember_host(&key, "mode", &applied);
                            if action == "mode" {
                                v.sync_running_profiles(cx);
                            } else {
                                v.sync_game_macros(cx);
                            }
                        }
                        if action == "stages" {
                            v.saved("DPI stages", cx);
                        }
                        if action == "rename" {
                            v.profile_name = None;
                            v.saved("Profile name", cx);
                        }
                        if action == "enable" {
                            v.saved("Profile list", cx);
                        }
                        if action == "factory" {
                            crate::macro_runner::triggers::all_toggles_off(&key);
                            if v.devices.stage_draft.as_ref().is_some_and(|d| d.key == key) {
                                v.devices.stage_draft = None;
                            }
                            v.show_toast("Factory profiles restored.", false, cx);
                        }
                        if action == "useProfile" {
                            v.show_toast(crate::i18n::tf("Now running profile {profile}.", &[("profile", &value.to_string())]), false, cx);
                        }
                        // Which profile is running changed; read the list again.
                        v.load_onboard_profiles(cx);
                    }
                    Ok(Err(ref error)) => v.write_failed(&key, error, cx),
                    Err(_) => v.write_failed(&key, "device runtime stopped", cx),
                }
                if action == "factory" && failed {
                    v.devices.onboard = None;
                    if !transport_failed {
                        v.load_onboard_profiles(cx);
                    }
                }
                if !transport_failed {
                    v.read_back(&key, Vec::new(), cx);
                }
                v.next_write(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn stage_axes_differ(&self, idx: &str) -> bool {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return false };
        let TileStatus::Connected(r) = &tile.status else { return false };
        let x_id = format!("perf.stage.x.{idx}");
        let y_id = format!("perf.stage.y.{idx}");
        let profile_controls = self
            .editing_profile()
            .and_then(|(gid, dev)| self.profile_for(&gid, &dev))
            .map(|p| p.controls);
        let x = profile_controls
            .as_ref()
            .and_then(|pc| pc.get(&x_id).and_then(|v| v.as_f64()))
            .or_else(|| r.tabs.controls().find(|c| c.id == x_id).and_then(|c| c.current.as_f64()));
        let y = profile_controls
            .as_ref()
            .and_then(|pc| pc.get(&y_id).and_then(|v| v.as_f64()))
            .or_else(|| r.tabs.controls().find(|c| c.id == y_id).and_then(|c| c.current.as_f64()));
        x.zip(y).is_some_and(|(xv, yv)| (xv - yv).abs() >= 0.5)
    }

    fn linked_y(&self, id: &str) -> Option<String> {
        let idx = id.strip_prefix("perf.stage.x.").filter(|_| !self.devices.unlinked_axes)?;
        let y_id = format!("perf.stage.y.{idx}");
        let TileStatus::Connected(r) = &self.devices.tiles.get(self.devices.selected)?.status else { return None };
        let has_y = r.tabs.controls().any(|c| c.id == y_id);
        (has_y && !self.stage_axes_differ(idx)).then_some(y_id)
    }

    /// Writes one Buttons/Advanced control (always immediate, as in the Tauri
    /// app) and shows the value that was sent once the mouse accepts it.
    pub(super) fn set_control(&mut self, id: String, value: serde_json::Value, cx: &mut Context<Self>) {
        if id.starts_with("x.lg.") && self.editing_profile().is_some() {
            self.show_toast("This acts on the mouse right away, so a game profile can't keep it.", true, cx);
            return;
        }
        if let Some((gid, dev)) = self.editing_profile() {
            let had_macro = self.macro_behind(&gid, &dev, &id);
            let mirror_y = self.linked_y(&id);
            self.edit_profile(
                &gid,
                &dev,
                |p| {
                    if let Some(control) = had_macro {
                        p.button_macros.remove(&control);
                    }
                    // Writing a `mag.<field>.both` override supersedes per-button overrides for that field.
                    if let Some(prefix) = id.strip_suffix(".both") {
                        if prefix.starts_with("mag.") {
                            p.controls.remove(&format!("{prefix}.0"));
                            p.controls.remove(&format!("{prefix}.1"));
                        }
                    }
                    if let Some(y_id) = &mirror_y {
                        p.controls.insert(y_id.clone(), value.clone());
                    }
                    p.controls.insert(id, value);
                },
                cx,
            );
            if let Some(y_key) = mirror_y.and_then(|y_id| self.live_key(&y_id)) {
                self.reset_slider(&y_key);
            }
            if let Some(control) = had_macro {
                self.library().set_used(&format!("{gid}/{dev}/{control}"), None);
                self.sync_running_profiles(cx);
            }
            return;
        }
        let id = if self.linked_y(&id).is_some() { id.replacen(".x.", ".both.", 1) } else { id };
        if id.starts_with("perf.") && self.blocked_by_profile(cx) {
            return;
        }
        if !self.ask_before_control(&id, &value, cx) {
            self.write_control(id, value, cx);
        }
    }

    pub(super) fn macro_behind(&self, game: &str, device: &str, id: &str) -> Option<u16> {
        let row = id.strip_prefix(super::controls::BUTTON_ID)?.parse().ok()?;
        let control = self.stored_buttons(device).control(row)?;
        self.profile_for(game, device)?.button_macros.contains_key(&control).then_some(control)
    }

    /// [`Self::set_control`] once nothing stands in the way.
    pub(super) fn write_control(&mut self, id: String, value: serde_json::Value, cx: &mut Context<Self>) {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let (key, brand) = (tile.key.clone(), tile.brand.clone());
        if self.devices.writing.is_some() {
            self.queue(Queued::Control { key, id, value, rescue: false });
            return;
        }
        // "Link left & right" is one preference for every device that has it.
        if id.ends_with(".link") {
            if let Some(linked) = value.as_bool() {
                self.settings.link_left_right = Some(linked);
                self.settings.save();
                self.hid_service().set_prefs(Some(linked));
            }
        }
        self.devices.writing = Some(id.clone());
        self.devices.write_error = None;
        cx.notify();
        let stores_macros = self.host_readout(&key).and_then(|r| r.tabs.macros.as_ref()).is_some_and(|spec| !spec.takeover);
        let place = id.strip_prefix(super::controls::BUTTON_ID).filter(|_| stores_macros).and_then(|n| self.onboard_place(n.parse().ok()?));
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let result = service.write(&key, &brand, &format!("control:{id}"), value.clone()).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.devices.writing = None;
                if let Some(entry) = v.text_controls.colours.get_mut(&format!("{key}/{id}")) {
                    entry.0 = match (&result, value.as_str()) {
                        (Ok(Ok(_)), Some(hex)) => hex.to_string(),
                        _ => String::new(),
                    };
                }
                let mut transport_failed = false;
                let mut expected = Vec::new();
                match result {
                    Ok(Ok(applied)) => {
                        // Keyboard profile edits return verified tabs with canonical values.
                        // The typed expression may differ from the value stored by the device.
                        let confirmed_tabs = confirms_its_tabs(&id, &applied);
                        let applied_value = applied.get("value").cloned().unwrap_or_else(|| value.clone());
                        if !confirmed_tabs {
                            if let Some(idx) = id.strip_prefix("perf.stage.both.") {
                                let x_id = format!("perf.stage.x.{idx}");
                                let y_id = format!("perf.stage.y.{idx}");
                                expected.push(Expected { action: format!("control:{x_id}"), value: value.clone() });
                                let has_y = v
                                    .devices
                                    .tiles
                                    .iter()
                                    .find(|t| t.key == key)
                                    .and_then(|t| match &t.status {
                                        TileStatus::Connected(r) => Some(r.tabs.controls().any(|c| c.id == y_id)),
                                        _ => None,
                                    })
                                    .unwrap_or(false);
                                if has_y {
                                    expected.push(Expected { action: format!("control:{y_id}"), value: value.clone() });
                                }
                                if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) {
                                    if let TileStatus::Connected(r) = &mut tile.status {
                                        for c in r.tabs.controls_mut() {
                                            if c.id == x_id || c.id == y_id {
                                                c.current = value.clone();
                                            }
                                        }
                                    }
                                }
                            } else {
                                expected.push(Expected { action: format!("control:{id}"), value: applied_value.clone() });
                            }
                        }
                        let name = v.control_name(&key, &id);
                        v.saved(&name, cx);
                        v.remember_host(&key, &format!("control:{id}"), &applied_value);
                        if id.starts_with("via.") && id != "via.file.save" && v.devices.open.as_deref() == Some(key.as_str()) {
                            v.keyboard.drop_board();
                            if matches!(v.devices.tab, DeviceTab::Keys | DeviceTab::Actuation) {
                                v.load_keyboard_tab(v.devices.tab, cx);
                            }
                        }
                        // A control that reshapes the page (a switch gaining analog settings) returns the new layout.
                        let new_tabs = applied.get("tabs").and_then(|t| serde_json::from_value::<crate::hid::Tabs>(t.clone()).ok());
                        let mut stage_before = None;
                        if let Some(TileStatus::Connected(r)) = v.devices.tiles.iter_mut().find(|t| t.key == key).map(|t| &mut t.status) {
                            stage_before = r.active_stage();
                            if let Some(tabs) = new_tabs {
                                r.tabs = tabs;
                            }
                        }
                        if id == "mchose.kb.calibrate" {
                            v.follow_calibration(key.clone(), cx);
                        }
                        if changes_other_tabs(&id) && v.devices.open.as_deref() == Some(key.as_str()) {
                            v.keyboard.forget_device_data();
                            v.keyboard.clear_selection();
                            if matches!(v.devices.tab, DeviceTab::Actuation | DeviceTab::Keys | DeviceTab::Lighting) {
                                v.load_keyboard_tab(v.devices.tab, cx);
                            }
                        }
                        if let Some(place) = &place {
                            crate::macro_runner::triggers::toggle_off(&key, place);
                            v.library().set_used(place, None);
                        }
                        // A Logitech button: reflect it in the stored profile we hold.
                        let ours = v.devices.onboard_key.as_deref() == Some(key.as_str());
                        let layer = id.strip_prefix("logi.button.primary.").map(|n| (false, n))
                            .or_else(|| id.strip_prefix("logi.button.g-shift.").map(|n| (true, n)));
                        if let Some((gshift, n)) = layer.and_then(|(g, n)| Some((g, n.parse::<usize>().ok()?))).filter(|_| ours) {
                            if let Some(running) = v
                                .devices
                                .onboard
                                .as_mut()
                                .and_then(|o| o.profiles.iter_mut().find(|p| p.is_current))
                            {
                                let list = if gshift { &mut running.g_shift_assignments } else { &mut running.button_assignments };
                                if let Some(slot) = list.get_mut(n) {
                                    slot["action"] = value.clone();
                                }
                            }
                        }
                        if let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key).filter(|_| !confirmed_tabs) {
                            if let TileStatus::Connected(r) = &mut tile.status {
                                for control in r.tabs.controls_mut().filter(|c| c.id == id) {
                                    control.current = applied_value.clone();
                                }
                                if id.starts_with("perf.") {
                                    r.follow_stage_write(&id, stage_before);
                                }
                            }
                        }
                    }
                    Ok(Err(error)) => {
                        transport_failed = is_transport_failure(&error);
                        if changes_other_tabs(&id) && v.devices.open.as_deref() == Some(key.as_str()) {
                            v.keyboard.forget_device_data();
                        }
                        v.write_failed(&key, &error, cx);
                    }
                    Err(_) => {
                        transport_failed = true;
                        v.write_failed(&key, "device runtime stopped", cx);
                    }
                }
                if matches!(id.as_str(), "aula.hfd.pair.ad" | "aula.hfd.pair.ws")
                    && v.devices.open.as_deref() == Some(key.as_str())
                {
                    v.keyboard.drop_board();
                    if !transport_failed
                        && matches!(v.devices.tab, DeviceTab::Actuation | DeviceTab::Keys | DeviceTab::Lighting)
                    {
                        v.load_keyboard_tab(v.devices.tab, cx);
                    }
                }
                if !transport_failed {
                    v.read_back(&key, expected, cx);
                }
                v.next_write(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// While a keyboard calibration runs, refreshes its progress line twice a second.
    fn follow_calibration(&mut self, key: String, cx: &mut Context<Self>) {
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let mut failures = 0;
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let present = view
                    .update(cx, |v: &mut Self, _| {
                        v.devices.tiles.iter().any(|t| t.key == key && matches!(t.status, TileStatus::Connected(_)))
                    })
                    .unwrap_or(false);
                if !present {
                    break;
                }
                let control = service.keyboard(&key, "calibrationStatus", serde_json::json!({})).await;
                let Some(control) = control.ok().and_then(Result::ok).and_then(|c| serde_json::from_value::<crate::hid::ControlSpec>(c).ok()) else {
                    failures += 1;
                    if failures >= 20 {
                        break;
                    }
                    continue;
                };
                failures = 0;
                let running = control.options.first().is_some_and(|o| o.label.starts_with("Running"));
                let alive = view
                    .update(cx, |v: &mut Self, cx| {
                        let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return false };
                        let TileStatus::Connected(r) = &mut tile.status else { return false };
                        let Some(slot) = r.tabs.controls_mut().find(|c| c.id == control.id) else { return false };
                        // Only while the page still shows a running calibration (a later reload ends this).
                        if !slot.options.first().is_some_and(|o| o.label.starts_with("Running")) && running {
                            return false;
                        }
                        *slot = control.clone();
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !alive || !running {
                    break;
                }
            }
        })
        .detach();
    }

    /// The zone being edited. Game profiles save the first zone only, so the
    /// Games editor ignores a zone picked on the device page.
    pub(super) fn light_zone(&self) -> Option<String> {
        let offered = |zone: &str| match self.devices.tiles.get(self.devices.selected).map(|t| &t.status) {
            Some(TileStatus::Connected(r)) => {
                let zones = &r.tabs.lighting_zones;
                let own_all_zones = zones.iter().any(|l| l.zone.as_deref().is_some_and(is_all_zones_scope));
                zones.len() > 1 && ((zone == super::controls::ALL_ZONES && !own_all_zones) || zones.iter().any(|l| l.zone.as_deref() == Some(zone)))
            }
            _ => true,
        };
        self.devices.light_zone.clone().filter(|zone| self.editing_profile().is_none() && offered(zone))
    }

    /// The lighting spec the Lighting tab edits: the picked zone's, else the first.
    pub(super) fn light_spec(&self, r: &DeviceReadout) -> Option<crate::hid::LightingSpec> {
        let first = r.tabs.lighting.clone()?;
        let picked = self.light_zone().filter(|z| z != super::controls::ALL_ZONES);
        Some(picked.and_then(|z| r.tabs.lighting_zones.iter().find(|l| l.zone.as_ref() == Some(&z)).cloned()).unwrap_or(first))
    }

    pub(super) fn light_edit(&self, spec: &crate::hid::LightingSpec) -> LightEdit {
        match self.editing_profile() {
            Some((game, device)) => self.profile_light_edit(&game, &device, spec),
            None => self.devices.staged.light.clone(),
        }
    }

    /// The lighting as it would be written now: staged fields over any pending
    /// in-flight or queued lighting writes, else the device's readout.
    pub(super) fn effective_lighting(&self, spec: &crate::hid::LightingSpec) -> serde_json::Value {
        let device_key = self.current_light_key();
        let zone = device_key.and_then(|key| self.resolved_light_zone(key));
        let (pending, pending_brightness) = device_key
            .map(|key| {
                let entries = self.pending_light_entries();
                pending_lighting_for(&entries, key, zone.as_deref(), &spec.modes)
            })
            .unwrap_or((None, None));
        merge_lighting_payload(zone, &self.devices.staged.light, pending, pending_brightness, spec)
    }

    fn pending_light_entries(&self) -> Vec<(String, &serde_json::Value)> {
        let mut out = Vec::new();
        if let Some((key, value)) = &self.devices.light_writing {
            out.push((key.clone(), value));
        }
        for edit in &self.devices.queued {
            if let Queued::Setting { key, action: "lighting", value } = edit {
                out.push((self.light_pending_key_for(key, value), value));
            }
        }
        out
    }

    fn current_light_key(&self) -> Option<&str> {
        self.devices
            .open
            .as_deref()
            .or_else(|| self.devices.tiles.get(self.devices.selected).map(|t| t.key.as_str()))
    }

    /// The first named zone only where the UI can pick a named zone.
    fn first_light_zone_name(&self, key: &str) -> Option<String> {
        let tile = self.devices.tiles.iter().find(|t| t.key == key)?;
        match &tile.status {
            TileStatus::Connected(r) if r.tabs.lighting_zones.len() > 1 => {
                r.tabs.lighting_zones.iter().find_map(|l| l.zone.clone())
            }
            _ => None,
        }
    }

    fn resolved_light_zone(&self, key: &str) -> Option<String> {
        self.light_zone().or_else(|| {
            if self.editing_profile().is_some() {
                return None;
            }
            self.first_light_zone_name(key)
        })
    }

    /// Pending key for a lighting payload: an unset zone means the first zone,
    /// which is also what selecting that zone by name means.
    fn light_pending_key_for(&self, key: &str, value: &serde_json::Value) -> String {
        let zone = value.get("zone").and_then(|z| z.as_str());
        resolved_light_pending_key(key, zone, self.first_light_zone_name(key).as_deref())
    }

    /// Rekeys the in-flight lighting write when a device hands off to its twin.
    pub(super) fn rekey_light_writing(&mut self, from: &str, to: &str) {
        let to_first = self.first_light_zone_name(to);
        rekey_in_flight_light(&mut self.devices.light_writing, from, to, to_first.as_deref());
    }

    /// One lighting edit: written now with instant apply, staged otherwise.
    pub(super) fn edit_lighting(
        &mut self,
        apply: impl FnOnce(&mut LightEdit),
        spec: &crate::hid::LightingSpec,
        cx: &mut Context<Self>,
    ) {
        if let Some((gid, dev)) = self.editing_profile() {
            let mut light = self.profile_light_edit(&gid, &dev, spec);
            apply(&mut light);
            let mut obj = serde_json::Map::new();
            if let Some(m) = light.mode.or_else(|| spec.mode.clone()) {
                obj.insert("mode".into(), serde_json::json!(m));
            }
            if let Some(c) = light.color.or_else(|| spec.color.clone()) {
                obj.insert("color".into(), serde_json::json!(c));
            }
            if let Some(c2) = light.color2.or_else(|| spec.color2.clone()) {
                obj.insert("color2".into(), serde_json::json!(c2));
            }
            if let Some(s) = light.speed.or(spec.speed) {
                obj.insert("speed".into(), serde_json::json!(s));
            }
            if let Some(b) = light.brightness.or_else(|| spec.kept_brightness()) {
                obj.insert("brightness".into(), serde_json::json!(b));
            }
            self.edit_profile(&gid, &dev, |p| p.lighting = Some(serde_json::Value::Object(obj)), cx);
            return;
        }
        apply(&mut self.devices.staged.light);
        let auto_apply = self.settings.instant_apply
            || self.devices.tiles.get(self.devices.selected).is_some_and(Tile::is_tartarus);
        if auto_apply {
            let value = self.effective_lighting(spec);
            self.devices.staged.light = LightEdit::default();
            self.write_setting("lighting", value, cx);
        }
        cx.notify();
        }

    /// Writes one setting and shows the value the mouse confirmed.
    pub(super) fn write_setting(&mut self, action: &'static str, value: serde_json::Value, cx: &mut Context<Self>) {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let (key, brand) = (tile.key.clone(), tile.brand.clone());
        if self.devices.writing.is_some() {
            self.queue(Queued::Setting { key, action, value });
            return;
        }
        let requested_y = value.get("y").and_then(|y| y.as_f64());
        self.devices.writing = Some(action.to_string());
        if action == "lighting" {
            self.devices.light_writing = Some((self.light_pending_key_for(&key, &value), value.clone()));
        }
        self.devices.write_error = None;
        cx.notify();
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let result = service.write(&key, &brand, action, value).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.devices.writing = None;
                let finished_light_key = if action == "lighting" {
                    v.devices.light_writing.take().map(|(k, _)| k)
                } else {
                    None
                };
                let mut transport_failed = false;
                let mut expected = Vec::new();
                match result {
                    Ok(Ok(applied)) => {
                        if action == "dpi" && !v.devices.queued.iter().any(|q| matches!(q, Queued::Setting { action: "dpi", .. })) {
                            v.devices.dpi_pending = None;
                            v.devices.dpi_pending_y = None;
                        }
                        v.patch_readout(&key, action, &applied, cx);
                        if action == "lighting" {
                            if let Some(owner) = finished_light_key
                                .as_deref()
                                .and_then(|k| k.split_once('\n').map(|(dev, _)| dev))
                                .filter(|dev| *dev != key)
                            {
                                v.patch_readout(owner, action, &applied, cx);
                            }
                        }
                        if let Some(y) = requested_y.filter(|_| applied.get("y").is_none()) {
                            v.patch_dpi_y(&key, y);
                        }
                        v.remember_host(&key, action, &applied);
                        if action == "lighting"
                            && v.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus())
                        {
                            crate::tartarus::global().set_desktop_lighting(&applied);
                            crate::logging::log(&format!(
                                "[tartarus] overview lighting saved: {}",
                                crate::tartarus::format_lighting_summary(&applied)
                            ));
                        }
                        let applied = applied.get("x").cloned().unwrap_or(applied);
                        v.refresh_presence(cx);
                        expected.push(Expected { action: action.to_string(), value: applied });
                        v.saved(setting_name(action), cx);
                    }
                    Ok(Err(error)) => {
                        transport_failed = is_transport_failure(&error);
                        v.write_failed(&key, &error, cx);
                    }
                    Err(_) => {
                        transport_failed = true;
                        v.write_failed(&key, "device runtime stopped", cx);
                    }
                }
                let is_tartarus_light = action == "lighting"
                    && v.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus());
                if !transport_failed && !is_tartarus_light {
                    v.read_back(&key, expected, cx);
                }
                v.next_write(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes every staged edit in order (one device session each) and shows
    /// what the mouse confirmed. Stops at the first failure and keeps the rest
    /// staged so nothing is silently dropped.
    pub(super) fn apply_staged(&mut self, cx: &mut Context<Self>) {
        self.write_staged(self.devices.staged.clone(), self.staged_lighting(), cx);
    }

    fn staged_lighting(&self) -> Option<serde_json::Value> {
        if self.devices.staged.light == LightEdit::default() {
            return None;
        }
        let TileStatus::Connected(r) = &self.devices.tiles.get(self.devices.selected)?.status else { return None };
        self.light_spec(r).map(|spec| self.effective_lighting(&spec))
    }

    pub(super) fn write_staged(&mut self, staged: Staged, light: Option<serde_json::Value>, cx: &mut Context<Self>) {
        if staged.is_empty() {
            return;
        }
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let (key, brand) = (tile.key.clone(), tile.brand.clone());
        if self.devices.writing.is_some() {
            self.queue(Queued::Apply { key, staged, light, left: false });
            return;
        }
        let mut jobs: Vec<(&'static str, serde_json::Value)> = Vec::new();
        if staged.dpi.is_some() || staged.dpi_y.is_some() {
            let current_x = match self.devices.tiles.get(self.devices.selected).map(|t| &t.status) {
                Some(TileStatus::Connected(r)) => r.dpi,
                _ => None,
            };
            let x = staged.dpi.or(current_x).unwrap_or(0.0);
            jobs.push(("dpi", match staged.dpi_y {
                Some(y) => serde_json::json!({ "x": x, "y": y }),
                None => serde_json::json!(x),
            }));
        }
        if let Some(v) = staged.polling {
            jobs.push(("pollingRate", serde_json::json!(v)));
        }
        if let Some(v) = staged.lod.clone() {
            jobs.push(("liftOff", serde_json::json!(v)));
        }
        if let Some(v) = staged.surface.clone() {
            jobs.push(("surface", serde_json::json!(v)));
        }
        if let Some(value) = light.clone() {
            jobs.push(("lighting", value));
        }
        self.devices.writing = Some("apply".into());
        self.devices.write_error = None;
        cx.notify();
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let mut failure = None;
            let mut done = Staged::default();
            let mut applied_values: Vec<(&'static str, serde_json::Value)> = Vec::new();
            for (action, value) in jobs {
                match service.write(&key, &brand, action, value).await {
                    Ok(Ok(applied)) => {
                        applied_values.push((action, applied));
                        match action {
                        "dpi" => {
                            done.dpi = staged.dpi;
                            done.dpi_y = staged.dpi_y;
                        }
                        "pollingRate" => done.polling = staged.polling,
                        "liftOff" => done.lod = staged.lod.clone(),
                        "lighting" => done.light = staged.light.clone(),
                        _ => done.surface = staged.surface.clone(),
                        }
                    }
                    Ok(Err(error)) => {
                        failure = Some(error);
                        break;
                    }
                    Err(_) => {
                        failure = Some("device runtime stopped".to_string());
                        break;
                    }
                }
            }
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.devices.writing = None;
                if v.selected_key().as_deref() == Some(key.as_str()) {
                    v.devices.staged.clear_written(&done);
                    // A zone switched mid-write may hold an equal edit that was never sent.
                    let same_zone = light.as_ref().is_some_and(|light| light["zone"].as_str() == v.resolved_light_zone(&key).as_deref());
                    if same_zone && v.devices.staged.light == done.light {
                        v.devices.staged.light = LightEdit::default();
                    }
                }
                v.drop_unsaved();
                if failure.is_none() {
                    v.drop_repeated_apply(&key, &staged, &light);
                }
                match &failure {
                    Some(error) => v.write_failed(&key, error, cx),
                    None => v.saved("Changes", cx),
                }
                for (action, applied) in &applied_values {
                    v.patch_readout(&key, action, applied, cx);
                    if *action == "dpi" {
                        if let Some(y) = staged.dpi_y.filter(|_| applied.get("y").is_none()) {
                            v.patch_dpi_y(&key, y);
                        }
                    }
                    v.remember_host(&key, action, applied);
                    if *action == "lighting"
                        && v.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus())
                    {
                        crate::tartarus::global().set_desktop_lighting(applied);
                        crate::logging::log(&format!(
                            "[tartarus] overview lighting saved: {}",
                            crate::tartarus::format_lighting_summary(applied)
                        ));
                    }
                }
                v.refresh_presence(cx);
                let tartarus_light_only = !applied_values.is_empty()
                    && applied_values.iter().all(|(a, _)| *a == "lighting")
                    && v.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus());
                let skip_read_back = tartarus_light_only
                    || (applied_values.is_empty()
                        && failure.as_deref().is_some_and(is_transport_failure));
                let expected = applied_values
                    .into_iter()
                    .map(|(action, value)| Expected { action: action.to_string(), value: value.get("x").cloned().unwrap_or(value) })
                    .collect();
                if !skip_read_back {
                    v.read_back(&key, expected, cx);
                }
                v.next_write(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The game whose profile currently controls the open device, if any. While
    /// one does, the Performance tab is locked: its settings are the profile's
    /// until the game closes (the Tauri tab does the same).
    pub(super) fn locked_game(&self) -> Option<String> {
        if self.editing_profile().is_some() {
            return None;
        }
        let key = &self.devices.tiles.get(self.devices.selected)?.key;
        self.profile_overrides.iter().find(|o| &o.device == key && !o.buttons_only).map(|o| o.game_name.clone())
    }

    /// Refuses an edit with a note when [`Self::locked_game`] applies.
    pub(super) fn blocked_by_profile(&mut self, cx: &mut Context<Self>) -> bool {
        match self.locked_game() {
            Some(game) => {
                self.show_toast(crate::i18n::tf("Locked while {game} is running - your game profile is in control.", &[("game", &game)]), true, cx);
                true
            }
            None => false,
        }
    }

    /// A DPI edit. Linked (the default) writes one number for both axes; with the
    /// axes unlinked, X and Y go together as a pair.
    pub(super) fn edit_dpi(&mut self, x: f64, y: Option<f64>, cx: &mut Context<Self>) {
        let unlinked = self.splits_axes();
        if let Some((gid, dev)) = self.editing_profile() {
            self.edit_profile(
                &gid,
                &dev,
                |p| {
                    p.dpi = Some(x);
                    p.dpi_y = unlinked.then(|| y.unwrap_or(x));
                },
                cx,
            );
            return;
        }
        if self.blocked_by_profile(cx) {
            return;
        }
        if self.settings.instant_apply {
            let value = if unlinked { serde_json::json!({ "x": x, "y": y.unwrap_or(x) }) } else { serde_json::json!(x) };
            // Coalesce rapid DPI stepper / preset clicks into a single HID write
            // (and single read-back) once the user pauses, matching slider debounce (#85).
            self.devices.dpi_pending = Some(x);
            self.devices.dpi_pending_y = unlinked.then(|| y.unwrap_or(x));
            self.devices.dpi_seq += 1;
            let seq = self.devices.dpi_seq;
            let target = self.selected_key();
            cx.notify();
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(Duration::from_millis(350)).await;
                let _ = view.update(cx, |this: &mut Self, cx| {
                    if this.devices.dpi_seq != seq {
                        return;
                    }
                    if this.selected_key() != target {
                        this.devices.dpi_pending = None;
                        this.devices.dpi_pending_y = None;
                        cx.notify();
                        return;
                    }
                    this.write_setting("dpi", value, cx);
                });
            })
            .detach();
            return;
        }
        self.devices.staged.dpi = Some(x);
        self.devices.staged.dpi_y = unlinked.then(|| y.unwrap_or(x));
        cx.notify();
    }

    /// Records an edit: written now with instant apply, staged otherwise.
    pub(super) fn edit(&mut self, action: &'static str, value: serde_json::Value, cx: &mut Context<Self>) {
        if let Some((gid, dev)) = self.editing_profile() {
            self.edit_profile(
                &gid,
                &dev,
                |p| match action {
                    "dpi" => p.dpi = value.as_f64(),
                    "pollingRate" => p.polling = value.as_u64().map(|n| n as u32),
                    "liftOff" => p.lod = value.as_str().map(str::to_string),
                    _ => p.surface = value.as_str().map(str::to_string),
                },
                cx,
            );
            return;
        }
        if self.blocked_by_profile(cx) {
            return;
        }
        if self.settings.instant_apply {
            self.write_setting(action, value, cx);
            return;
        }
        let st = &mut self.devices.staged;
        match action {
            "dpi" => st.dpi = value.as_f64(),
            "pollingRate" => st.polling = value.as_u64().map(|n| n as u32),
            "liftOff" => st.lod = value.as_str().map(str::to_string),
            _ => st.surface = value.as_str().map(str::to_string),
        }
        cx.notify();
    }

    /// Opens one device, finds the driver that answers and reads its status.
    pub(super) fn connect_tile(&mut self, key: &str, quiet: bool, cx: &mut Context<Self>) {
        if let Some(attempt) = self.connect_task(key, quiet, cx) {
            attempt.detach();
        }
    }

    /// The same, as a task saying whether the device answered; none if there is
    /// nothing to do. Dropping the task cancels it.
    pub(super) fn connect_task(&mut self, key: &str, quiet: bool, cx: &mut Context<Self>) -> Option<Task<bool>> {
        let index = self.devices.tiles.iter().position(|t| t.key == key)?;
        if matches!(self.devices.tiles[index].status, TileStatus::Connecting) {
            return None;
        }
        // A refresh after a write keeps showing the old readout until the new
        // one lands, so the page does not flash "Connecting…".
        if !quiet {
            self.devices.tiles[index].status = TileStatus::Connecting;
        }
        self.devices.selected = index;
        cx.notify();
        let service = self.hid_service();
        service.set_prefs(self.settings.link_left_right);
        let key = key.to_string();
        Some(cx.spawn(async move |view, cx| {
            let read_since = std::time::Instant::now();
            let connected = service.connect(&key).await;
            let answered = matches!(connected, Ok(Ok(_)));
            let mut new_name = None;
            let mut restore_tartarus_light: Option<serde_json::Value> = None;
            let _ = view.update(cx, |v: &mut Self, cx| {
                let mut connected_now = None;
                let custom_name = v.settings.device_overrides.get(&key).and_then(|o| o.name.clone());
                let tartarus_owned = v.game_owns(&key);
                let Some(tile) = v.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
                match connected {
                    Ok(Ok(device)) => {
                        if let Some(name) = super::reconnect::changed_name(&device.status, &tile.default_name) {
                            tile.default_name = name.to_string();
                            tile.name = custom_name.unwrap_or_else(|| name.to_string());
                            new_name = Some(tile.default_name.clone());
                        }
                        tile.brand = device.brand.clone();
                        tile.display_brand = device.display_brand.clone().filter(|b| !b.is_empty()).unwrap_or_else(|| device.brand.clone());
                        connected_now = Some(device.status.clone());
                        let mut readout = DeviceReadout::from_status(
                            &device.status,
                            device.controls.clone(),
                            device.tabs.clone().unwrap_or_default(),
                        );
                        if let TileStatus::Connected(shown) = &tile.status {
                            readout.keep_newer_charge(shown, read_since);
                        }
                        if tile.is_tartarus() {
                            if let Some(saved) = crate::tartarus::global().desktop_lighting() {
                                // Always keep Overview's readout showing saved desktop lighting
                                // (even while a game profile owns the physical keypad), and only
                                // push the physical restore write when no game owns the device.
                                patch_lighting(&mut readout.tabs, &saved);
                                if !tartarus_owned && !quiet {
                                    restore_tartarus_light = Some(saved);
                                }
                            }
                            cx.background_executor()
                                .spawn(async { crate::tartarus::global().start_if_enabled() })
                                .detach();
                        }
                        if let Some(note) = readout.status_banner_text() {
                            crate::logging::log(&format!(
                                "[device] {} ({}) {} (settingsReady={}): {}",
                                tile.name, tile.brand,
                                if readout.settings_ready { "device notice" } else { "settings unavailable" },
                                readout.settings_ready, note
                            ));
                        }
                        tile.status = TileStatus::Connected(readout);
                    }
                    Ok(Err(error)) => {
                        if error.to_ascii_lowercase().contains("is not a mouse") {
                            crate::logging::log(&format!(
                                "[device] hiding non-mouse interface {key}: {error}"
                            ));
                            v.devices.ignored_keys.insert(key.clone());
                            if error.contains("Receiver") {
                                v.retry_receiver(key.clone(), cx);
                            }
                            let keep = v.selected_key();
                            v.devices.tiles.retain(|t| t.key != key);
                            v.reselect(keep);
                            if v.devices.open.as_deref() == Some(key.as_str()) {
                                v.close_device();
                            }
                            v.refresh_presence(cx);
                            cx.notify();
                            if error.contains(KEYBOARD_RESCAN) {
                                v.scan_devices(cx);
                            }
                            return;
                        }
                        let sleep_timeout = asleep(tile.keyboard, &error);
                        if !(quiet && matches!(tile.status, TileStatus::Connected(_))) {
                            tile.status = TileStatus::Failed(error);
                        }
                        if sleep_timeout {
                            v.retry_sleeping(key.clone(), cx);
                        }
                    }
                    Err(_) => tile.status = TileStatus::Failed("device runtime stopped".into()),
                }
                if let Some(status) = connected_now {
                    v.remember_name(&key);
                    v.sample_battery(&key, false);
                    v.mouse_is_back(&key, cx);
                    v.sync_running_profiles(cx);
                    if matches!(v.host_tries.get(&key), Some(host_reapply::HostTry::Failed(_))) {
                        v.host_tries.remove(&key);
                    }
                    v.reapply_host(&key, Some(&status), cx);
                }
                v.refresh_presence(cx);
                cx.notify();
            });
            if let Some(saved_light) = restore_tartarus_light {
                let still_desktop = view.update(cx, |v: &mut Self, _| !v.game_owns(&key)).unwrap_or(false);
                if still_desktop {
                    match service.write(&key, "Razer", "lighting", saved_light.clone()).await {
                        Ok(Ok(_)) => crate::logging::log(&format!(
                            "[tartarus] restored overview lighting on connect: {}",
                            crate::tartarus::format_lighting_summary(&saved_light)
                        )),
                        Ok(Err(err)) => crate::logging::log(&format!(
                            "[tartarus] failed to restore overview lighting on connect: {err}"
                        )),
                        Err(_) => {}
                    }
                }
            }
            // Receivers share product ids, so the artwork is only knowable
            // from the name the mouse itself reports.
            if let Some(name) = new_name {
                Self::load_art(&service, &key, &name, &view, cx).await;
            }
            answered
        }))
    }

    /// Every connected mouse (and Razer Tartarus V2 keypad) with its readout,
    /// in list order. Standard keyboards are left out.
    pub(super) fn connected_devices(&self) -> Vec<(String, &DeviceReadout)> {
        self.devices
            .tiles
            .iter()
            .filter(|t| !t.keyboard || t.is_tartarus())
            .filter_map(|t| match &t.status {
                TileStatus::Connected(r) => Some((t.key.clone(), r)),
                _ => None,
            })
            .collect()
    }

    /// Every connected device (mice and wireless keyboards) with its readout,
    /// used by battery sampling, periodic refresh, and battery alerts.
    pub(super) fn connected_battery_devices(&self) -> Vec<(String, &DeviceReadout)> {
        self.devices
            .tiles
            .iter()
            .filter_map(|t| match &t.status {
                TileStatus::Connected(r) => Some((t.key.clone(), r)),
                _ => None,
            })
            .collect()
    }
}

/// A mouse sharing a receiver function with a connected keyboard must still be
/// probed so it recovers when it wakes, and an independent second receiver of
/// the same VID:PID must also keep probing. Wait only for a phantom mouse
/// candidate on a keyboard function while another mouse of the same VID:PID
/// already answers.
///
/// `tiles` is `(key, is_keyboard, is_connected)`.
fn should_wait_receiver_retry(key: &str, tiles: &[(&str, bool, bool)]) -> bool {
    let base = key.split(['#', '/']).next().unwrap_or(key);
    let keyboard_key = format!("{key}/keyboard");
    let has_keyboard_on_this_key = tiles
        .iter()
        .any(|&(k, keyboard, connected)| keyboard && connected && k == keyboard_key);
    if !has_keyboard_on_this_key {
        return false;
    }
    tiles.iter().any(|&(k, keyboard, connected)| {
        !keyboard && connected && k != key && k.split(['#', '/']).next() == Some(base)
    })
}

/// True when a write failed at the transport/open layer (timeout, USB
/// disconnect, vanished interface) rather than a device-level rejection.
/// Following such a failure with a `read_back` `connect()` only stacks
/// another full open timeout on top of an already-unreachable device (#85).
pub(super) fn is_transport_failure(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("timed out")
        || lower.contains("disconnected")
        || lower.contains("not connected")
        || lower.contains("no matching hid")
        || lower.contains("unknown interface")
        || lower.contains("no such device")
        || lower.contains("cannot find the file")
        || lower.contains("path specified")
        || lower.contains("0x000003e5")
        || lower.contains("overlapped i/o")
        || lower.contains("runtime stopped")
}

/// Display form of a stored `TileStatus::Failed` error. Stored errors stay
/// in English so classification (`is_sleep_timeout_error`) is
/// language-independent; the one wrapper this app adds itself is
/// translated here, at render time.
pub(super) fn display_failed_error(error: &str) -> String {
    match error.strip_prefix("The mouse did not answer: ") {
        Some(rest) => crate::i18n::tf("The mouse did not answer: {error}", &[("error", rest)]),
        None => error.to_string(),
    }
}

/// True when a connect/read error indicates a wireless mouse is asleep or out
/// of range rather than physically gone (e.g. Razer receiver `status 0x04`
/// timeout, Logitech "asleep" / "out of range", or "did not answer").
pub(super) fn is_sleep_timeout_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("status 0x04")
        || lower.contains("asleep")
        || lower.contains("out of range")
        || lower.contains("did not answer")
}

pub(super) fn is_via_error(error: &str) -> bool {
    [
        "Keyboard did not answer VIA command 0x",
        "The keyboard does not implement VIA command 0x",
        "Keyboard disconnected.",
        "Not a VIA raw HID interface.",
    ]
    .iter()
    .any(|text| error.contains(text))
}

pub(super) fn asleep(keyboard: bool, error: &str) -> bool {
    is_sleep_timeout_error(error) && !(keyboard && is_via_error(error))
}

fn writes_into_profile(action: &str, writable: bool, mode: Option<&str>, none_stored: bool) -> bool {
    matches!(action, "dpi" | "pollingRate" | "liftOff") && writable && mode == Some("Onboard") && !none_stored
}

fn confirms_its_tabs(id: &str, applied: &serde_json::Value) -> bool {
    id.starts_with("logi.keyboard.")
        || id.starts_with("via.")
        || (["mchose.kb.", "razer.kb.", "keychron.kb.", "steelseries.kb.", "wooting.kb.", "irok.kb."]
            .iter()
            .any(|prefix| id.starts_with(prefix))
            && applied.get("tabs").is_some())
}

fn changes_other_tabs(id: &str) -> bool {
    matches!(
        id,
        "mchose.kb.profile" | "mchose.kb.newprofile" | "mchose.kb.loadprofile"
            | "kb.shared.profile" | "keychron.kb.clear" | "steelseries.kb.slot"
            | "wooting.kb.default.actuation" | "wooting.kb.default.rt" | "wooting.kb.default.rtSensitivity"
            | "irok.kb.factoryReset" | "irok.kb.fnReset" | "irok.kb.adv.spec"
    )
}

/// What a live setting is called in a "saved" message.
fn setting_name(action: &str) -> &'static str {
    crate::i18n::t(match action {
        "dpi" => "DPI",
        "pollingRate" => "Polling rate",
        "liftOff" => "Lift-off distance",
        "surface" => "Surface mode",
        "lighting" => "Lighting",
        _ => "Setting",
    })
}

fn light_pending_key(key: &str, zone: Option<&str>) -> String {
    format!("{key}\n{}", zone.unwrap_or(""))
}

fn resolved_light_pending_key(key: &str, zone: Option<&str>, first_zone: Option<&str>) -> String {
    light_pending_key(key, zone.or(first_zone))
}

fn is_all_zones_scope(zone: &str) -> bool {
    zone == super::controls::ALL_ZONES || zone.eq_ignore_ascii_case("All zones")
}

fn patch_lighting(tabs: &mut crate::hid::Tabs, applied: &serde_json::Value) {
    // The written zone, every zone for ALL_ZONES, or the only one.
    // ALL_ZONES skips zones without the effect, so they keep their values.
    let zone = applied.get("zone").and_then(|v| v.as_str());
    let mode = applied.get("mode").and_then(|v| v.as_str());
    let hit = |l: &crate::hid::LightingSpec| {
        zone.is_none_or(|zone| is_all_zones_scope(zone) || l.zone.as_deref() == Some(zone))
            && mode.is_none_or(|m| l.modes.iter().any(|x| x == m))
    };
    let first_hit = tabs.lighting.as_ref().is_some_and(|l| hit(l));
    for l in tabs.lighting_zones.iter_mut().filter(|l| hit(l)).chain(tabs.lighting.as_mut().filter(|_| first_hit)) {
        l.brightness = applied.get("brightness").and_then(|v| v.as_f64()).or_else(|| l.kept_brightness());
        if let Some(mode) = mode {
            l.mode = Some(mode.to_string());
        }
        l.color = applied.get("color").and_then(|v| v.as_str()).map(str::to_string).or_else(|| l.color.take());
        l.color2 = applied.get("color2").and_then(|v| v.as_str()).map(str::to_string).or_else(|| l.color2.take());
        l.speed = applied.get("speed").and_then(|v| v.as_f64()).or(l.speed);
    }
}

/// Returns the latest pending payload that applies to `(device_key, zone)`
/// plus the latest pending brightness from an applicable write: the same zone,
/// or an all-zones write whose mode is supported by `target_modes`, matching
/// `writeLighting` and `patch_readout`. Later writes win over earlier ones, so
/// a named-zone brightness edit after an all-zones effect change keeps that
/// effect's mode/colors/speed. Does not leak a single named zone into an
/// all-zones edit or onto unrelated named zones.
/// `entries` is in chronological order (in-flight write first, then queued writes).
fn pending_lighting_for<'a>(
    entries: &[(String, &'a serde_json::Value)],
    device_key: &str,
    zone: Option<&str>,
    target_modes: &[String],
) -> (Option<&'a serde_json::Value>, Option<f64>) {
    let target_zone = zone.unwrap_or("");
    let target_is_all = is_all_zones_scope(target_zone);
    let prefix = format!("{device_key}\n");
    let applies = |other_zone: &str, val: &serde_json::Value| -> bool {
        if other_zone == target_zone {
            return true;
        }
        if target_is_all || !is_all_zones_scope(other_zone) {
            return false;
        }
        let pending_mode = val.get("mode").and_then(|v| v.as_str());
        pending_mode.is_none_or(|m| target_modes.iter().any(|x| x == m))
    };
    let pending = entries.iter().rev().find_map(|(k, val)| {
        let other_zone = k.strip_prefix(&prefix)?;
        applies(other_zone, val).then_some(*val)
    });
    let brightness = entries.iter().rev().find_map(|(k, val)| {
        let other_zone = k.strip_prefix(&prefix)?;
        if !applies(other_zone, val) {
            return None;
        }
        val.get("brightness").and_then(|v| v.as_f64())
    });
    (pending, brightness)
}

fn rekey_in_flight_light(
    writing: &mut Option<(String, serde_json::Value)>,
    from: &str,
    to: &str,
    to_first: Option<&str>,
) {
    let Some((current, _)) = writing.as_mut() else { return };
    let prefix = format!("{from}\n");
    let Some(zone) = current.strip_prefix(&prefix) else { return };
    let mapped_zone = if zone.is_empty() || to_first.is_none() { to_first } else { Some(zone) };
    *current = light_pending_key(to, mapped_zone);
}

/// Builds the lighting payload from staged edits over the last requested
/// payload while its write is still in flight, falling back to the readout,
/// except for the brightness of all zones.
fn merge_lighting_payload(
    zone: Option<String>,
    staged: &LightEdit,
    pending: Option<&serde_json::Value>,
    pending_brightness: Option<f64>,
    spec: &crate::hid::LightingSpec,
) -> serde_json::Value {
    let field = |name: &str| pending.and_then(|p| p.get(name)).filter(|v| !v.is_null());
    let text = |name: &str| field(name).and_then(|v| v.as_str()).map(str::to_string);
    let number = |name: &str| field(name).and_then(|v| v.as_f64());
    let kept = spec.kept_brightness().filter(|_| zone.as_deref() != Some(super::controls::ALL_ZONES));
    serde_json::json!({
        "zone": zone,
        "mode": staged.mode.clone().or_else(|| text("mode")).or_else(|| spec.mode.clone()),
        "color": staged.color.clone().or_else(|| text("color")).or_else(|| spec.color.clone()),
        "color2": staged.color2.clone().or_else(|| text("color2")).or_else(|| spec.color2.clone()),
        "speed": staged.speed.or_else(|| number("speed")).or(spec.speed),
        "brightness": staged.brightness.or(pending_brightness).or_else(|| number("brightness")).or(kept),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        asleep, changes_other_tabs, confirms_its_tabs, is_sleep_timeout_error, is_transport_failure,
        light_pending_key, merge_lighting_payload, patch_lighting, pending_lighting_for,
        rekey_in_flight_light, resolved_light_pending_key, should_wait_receiver_retry, writes_into_profile,
    };

    #[test]
    fn default_zone_and_named_first_zone_share_the_pending_key() {
        assert_eq!(
            resolved_light_pending_key("mouse", None, Some("front")),
            resolved_light_pending_key("mouse", Some("front"), Some("front")),
        );
    }

    #[test]
    fn a_color_edit_keeps_the_brightness_still_being_written() {
        let spec: crate::hid::LightingSpec = serde_json::from_str(
            r##"{"modes":["Off","Static"],"mode":"Static","color":"#ff0000","brightness":100}"##,
        )
        .unwrap();
        let pending = serde_json::json!({
            "zone": null, "mode": "Static", "color": "#ff0000", "color2": null,
            "speed": null, "brightness": 33,
        });
        let staged = super::LightEdit { color: Some("#00ff00".to_string()), ..Default::default() };
        let merged = merge_lighting_payload(None, &staged, Some(&pending), Some(33.0), &spec);
        assert_eq!(merged["color"], "#00ff00");
        assert_eq!(merged["brightness"], 33.0);
        assert_eq!(merged["mode"], "Static");
    }

    #[test]
    fn pending_brightness_applies_only_to_targeted_zones() {
        let static_modes = vec!["Off".to_string(), "Static".to_string()];
        let spectrum_only = vec!["Off".to_string(), "Spectrum".to_string()];
        let front = serde_json::json!({ "zone": "front", "mode": "Static", "brightness": 33 });
        let all = serde_json::json!({ "zone": "*", "mode": "Static", "brightness": 66 });
        let entries = vec![(light_pending_key("mouse", Some("front")), &front)];
        // A single named zone's pending brightness stays scoped to that zone.
        assert_eq!(pending_lighting_for(&entries, "mouse", Some("front"), &static_modes).1, Some(33.0));
        assert_eq!(pending_lighting_for(&entries, "mouse", Some("*"), &static_modes).1, None);
        assert_eq!(pending_lighting_for(&entries, "mouse", Some("logo"), &static_modes).1, None);

        // An all-zones Static write applies to zones that support Static, and skips Spectrum-only zones.
        let both = vec![
            (light_pending_key("mouse", Some("front")), &front),
            (light_pending_key("mouse", Some("*")), &all),
        ];
        assert_eq!(pending_lighting_for(&both, "mouse", Some("front"), &static_modes).1, Some(66.0));
        assert_eq!(pending_lighting_for(&both, "mouse", Some("logo"), &static_modes).1, Some(66.0));
        assert_eq!(pending_lighting_for(&both, "mouse", Some("logo"), &spectrum_only).1, None);
    }

    #[test]
    fn pending_all_zones_effect_applies_to_a_later_named_zone_edit() {
        let static_modes = vec!["Off".to_string(), "Static".to_string()];
        let all = serde_json::json!({
            "zone": "*", "mode": "Static", "color": "#0000ff", "color2": null,
            "speed": null, "brightness": 66,
        });
        let entries = vec![(light_pending_key("mouse", Some("*")), &all)];
        let (pending, brightness) = pending_lighting_for(&entries, "mouse", Some("front"), &static_modes);
        let pending = pending.expect("all-zones effect applies to the named zone");
        assert_eq!(pending.get("mode").and_then(|v| v.as_str()), Some("Static"));
        assert_eq!(pending.get("color").and_then(|v| v.as_str()), Some("#0000ff"));
        assert_eq!(brightness, Some(66.0));

        let spec: crate::hid::LightingSpec = serde_json::from_str(
            r##"{"modes":["Off","Static"],"mode":"Spectrum","color":"#ff0000","brightness":100}"##,
        )
        .unwrap();
        let staged = super::LightEdit { brightness: Some(33.0), ..Default::default() };
        let merged = merge_lighting_payload(Some("front".to_string()), &staged, Some(pending), brightness, &spec);
        assert_eq!(merged["mode"], "Static");
        assert_eq!(merged["color"], "#0000ff");
        assert_eq!(merged["brightness"], 33.0);

        // A named zone's pending effect never leaks back into an all-zones edit.
        let front = serde_json::json!({ "zone": "front", "mode": "Static", "brightness": 33 });
        let named_entries = vec![(light_pending_key("mouse", Some("front")), &front)];
        let (pending, brightness) = pending_lighting_for(&named_entries, "mouse", Some("*"), &static_modes);
        assert!(pending.is_none());
        assert_eq!(brightness, None);
    }

    #[test]
    fn twin_handoff_rekeys_in_flight_single_and_multi_zone_lighting() {
        let static_modes = vec!["Off".to_string(), "Static".to_string()];
        let payload = serde_json::json!({ "zone": null, "mode": "Static", "brightness": 33 });
        let mut writing = Some((light_pending_key("wireless", None), payload.clone()));
        rekey_in_flight_light(&mut writing, "wireless", "wired", Some("front"));
        let (key, val) = writing.as_ref().unwrap();
        assert_eq!(key, "wired\nfront");
        let entries = vec![(key.clone(), val)];
        assert_eq!(pending_lighting_for(&entries, "wired", Some("front"), &static_modes).1, Some(33.0));

        // Named-zone source -> single-zone destination maps to the unset destination key.
        let mut named = Some((light_pending_key("wired", Some("front")), payload));
        rekey_in_flight_light(&mut named, "wired", "wireless", None);
        assert_eq!(named.as_ref().map(|(k, _)| k.as_str()), Some("wireless\n"));
    }

    #[test]
    fn receiver_retry_waits_only_for_keyboard_function_with_sibling_mouse() {
        // Multi-function receiver: keyboard on fam2, mouse already connected on fam1 -> wait.
        let split = [
            ("046d:c547#fam1", false, true),
            ("046d:c547#fam2/keyboard", true, true),
        ];
        assert!(should_wait_receiver_retry("046d:c547#fam2", &split));

        // Shared single-function receiver: keyboard connected, no sibling mouse -> keep probing.
        let shared = [("046d:c547/keyboard", true, true)];
        assert!(!should_wait_receiver_retry("046d:c547", &shared));

        // Two independent receivers of the same VID:PID, no keyboard on the sleeping one -> keep probing.
        let two_mice = [("046d:c547#fam1", false, true)];
        assert!(!should_wait_receiver_retry("046d:c547#fam2", &two_mice));
    }

    #[test]
    fn a_live_write_on_an_onboard_mouse_with_no_stored_profiles_is_not_a_profile_write() {
        assert!(writes_into_profile("dpi", true, Some("Onboard"), false));
        assert!(writes_into_profile("liftOff", true, Some("Onboard"), false));
        assert!(!writes_into_profile("dpi", true, Some("Onboard"), true));
        assert!(!writes_into_profile("pollingRate", true, Some("Onboard"), true));
        assert!(!writes_into_profile("dpi", false, Some("Onboard"), false));
        assert!(!writes_into_profile("dpi", true, Some("Host"), false));
        assert!(!writes_into_profile("surface", true, Some("Onboard"), false));
    }

    #[test]
    fn a_keyboard_write_that_returns_its_tabs_is_not_compared_with_what_was_sent() {
        let tabs = serde_json::json!({ "tabs": {} });
        for id in ["irok.kb.calibrate", "irok.kb.fnReset", "irok.kb.adv.spec", "irok.kb.macro.0", "mchose.kb.calibrate", "wooting.kb.default.rt"] {
            assert!(confirms_its_tabs(id, &tabs), "{id}");
            assert!(!confirms_its_tabs(id, &serde_json::json!({})), "{id}");
        }
        assert!(confirms_its_tabs("via.file.save", &serde_json::json!({})));
        assert!(!confirms_its_tabs("kb.shared.brightness", &tabs));
    }

    #[test]
    fn a_reset_or_a_new_binding_makes_the_other_keyboard_tabs_read_again() {
        for id in ["irok.kb.factoryReset", "irok.kb.fnReset", "irok.kb.adv.spec", "mchose.kb.profile", "keychron.kb.clear"] {
            assert!(changes_other_tabs(id), "{id}");
        }
        for id in ["irok.kb.rate", "irok.kb.macro.0", "irok.kb.calibrate", "mchose.kb.calibrate"] {
            assert!(!changes_other_tabs(id), "{id}");
        }
    }

    #[test]
    fn recognizes_wireless_sleep_timeouts() {
        assert!(is_sleep_timeout_error("Class 0x00 command 0x81 returned status 0x04"));
        assert!(is_sleep_timeout_error("Mouse is asleep or out of range"));
        assert!(is_sleep_timeout_error("The mouse did not answer. Move it or click a button."));
        assert!(!is_sleep_timeout_error("HidD_SetFeature: (0x00000001) Incorrect function."));
    }

    #[test]
    fn only_a_via_keyboard_that_does_not_answer_is_not_asleep() {
        assert!(!asleep(true, "Keyboard did not answer VIA command 0x2."));
        assert!(asleep(true, "The Logitech keyboard is switched off or out of range."));
        assert!(asleep(true, "The Logitech keyboard did not answer feature 0x5 function 0x1."));
        assert!(asleep(true, "Class 0x00 command 0x81 returned status 0x04"));
        assert!(asleep(false, "The mouse did not answer. Move it or click a button."));
        assert!(asleep(false, "Class 0x00 command 0x81 returned status 0x04"));
    }

    #[test]
    fn recognizes_transport_failures_that_should_skip_read_back() {
        assert!(is_transport_failure("LogitechHidppClient.open() timed out after 3000ms"));
        assert!(is_transport_failure("No matching HID interface is currently connected."));
        assert!(is_transport_failure("Unknown interface 046d:c09d; list candidates first."));
        assert!(is_transport_failure("open_device: (0x00000002) The system cannot find the file specified"));
        assert!(is_transport_failure(
            "hidapi error: hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress."
        ));
        assert!(!is_transport_failure("HID++ 2.0 ERROR: value out of range"));
    }

    fn split_mouse(key: &str, separate: bool) -> super::Tile {
        let mut tile = super::Tile::test_mouse(key, None);
        let super::TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
        r.separate_axes = separate;
        tile
    }

    #[test]
    fn a_game_profile_leaves_out_what_is_unsaved_on_the_mouse_page() {
        let mut view = super::AppView::new();
        view.devices.tiles = vec![split_mouse("a", true)];
        (view.devices.staged.dpi, view.devices.staged.dpi_y) = (Some(900.0), Some(1100.0));
        view.devices.write_error = Some("no".into());
        assert_eq!(view.unsaved_dpi(), (Some(900.0), Some(1100.0)));
        assert!(view.page_error().is_some());
        view.devices.dpi_pending = Some(950.0);
        assert_eq!(view.unsaved_dpi(), (Some(950.0), Some(1100.0)));
        view.page = super::Page::Games;
        view.profile_editor = Some("one".into());
        assert_eq!(view.unsaved_dpi(), (None, None));
        assert!(view.page_error().is_none());
    }

    #[test]
    fn a_stage_takes_a_linked_y_only_where_the_mouse_has_one() {
        use super::{AppView, DeviceReadout, Tile, TileStatus};
        let staged = |key: &str, axes: serde_json::Value| {
            let controls: Vec<_> = axes.as_array().unwrap().iter()
                .map(|c| serde_json::json!({ "id": format!("perf.stage.{}", c[0].as_str().unwrap()), "kind": "number", "label": "Stage 1", "current": c[1] }))
                .collect();
            let tabs = serde_json::from_value(serde_json::json!({ "performance": [{ "title": "DPI stages", "controls": controls }] })).unwrap();
            let mut tile = Tile::test_mouse(key, None);
            tile.status = TileStatus::Connected(DeviceReadout::from_status(&serde_json::json!({}), None, tabs));
            tile
        };
        let mut view = AppView::new();
        view.devices.tiles = vec![
            staged("both", serde_json::json!([["x.0", 800], ["y.0", 800], ["x.1", 1600], ["y.1", 1700]])),
            staged("one", serde_json::json!([["x.0", 800], ["x.1", 1600]])),
        ];
        assert_eq!(view.linked_y("perf.stage.x.0").as_deref(), Some("perf.stage.y.0"));
        assert_eq!(view.linked_y("perf.stage.x.1"), None);
        assert_eq!(view.linked_y("perf.stage.y.0"), None);
        assert_eq!(view.linked_y("perf.dpiStage"), None);
        assert_eq!(view.control_name("both", "perf.stage.both.0"), view.control_name("both", "perf.stage.x.0"));
        view.devices.unlinked_axes = true;
        assert_eq!(view.linked_y("perf.stage.x.0"), None);
        view.devices.unlinked_axes = false;
        view.devices.selected = 1;
        assert_eq!(view.linked_y("perf.stage.x.0"), None);
    }

    #[test]
    fn only_a_mouse_with_two_axes_gets_a_separate_y() {
        let mut view = super::AppView::new();
        view.devices.tiles = vec![split_mouse("a", true), split_mouse("b", false)];
        assert!(!view.splits_axes());
        view.devices.unlinked_axes = true;
        assert!(view.splits_axes());
        view.devices.selected = 1;
        assert!(!view.splits_axes());
    }

    #[test]
    fn closing_a_mouse_drops_its_unsaved_changes() {
        let mut view = super::AppView::new();
        view.devices.open = Some("a".into());
        view.devices.staged.polling = Some(500);
        view.devices.write_error = Some("no".into());
        view.close_device();
        assert!(view.devices.open.is_none() && view.devices.staged.is_empty() && view.devices.write_error.is_none());
    }

    #[test]
    fn only_applied_changes_are_still_written_after_closing_the_mouse() {
        use super::{AppView, Queued, Tile};
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None), Tile::test_mouse("b", None)];
        view.devices.open = Some("a".into());
        view.devices.staged.polling = Some(500);
        let staged = view.devices.staged.clone();
        let apply = |staged| Queued::Apply { key: "a".into(), staged, light: None, left: false };
        view.queue(apply(staged.clone()));
        view.devices.staged.polling = Some(1000);
        view.drop_unsaved();
        assert_eq!(view.devices.staged.polling, Some(1000));
        view.revert_staged();
        assert!(view.devices.queued.is_empty() && view.devices.staged.is_empty());
        view.queue(apply(staged.clone()));
        view.devices.staged.polling = Some(1000);
        view.close_device();
        assert!(view.devices.staged.is_empty());
        assert!(matches!(view.devices.queued.as_slice(), [Queued::Apply { staged, left: true, .. }] if staged.polling == Some(500)));
        view.devices.open = Some("a".into());
        view.queue(apply(staged));
        view.revert_staged();
        assert!(matches!(view.devices.queued.as_slice(), [Queued::Apply { left: true, .. }]));
    }

    #[test]
    fn a_failed_write_only_drops_what_waits_for_its_own_mouse() {
        use super::{AppView, Queued, Staged};
        let mut view = AppView::new();
        for key in ["a", "b"] {
            let staged = Staged { polling: Some(500), ..Staged::default() };
            view.queue(Queued::Apply { key: key.into(), staged, light: None, left: true });
        }
        view.drop_waiting("b");
        assert!(matches!(view.devices.queued.as_slice(), [Queued::Apply { key, .. }] if key == "a"));
    }

    #[test]
    fn applying_twice_writes_once() {
        use super::{AppView, Queued, Staged};
        let mut view = AppView::new();
        let first = Staged { polling: Some(500), ..Staged::default() };
        let newer = Staged { polling: Some(1000), ..Staged::default() };
        let apply = |staged| Queued::Apply { key: "a".into(), staged, light: None, left: true };
        for (staged, waiting) in [(first.clone(), 0), (newer, 1)] {
            view.queue(apply(staged));
            view.drop_repeated_apply("a", &first, &None);
            assert_eq!(view.devices.queued.len(), waiting);
        }
        view.devices.queued.clear();
        view.queue(Queued::Setting { key: "a".into(), action: "pollingRate", value: serde_json::json!(1000) });
        view.queue(apply(first.clone()));
        view.drop_repeated_apply("a", &first, &None);
        assert_eq!(view.devices.queued.len(), 2);
    }

    #[test]
    fn a_newer_sensitivity_keeps_both_axes_after_an_older_one_is_written() {
        use super::Staged;
        let pair = |x: f64, y: Option<f64>| Staged { dpi: Some(x), dpi_y: y, ..Staged::default() };
        let done = pair(800.0, Some(1600.0));
        for (x, y, left) in [(900.0, Some(1600.0), true), (800.0, None, true), (800.0, Some(1600.0), false)] {
            let mut staged = pair(x, y);
            staged.clear_written(&done);
            assert_eq!(staged == pair(x, y), left);
            assert_eq!(staged.is_empty(), !left);
        }
    }

    #[test]
    fn an_applied_colour_stays_on_its_zone() {
        use super::{AppView, Tile, TileStatus};
        let zone = |name: &str| -> crate::hid::LightingSpec { serde_json::from_value(serde_json::json!({ "zone": name, "mode": "static", "modes": [] })).unwrap() };
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None)];
        let TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
        r.tabs.lighting = Some(zone("logo"));
        r.tabs.lighting_zones = vec![zone("logo"), zone("wheel")];
        assert_eq!(view.staged_lighting(), None);
        view.devices.light_zone = Some("logo".into());
        view.devices.staged.light.color = Some("#ff0000".into());
        let light = view.staged_lighting().unwrap();
        assert_eq!((light["zone"].as_str(), light["color"].as_str()), (Some("logo"), Some("#ff0000")));
        view.devices.light_zone = None;
        let light = view.staged_lighting().unwrap();
        assert_eq!(light["zone"].as_str(), Some("logo"));
        assert_eq!(light["zone"].as_str(), view.resolved_light_zone("a").as_deref());
    }

    fn light(value: serde_json::Value) -> crate::hid::LightingSpec {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_color_for_all_zones_brings_no_brightness_of_the_first_zone() {
        let spec = light(serde_json::json!({ "modes": ["Off", "Static"], "mode": "Static", "brightness": 100 }));
        let red = super::LightEdit { color: Some("#ff0000".into()), ..Default::default() };
        let sent = |zone: &str, staged: &super::LightEdit, pending| {
            merge_lighting_payload(Some(zone.into()), staged, None, pending, &spec)["brightness"].as_f64()
        };
        assert_eq!(sent("*", &red, None), None);
        assert_eq!(sent("*", &red, Some(33.0)), Some(33.0));
        assert_eq!(sent("*", &super::LightEdit { brightness: Some(50.0), ..red.clone() }, Some(33.0)), Some(50.0));
        assert_eq!(sent("Logo", &red, None), Some(100.0));
    }

    #[test]
    fn an_effect_picked_while_the_light_is_off_does_not_send_its_zero_brightness() {
        let sent = |mode: &str| {
            let spec = light(serde_json::json!({ "modes": ["Off", "Static"], "mode": mode, "brightness": 0 }));
            let staged = super::LightEdit { mode: Some("Static".into()), ..Default::default() };
            merge_lighting_payload(None, &staged, None, None, &spec)["brightness"].as_f64()
        };
        assert_eq!(sent("Off"), None);
        assert_eq!(sent("Static"), Some(0.0));
    }

    #[test]
    fn a_write_for_all_zones_leaves_each_zone_its_brightness_unless_it_sets_one() {
        let zone = |name: &str, mode: &str, level: u8| {
            light(serde_json::json!({ "zone": name, "modes": ["Off", "Static"], "mode": mode, "brightness": level, "writeOnly": name == "Side" }))
        };
        let mut tabs = crate::hid::Tabs {
            lighting: Some(zone("Logo", "Static", 20)),
            lighting_zones: vec![zone("Logo", "Static", 20), zone("Wheel", "Static", 100), zone("Side", "Off", 0)],
            ..Default::default()
        };
        let levels = |tabs: &crate::hid::Tabs| tabs.lighting_zones.iter().map(|l| l.brightness).collect::<Vec<_>>();
        patch_lighting(&mut tabs, &serde_json::json!({ "zone": "*", "mode": "Static", "color": "#ff0000", "brightness": null }));
        assert_eq!(levels(&tabs), [Some(20.0), Some(100.0), None]);
        assert!(tabs.lighting_zones.iter().all(|l| l.mode.as_deref() == Some("Static") && l.color.as_deref() == Some("#ff0000")));
        patch_lighting(&mut tabs, &serde_json::json!({ "zone": "Wheel", "mode": "Static", "brightness": 66 }));
        assert_eq!(levels(&tabs), [Some(20.0), Some(66.0), None]);
        patch_lighting(&mut tabs, &serde_json::json!({ "zone": "All zones", "mode": "Static", "brightness": 33 }));
        assert_eq!(levels(&tabs), [Some(33.0); 3]);
        assert_eq!(tabs.lighting.unwrap().brightness, Some(33.0));
    }

    #[test]
    fn a_zone_picked_on_one_mouse_is_not_written_on_another() {
        use super::{AppView, Tile, TileStatus};
        let zone = |name: &str| light(serde_json::json!({ "zone": name, "mode": "Static", "modes": ["Static"] }));
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", Some(zone("Logo"))), Tile::test_mouse("b", Some(zone("Mouse")))];
        let TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
        r.tabs.lighting_zones = vec![zone("Logo"), zone("Wheel")];
        view.devices.staged.light.color = Some("#ff0000".into());
        for (selected, picked, written) in [
            (0, "Wheel", Some("Wheel")),
            (0, "*", Some("*")),
            (0, "LED 2", Some("Logo")),
            (1, "LED 2", None),
            (1, "*", None),
        ] {
            (view.devices.selected, view.devices.light_zone) = (selected, Some(picked.into()));
            assert_eq!(view.staged_lighting().unwrap()["zone"].as_str(), written, "{picked} on {selected}");
        }
        let TileStatus::Connected(r) = &mut view.devices.tiles[1].status else { unreachable!() };
        r.tabs.lighting_zones = vec![zone("All zones"), zone("Mouse")];
        assert_eq!(view.light_zone(), None);
    }

    #[test]
    fn linking_the_axes_replaces_a_y_value_that_is_not_written_yet() {
        let mut view = super::AppView::new();
        assert_eq!(view.relinked_dpi(800.0, 800.0), None);
        assert_eq!(view.relinked_dpi(800.0, 1600.0), Some(800.0));
        view.devices.dpi_pending = Some(800.0);
        view.devices.dpi_pending_y = Some(1600.0);
        assert_eq!(view.relinked_dpi(800.0, 800.0), Some(800.0));
        view.devices.dpi_pending = Some(1200.0);
        assert_eq!(view.relinked_dpi(800.0, 800.0), Some(1200.0));
    }
}
