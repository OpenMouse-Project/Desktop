//! Safe device writes: reporting failures, reading the mouse back afterwards,
//! and asking before risky changes (the judgements are in `crate::write_safety`).

use super::*;
use crate::write_safety::{self, same_value};
use serde_json::Value;

/// How long after the last write to read the mouse back, so a run of quick
/// edits is read once.
const SETTLE: Duration = Duration::from_millis(800);

/// The value `Devices::writing` holds while the mouse is being read back.
pub(super) const CHECKING: &str = "check";

/// A change that was written and should now be what the mouse reports.
pub(super) struct Expected {
    /// `dpi`, `pollingRate`, `liftOff`, `surface`, `lighting` or `control:<id>`.
    pub(super) action: String,
    pub(super) value: Value,
}

/// Something waiting for the user to say yes.
pub(super) struct Confirm {
    title: String,
    detail: String,
    proceed: &'static str,
    then: Pending,
}

/// An edit waiting for the device to be free. A newer edit of the same thing
/// replaces it.
pub(super) enum Queued {
    Setting { key: String, action: &'static str, value: Value },
    Control { key: String, id: String, value: Value, rescue: bool },
    Apply { key: String, staged: Staged, light: Option<Value>, left: bool },
}

impl Queued {
    pub(super) fn is_rescue(&self) -> bool {
        matches!(self, Queued::Control { rescue: true, .. })
    }

    /// What the edit changes: device, setting, and the lighting zone if any.
    fn target(&self) -> (&str, &str, &str) {
        match self {
            Queued::Setting { key, action, value } => (key, action, value.get("zone").and_then(|z| z.as_str()).unwrap_or("")),
            Queued::Control { key, id, .. } => (key, id, ""),
            Queued::Apply { key, left, .. } => (key, if *left { "left" } else { "" }, ""),
        }
    }

    pub(super) fn rekey(&mut self, from: &str, to: &str) {
        let key = match self {
            Queued::Setting { key, .. } | Queued::Control { key, .. } | Queued::Apply { key, .. } => key,
        };
        if key == from {
            *key = to.to_string();
        }
    }
}

pub(super) enum Pending {
    Control { key: String, id: String, value: Value },
    Onboard { key: String, action: &'static str, value: Value },
    ClearProfile { game: String, device: String },
    RemoveGame(String),
    KeyboardKey { key: String, row: u8, col: u8, code: u32 },
}

impl AppView {
    pub(super) fn queue(&mut self, edit: Queued) {
        self.devices.queued.retain(|waiting| waiting.target() != edit.target());
        self.devices.queued.push(edit);
    }

    pub(super) fn drop_waiting(&mut self, key: &str) {
        self.devices.queued.retain(|edit| edit.is_rescue() || edit.target().0 != key);
    }

    /// Writes the oldest waiting edit, once the device is free.
    pub(super) fn next_write(&mut self, cx: &mut Context<Self>) {
        if self.devices.writing.is_some() {
            return;
        }
        if self.devices.queued.is_empty() {
            let d = &mut self.devices;
            let mut sync = false;
            for (key, round) in d.sync_on_free.drain() {
                sync |= d.write_rounds.get(&key) == Some(&round) && d.sync_after_read.remove(&key);
            }
            if sync {
                self.resync_profiles(cx);
            }
            return;
        }
        let edit = self.devices.queued.remove(0);
        let rescue = edit.is_rescue();
        let target = self.devices.tiles.iter().position(|t| t.key == edit.target().0 && matches!(t.status, TileStatus::Connected(_)));
        if let (true, Some(index), Queued::Control { id, value, .. }) = (rescue, target, &edit) {
            if index != self.devices.selected {
                self.show_toast("Restoring the left click on the mouse the shortcut was pressed for.", false, cx);
            }
            let shown = std::mem::replace(&mut self.devices.selected, index);
            self.write_control(id.clone(), value.clone(), cx);
            self.devices.selected = shown;
            return;
        }
        if let (Some(index), Queued::Apply { staged, light, left: true, .. }) = (target, &edit) {
            let shown = std::mem::replace(&mut self.devices.selected, index);
            let error = self.devices.write_error.take();
            self.write_staged(staged.clone(), light.clone(), cx);
            self.devices.write_error = error;
            self.devices.selected = shown;
            return;
        }
        // Writes go to the selected device; an edit for another is out of date.
        if self.devices.tiles.get(self.devices.selected).map(|t| t.key.as_str()) != Some(edit.target().0) {
            crate::logging::log("[device] dropped a waiting edit for a device no longer selected");
            self.drop_unsaved();
            return self.next_write(cx);
        }
        match edit {
            Queued::Setting { action, value, .. } => self.write_setting(action, value, cx),
            Queued::Control { id, value, .. } => self.write_control(id, value, cx),
            Queued::Apply { .. } if self.devices.staged.is_empty() => self.next_write(cx),
            Queued::Apply { .. } => self.apply_staged(cx),
        }
    }

    /// Confirms a write, with a chime if wanted. Quiet while more are waiting,
    /// so a run of edits is confirmed once.
    pub(super) fn saved(&mut self, what: &str, cx: &mut Context<Self>) {
        if !self.devices.queued.is_empty() || self.light.is_dragging_light() {
            return;
        }
        let device = if self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.keyboard) { "keyboard" } else { "mouse" };
        self.show_toast(crate::i18n::tf("{what} saved to your {device}.", &[("what", crate::i18n::lookup(what).unwrap_or(what)), ("device", crate::i18n::t(device))]), false, cx);
        if self.settings.save_sound {
            crate::audio::play(crate::audio::Chime::Success);
        }
    }

    /// A control's label, for messages about it.
    pub(super) fn control_name(&self, key: &str, id: &str) -> String {
        // A whole curve is written under an id no single control has.
        if id.starts_with("mag.") {
            return crate::i18n::t("Button setting").to_string();
        }
        if id.ends_with(".curve") {
            return crate::i18n::t("Sensitivity curve").to_string();
        }
        let readout = self.devices.tiles.iter().find(|t| t.key == key).and_then(|t| match &t.status {
            TileStatus::Connected(r) => Some(r),
            _ => None,
        });
        readout
            .and_then(|r| {
                let shown = id.replacen("perf.stage.both.", "perf.stage.x.", 1);
                r.tabs.controls()
                    .find(|c| c.id == shown)
            })
            .map_or_else(|| crate::i18n::t("Setting").to_string(), |c| crate::i18n::lookup(&c.label).map(str::to_string).unwrap_or_else(|| c.label.clone()))
    }

    /// Refuses a profile switch while another change is being saved or checked.
    pub(super) fn busy(&mut self, cx: &mut Context<Self>) -> bool {
        if self.devices.writing.is_none() {
            return false;
        }
        // A slider that moved for the refused edit goes back to the real value.
        if let Some(tile) = self.devices.tiles.get(self.devices.selected) {
            let key = tile.key.clone();
            self.reset_sliders(&key);
        }
        let doing = if self.devices.writing.as_deref() == Some(CHECKING) { "checking" } else { "saving" };
        self.show_toast(crate::i18n::tf("Still {doing} the last change. Try again in a moment.", &[("doing", crate::i18n::t(doing))]), true, cx);
        true
    }

    /// What to say while the device is occupied: `writing`, or that the mouse
    /// is being read back.
    pub(super) fn progress_label(&self, writing: &'static str) -> &'static str {
        crate::i18n::t(if self.devices.writing.as_deref() == Some(CHECKING) {
            "Checking…"
        } else {
            writing
        })
    }

    /// Shows a failed write on the device's page, or as a message if the user
    /// has moved elsewhere.
    pub(super) fn write_failed(&mut self, key: &str, error: &str, cx: &mut Context<Self>) {
        self.devices.dpi_pending = None;
        self.devices.dpi_pending_y = None;
        // Later edits were made expecting this one; writing them could mislead.
        self.drop_waiting(key);
        self.drop_unsaved();
        let problem = { let p = write_safety::problem(error); crate::i18n::lookup(&p).map(str::to_string).unwrap_or(p) };
        let on_its_page = self.page == Page::Overview && self.devices.open.as_deref() == Some(key);
        if on_its_page {
            self.devices.write_error = Some(problem);
            return;
        }
        let name = self.devices.tiles.iter().find(|t| t.key == key).map(|t| t.name.clone());
        let text = match name {
            Some(name) => crate::i18n::tf("{name}: {problem}", &[("name", &name), ("problem", &problem)]),
            None => problem,
        };
        self.show_toast(text, true, cx);
    }

    /// Drops a device's cached sliders so they are rebuilt from its values.
    pub(super) fn reset_sliders(&mut self, key: &str) {
        let prefix = format!("{key}/");
        self.control_sliders.retain(|id, _| !id.starts_with(&prefix));
        self.slider_live.retain(|id, _| !id.starts_with(&prefix));
    }

    /// Reads the mouse back a moment after a write, successful or not, so the
    /// page shows what the device really has. `expected` is what a successful
    /// write should have left there.
    pub(super) fn read_back(&mut self, key: &str, expected: Vec<Expected>, cx: &mut Context<Self>) {
        // Made-up devices have nothing to read.
        if key.starts_with("mock:") {
            return;
        }
        if expected.iter().any(|e| e.action == "pollingRate") {
            self.devices.polling_written.insert(key.to_string());
        }
        let round = {
            let round = self.devices.write_rounds.entry(key.to_string()).or_default();
            *round += 1;
            *round
        };
        let key = key.to_string();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SETTLE).await;
            // A newer write reads back for itself; an unfinished one will too.
            let service = view.update(cx, |v: &mut Self, cx| {
                if v.devices.write_rounds.get(&key) != Some(&round) {
                    return None;
                }
                if v.devices.writing.is_some() || !v.devices.queued.is_empty() {
                    if v.devices.sync_after_read.contains(&key) {
                        v.devices.sync_on_free.insert(key.clone(), round);
                    }
                    return None;
                }
                v.devices.writing = Some(CHECKING.into());
                cx.notify();
                v.hid_service().into()
            });
            let Ok(Some(service)) = service else { return };
            let mut read_since = std::time::Instant::now();
            let mut read = service.connect(&key).await;
            for _ in 0..10 {
                if !matches!(&read, Ok(Err(error)) if error.contains("busy")) {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                read_since = std::time::Instant::now();
                read = service.connect(&key).await;
            }
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.devices.writing.as_deref() == Some(CHECKING) {
                    v.devices.writing = None;
                }
                match read {
                    Ok(Ok(device)) => v.show_read_back(&key, device, read_since, &expected, cx),
                    other => {
                        let error = match other {
                            Ok(Err(error)) => error,
                            _ => "device runtime stopped".to_string(),
                        };
                        crate::logging::log(&format!("[device] could not read back after a write: {error}"));
                        // A failed write already says why; do not replace that.
                        if !expected.is_empty() && v.devices.write_error.is_none() {
                            v.devices.write_error = Some(
                                "Saved, but the mouse couldn't be read back, so this page may be out of date.".into(),
                            );
                        }
                    }
                }
                if v.devices.sync_after_read.remove(&key) {
                    v.resync_profiles(cx);
                }
                v.next_write(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn show_read_back(
        &mut self,
        key: &str,
        device: crate::hid::ConnectedDevice,
        read_since: std::time::Instant,
        expected: &[Expected],
        cx: &mut Context<Self>,
    ) {
        let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
        let TileStatus::Connected(old) = &tile.status else { return };
        let mut new = DeviceReadout::from_status(&device.status, device.controls.clone(), device.tabs.unwrap_or_default());
        // A Logitech mouse answers with the old polling rate just after a live
        // change (see `patch_readout`): keep the confirmed one.
        new.keep_newer_charge(old, read_since);
        let polling_written = self.devices.polling_written.remove(key);
        let stale_polling = tile.brand == "Logitech" && polling_written && expected.iter().any(|e| e.action == "pollingRate");
        if stale_polling {
            new.polling_hz = old.polling_hz;
        }
        // Write-only lighting cannot be read; what was sent is all that is known, except a brightness the driver reports.
        if old.tabs.lighting.as_ref().is_some_and(|l| l.write_only) {
            new.tabs.lighting = old.tabs.lighting.clone();
        }
        keep_written_zones(&mut new.tabs.lighting_zones, &old.tabs.lighting_zones);
        share_zone_brightness(&mut new.tabs);
        // Write-only drivers (e.g. SteelSeries Prime Mini Wireless, issue #77)
        // return hard-coded fallback defaults on a fresh status read; preserve
        // all previously known settings rather than snapping back to defaults.
        if !new.values_verified {
            new.dpi = old.dpi;
            new.dpi_y = old.dpi_y;
            new.polling_hz = old.polling_hz;
            new.lod = old.lod.clone();
            new.surface = old.surface.clone();
        }
        let differs: Vec<String> = expected
            .iter()
            .filter(|e| !(stale_polling && e.action == "pollingRate"))
            .filter_map(|e| mismatch(&new, e))
            .collect();
        tile.status = TileStatus::Connected(new);
        self.reset_sliders(key);
        if !differs.is_empty() {
            let text = crate::i18n::tf("The device reports a different value for {settings}. The page shows what it has.", &[("settings", &differs.join(", "))]);
            crate::logging::log(&format!("[device] read back differs: {}", differs.join(", ")));
            self.write_failed_text(key, text, cx);
        }
        let shown = matches!(self.devices.tab, DeviceTab::Profiles | DeviceTab::Buttons | DeviceTab::Performance);
        let open = self.devices.open.is_some() || self.editing_profile().is_some();
        if shown && open && self.selected_key().as_deref() == Some(key) && self.devices.onboard.is_none() && self.host_readout(key).is_some_and(|r| r.onboard_profiles) {
            self.load_onboard_profiles(cx);
        }
        self.refresh_presence(cx);
    }

    fn write_failed_text(&mut self, key: &str, text: String, cx: &mut Context<Self>) {
        if self.page == Page::Overview && self.devices.open.as_deref() == Some(key) {
            self.devices.write_error = Some(text);
        } else {
            self.show_toast(text, true, cx);
        }
    }

    /// Asks before a risky control write. True if it now waits for an answer.
    pub(super) fn ask_before_control(&mut self, id: &str, value: &Value, cx: &mut Context<Self>) -> bool {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return false };
        let TileStatus::Connected(r) = &tile.status else { return false };
        let control = r.tabs.controls()
            .find(|c| c.id == id);
        let (label, current) = control.map_or(("", Value::Null), |c| (c.label.as_str(), c.current.clone()));
        let Some(warning) = write_safety::warning(id, label, &current, value) else { return false };
        self.confirm = Some(Confirm {
            title: warning.title.into(),
            detail: warning.detail.into(),
            proceed: warning.proceed,
            then: Pending::Control { key: tile.key.clone(), id: id.to_string(), value: value.clone() },
        });
        cx.notify();
        true
    }

    pub(super) fn ask_before_onboard(
        &mut self,
        action: &'static str,
        value: Value,
        title: &str,
        detail: &str,
        proceed: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        self.confirm = Some(Confirm {
            title: title.into(),
            detail: detail.into(),
            proceed,
            then: Pending::Onboard { key: tile.key.clone(), action, value },
        });
        cx.notify();
    }

    pub(super) fn ask_before_key(&mut self, row: u8, col: u8, code: u32, warnings: Vec<String>, cx: &mut Context<Self>) {
        let Some(key) = self.devices.open.clone() else { return };
        self.confirm = Some(Confirm {
            title: "Change this key?".into(),
            detail: warnings.join(" "),
            proceed: "Change key",
            then: Pending::KeyboardKey { key, row, col, code },
        });
        cx.notify();
    }

    pub(super) fn ask_before_clearing_profile(&mut self, game: &str, device: &str, cx: &mut Context<Self>) {
        self.confirm = Some(Confirm {
            title: "Clear this profile?".into(),
            detail: crate::i18n::tf("The saved settings for {game} on this device will be deleted.", &[("game", &self.game_name(game))]),
            proceed: "Clear profile",
            then: Pending::ClearProfile { game: game.to_string(), device: device.to_string() },
        });
        cx.notify();
    }

    pub(super) fn ask_before_removing_game(&mut self, game: &str, cx: &mut Context<Self>) {
        self.confirm = Some(Confirm {
            title: "Remove from your list?".into(),
            detail: crate::i18n::tf("{game} and its profiles will be deleted. The program itself stays.", &[("game", &self.game_name(game))]),
            proceed: "Remove",
            then: Pending::RemoveGame(game.to_string()),
        });
        cx.notify();
    }

    fn answer_confirm(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else { return };
        cx.notify();
        if !yes {
            return;
        }
        match confirm.then {
            Pending::Control { key, id, value } => {
                // The device may have been unplugged while the question was up.
                if self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.key == key) {
                    self.write_control(id, value, cx);
                } else {
                    self.show_toast("That device is no longer selected. Nothing was changed.", true, cx);
                }
            }
            Pending::Onboard { key, action, value } => {
                if self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.key == key) {
                    self.onboard_action(action, value, cx);
                } else {
                    self.show_toast("That device is no longer selected. Nothing was changed.", true, cx);
                }
            }
            Pending::RemoveGame(game) => self.remove_custom_game(&game, cx),
            Pending::KeyboardKey { key, row, col, code } => {
                if self.devices.open.as_deref() == Some(key.as_str()) {
                    self.write_key(row, col, code, true, cx);
                } else {
                    self.show_toast("That device is no longer open. Nothing was changed.", true, cx);
                }
            }
            Pending::ClearProfile { game, device } => {
                self.profiles.clear(&game, &device);
                self.profiles.save();
                self.reset_sliders(&device);
                self.sync_running_profiles(cx);
            }
        }
    }

    /// The question, over a dimmed window that takes no other clicks.
    pub(super) fn render_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirm = self.confirm.as_ref()?;
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .child(
                Button::new("confirm-cancel")
                    .ghost()
                    .label(crate::i18n::t("Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.answer_confirm(false, cx))),
            )
            .child(
                Button::new("confirm-proceed")
                    .primary()
                    .label(crate::i18n::t(confirm.proceed))
                    .on_click(cx.listener(|this, _, _, cx| this.answer_confirm(true, cx))),
            );
        Some(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.55 })
                .child(
                    div()
                        .w(px(420.))
                        .max_w_full()
                        .mx_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(Hsla { a: 1.0, ..cx.theme().sidebar })
                        .shadow_lg()
                        .text_color(cx.theme().foreground)
                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::lookup(&confirm.title).map(str::to_string).unwrap_or_else(|| confirm.title.clone())))
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(crate::i18n::lookup(&confirm.detail).map(str::to_string).unwrap_or_else(|| confirm.detail.clone())))
                        .child(buttons),
                )
                .into_any_element(),
        )
    }
}

fn keep_written_zones(new: &mut [crate::hid::LightingSpec], old: &[crate::hid::LightingSpec]) {
    for l in new.iter_mut().filter(|l| l.write_only) {
        if let Some(o) = old.iter().find(|o| o.zone == l.zone) {
            *l = crate::hid::LightingSpec { brightness: l.brightness.or(o.brightness), ..o.clone() };
        }
    }
}

fn share_zone_brightness(tabs: &mut crate::hid::Tabs) {
    let Some(first) = tabs.lighting.as_mut().filter(|l| l.write_only) else { return };
    if let Some(zone) = tabs.lighting_zones.iter().find(|l| l.zone == first.zone) {
        first.brightness = zone.brightness;
    }
}

/// The name of the setting, if the mouse does not report what was written.
fn mismatch(readout: &DeviceReadout, expected: &Expected) -> Option<String> {
    if !readout.values_verified {
        return None;
    }
    let wrote = &expected.value;
    let number = |n: Option<f64>| n.map(Value::from);
    let text = |t: &Option<String>| t.clone().map(Value::from);
    let (name, read) = match expected.action.as_str() {
        "dpi" => ("DPI".to_string(), number(readout.dpi)),
        "pollingRate" => (crate::i18n::t("polling rate").to_string(), number(readout.polling_hz)),
        "liftOff" => (crate::i18n::t("lift-off distance").to_string(), text(&readout.lod)),
        "surface" => (crate::i18n::t("surface mode").to_string(), text(&readout.surface)),
        other => {
            let id = other.strip_prefix("control:")?;
            let control = readout.tabs.controls()
                .find(|c| c.id == id)?;
            (crate::i18n::lookup(&control.label).map(str::to_string).unwrap_or_else(|| control.label.clone()), Some(control.current.clone()))
        }
    };
    // A value the mouse does not report cannot be checked.
    let read = read.filter(|read| !read.is_null())?;
    (!same_value(wrote, &read)).then_some(name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_write_only_zone_keeps_its_effect_but_takes_the_brightness_the_mouse_reports() {
        let zone = |color: &str, brightness: Option<u8>, write_only: bool| -> crate::hid::LightingSpec {
            serde_json::from_value(serde_json::json!({ "zone": "Side", "modes": ["Static"], "color": color, "brightness": brightness, "writeOnly": write_only })).unwrap()
        };
        let old = [zone("#00ff00", Some(100), true)];
        for (read, color, brightness) in [
            (zone("#ffffff", Some(33), true), "#00ff00", Some(33.0)),
            (zone("#ffffff", None, true), "#00ff00", Some(100.0)),
            (zone("#ffffff", Some(33), false), "#ffffff", Some(33.0)),
        ] {
            let mut new = [read];
            super::keep_written_zones(&mut new, &old);
            assert_eq!((new[0].color.as_deref(), new[0].brightness), (Some(color), brightness));
        }
        let mut tabs = crate::hid::Tabs { lighting: Some(old[0].clone()), lighting_zones: vec![zone("#00ff00", Some(25), true)], ..Default::default() };
        super::share_zone_brightness(&mut tabs);
        assert_eq!(tabs.lighting.unwrap().brightness, Some(25.0));
    }
}
