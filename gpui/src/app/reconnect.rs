//! Which mouse the app picks up by itself, at launch and when one is plugged in:
//! the one last opened, or else the first that answers.

use super::*;

/// The devices to try, in order. `devices` is each tile's `(key, is_keyboard, connected)`.
/// A device already connecting or connected is not tried again. While a mouse
/// is connected, other idle mice are left alone unless one is the last-used
/// device; likewise for keyboards, so a connected mouse does not prevent a
/// receiver's keyboard from auto-connecting (and vice versa).
fn order(devices: &[(&str, bool, bool)], wanted: &[&str]) -> Vec<String> {
    let mouse_connected = devices.iter().any(|&(_, keyboard, connected)| !keyboard && connected);
    let keyboard_connected = devices.iter().any(|&(_, keyboard, connected)| keyboard && connected);
    let waiting = devices.iter().filter(|&&(_, _, connected)| !connected);
    let preferred = wanted.iter().copied().filter(|key| devices.iter().any(|(name, _, connected)| name == key && !connected));
    let others = waiting
        .filter(|&&(key, keyboard, _)| {
            !wanted.contains(&key) && ((keyboard && !keyboard_connected) || (!keyboard && !mouse_connected))
        })
        .map(|&(key, _, _)| key);
    preferred.chain(others).map(str::to_string).collect()
}

/// Which tile should stay selected after reconnect attempts (including leftover
/// probes) finish: the remembered device if it is connected, else the first
/// device that connected during this pass, else any connected tile, else the
/// remembered device even if nothing answered.
fn preferred_selection(
    tiles: &[(&str, bool)],
    last: Option<&str>,
    first_connected: Option<&str>,
) -> Option<usize> {
    if let Some(key) = last {
        if let Some(i) = tiles.iter().position(|&(k, connected)| k == key && connected) {
            return Some(i);
        }
    }
    if let Some(key) = first_connected {
        if let Some(i) = tiles.iter().position(|&(k, connected)| k == key && connected) {
            return Some(i);
        }
    }
    if let Some(i) = tiles.iter().position(|&(_, connected)| connected) {
        return Some(i);
    }
    last.and_then(|key| tiles.iter().position(|&(k, _)| k == key))
}

fn eligible(keyboard: bool, status: &TileStatus) -> bool {
    match status {
        TileStatus::Connecting => false,
        TileStatus::Failed(error) => !(keyboard && super::device_io::is_via_error(error)),
        TileStatus::Idle | TileStatus::Connected(_) => true,
    }
}

fn listed_label(known: Option<&crate::settings::KnownDevice>, candidate: &crate::hid::Candidate) -> (String, String) {
    let known = known.filter(|k| k.driver.is_empty() || candidate.brands.contains(&k.driver));
    let name = known.map_or_else(|| candidate.info.product_string.clone(), |k| k.name.clone());
    let brand = known
        .filter(|k| !k.driver.is_empty())
        .map(|k| k.brand.clone())
        .or_else(|| candidate.display_brand.clone())
        .or_else(|| candidate.brands.first().cloned())
        .unwrap_or_default();
    (name, brand)
}

impl AppView {
    /// Connects and selects a mouse without opening its page. Nothing happens
    /// while a device page is open, as the selection belongs to that page.
    pub(super) fn reconnect(&mut self, cx: &mut Context<Self>) {
        if self.devices.open.is_some() {
            return;
        }
        let devices: Vec<(&str, bool, bool)> = self
            .devices
            .tiles
            .iter()
            .filter(|t| eligible(t.keyboard, &t.status))
            .map(|t| (t.key.as_str(), t.keyboard, matches!(t.status, TileStatus::Connected(_))))
            .collect();
        let mut wanted: Vec<String> = [self.idle_profile_mouse(), self.settings.last_device.clone()].into_iter().flatten().collect();
        wanted.dedup();
        let order = order(&devices, &wanted.iter().map(String::as_str).collect::<Vec<_>>());
        if order.is_empty() {
            return;
        }
        let first = order.iter().filter(|key| wanted.contains(key)).count();
        cx.spawn(async move |view, cx| {
            let mut first_connected: Option<String> = None;
            for (turn, key) in order.into_iter().enumerate() {
                let state = view.update(cx, |v: &mut Self, _| {
                    let keyboard = v.devices.tiles.iter().find(|t| t.key == key).map(|t| t.keyboard)?;
                    let mouse_connected = v
                        .devices
                        .tiles
                        .iter()
                        .any(|t| !t.keyboard && matches!(t.status, TileStatus::Connected(_)));
                    let keyboard_connected = v
                        .devices
                        .tiles
                        .iter()
                        .any(|t| t.keyboard && matches!(t.status, TileStatus::Connected(_)));
                    Some((keyboard, mouse_connected, keyboard_connected))
                });
                let Ok(state) = state else { return };
                let Some((keyboard, mouse_connected, keyboard_connected)) = state else { continue };
                // A receiver can present both a mouse and a keyboard. One
                // connection of each kind is the whole setup; other idle mice
                // must not take the turn meant for the missing keyboard. The
                // last-used device still gets its turn when it comes back.
                if turn >= first && ((keyboard && keyboard_connected) || (!keyboard && mouse_connected)) {
                    continue;
                }
                let attempt = view.update(cx, |v: &mut Self, cx| {
                    if v.devices.open.is_some() {
                        return None;
                    }
                    v.connect_task(&key, false, cx)
                });
                let Ok(Some(attempt)) = attempt else { return };
                if attempt.await {
                    if first_connected.is_none() {
                        first_connected = Some(key.clone());
                    }
                    let more = view.update(cx, |v: &mut Self, _| {
                        let mouse_up = v
                            .devices
                            .tiles
                            .iter()
                            .any(|t| !t.keyboard && matches!(t.status, TileStatus::Connected(_)));
                        let kb_up = v
                            .devices
                            .tiles
                            .iter()
                            .any(|t| t.keyboard && matches!(t.status, TileStatus::Connected(_)));
                        v.devices.tiles.iter().any(|t| {
                            eligible(t.keyboard, &t.status)
                                && !matches!(t.status, TileStatus::Connected(_))
                                && ((t.keyboard && !kb_up) || (!t.keyboard && !mouse_up))
                        })
                    });
                    if turn + 1 >= first && !matches!(more, Ok(true)) {
                        break;
                    }
                }
            }
            // A keyboard function of a multi-function receiver still shows a
            // mouse candidate. Probe it once the keyboard on that function is
            // connected: a phantom is hidden by the not-a-mouse path, while a
            // mouse sharing the function is connected (or left to retry).
            let leftovers: Vec<String> = view
                .update(cx, |v: &mut Self, _| {
                    v.devices
                        .tiles
                        .iter()
                        .filter(|t| {
                            !t.keyboard
                                && matches!(t.status, TileStatus::Idle)
                                && v.devices.tiles.iter().any(|k| {
                                    k.keyboard
                                        && matches!(k.status, TileStatus::Connected(_))
                                        && k.key == format!("{}/keyboard", t.key)
                                })
                        })
                        .map(|t| t.key.clone())
                        .collect()
                })
                .unwrap_or_default();
            for key in leftovers {
                let attempt = view.update(cx, |v: &mut Self, cx| {
                    if v.devices.open.is_some() {
                        return None;
                    }
                    v.connect_task(&key, true, cx)
                });
                if let Ok(Some(attempt)) = attempt {
                    if attempt.await && first_connected.is_none() {
                        first_connected = Some(key.clone());
                    }
                }
            }
            // Each `connect_task` updates `devices.selected`, so a later failed
            // keyboard attempt or leftover probe can leave a non-connected tile
            // selected. Restore the preferred connected device (or fall back to
            // the last-used device if nothing answered).
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.devices.open.is_some() {
                    return;
                }
                let tiles: Vec<(&str, bool)> = v
                    .devices
                    .tiles
                    .iter()
                    .map(|t| (t.key.as_str(), matches!(t.status, TileStatus::Connected(_))))
                    .collect();
                if let Some(i) = preferred_selection(
                    &tiles,
                    v.settings.last_device.as_deref(),
                    first_connected.as_deref(),
                ) {
                    if v.devices.selected != i {
                        v.devices.selected = i;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// A tile for a device just found, under the name its mouse gave before.
    pub(super) fn new_tile(&self, candidate: &crate::hid::Candidate) -> Tile {
        let key = candidate.info.key.as_str();
        let (default_name, display_brand) = listed_label(self.settings.known_devices.get(key), candidate);
        let name = self.settings.device_overrides.get(key).and_then(|o| o.name.as_ref()).cloned().unwrap_or_else(|| default_name.clone());
        let brand = candidate.brands.first().cloned().unwrap_or_default();
        Tile {
            keyboard: candidate.kind == "keyboard",
            key: key.to_string(),
            name,
            default_name,
            display_brand,
            brand,
            art: None,
            stock_art: None,
            side_art: None,
            status: TileStatus::Idle,
        }
    }

    /// Keeps the name a connected mouse reports, for the next time it is listed.
    pub(super) fn remember_name(&mut self, key: &str) {
        let Some(tile) = self.devices.tiles.iter().find(|t| t.key == key).filter(|t| !t.name.is_empty()) else {
            return;
        };
        let known = crate::settings::KnownDevice { name: tile.default_name.clone(), brand: tile.display_brand.clone(), driver: tile.brand.clone() };
        if self.settings.known_devices.get(key) != Some(&known) {
            self.settings.known_devices.insert(key.to_string(), known);
            self.settings.save();
        }
    }

    /// Remembers the mouse to come back to.
    pub(super) fn remember_device(&mut self, key: &str) {
        if self.settings.last_device.as_deref() != Some(key) {
            self.settings.last_device = Some(key.to_string());
            self.settings.save();
        }
    }
}

pub(super) fn changed_name<'a>(status: &'a serde_json::Value, known: &str) -> Option<&'a str> {
    let name = status.get("name")?.as_str()?;
    let unidentified = name == "Attack Shark mouse (2.4 GHz receiver)" && matches!(known, "Attack Shark X3" | "Attack Shark X6" | "Attack Shark X11");
    (!name.is_empty() && name != known && !unidentified).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{changed_name, eligible, listed_label, order, preferred_selection, TileStatus};

    #[test]
    fn a_mouse_keeps_its_model_name_while_the_receiver_cannot_tell() {
        let unidentified = serde_json::json!({ "name": "Attack Shark mouse (2.4 GHz receiver)" });
        assert_eq!(changed_name(&unidentified, "Attack Shark X11"), None);
        let heard = serde_json::json!({ "name": "Attack Shark mouse (2.4 GHz receiver)", "batteryPercent": 60 });
        assert_eq!(changed_name(&heard, "Attack Shark X11"), None);
        assert_eq!(changed_name(&heard, "Attack Shark X6"), None);
        assert_eq!(changed_name(&unidentified, "2.4G Wireless Device"), Some("Attack Shark mouse (2.4 GHz receiver)"));
        let x3 = serde_json::json!({ "name": "Attack Shark X3" });
        assert_eq!(changed_name(&x3, "Attack Shark X11"), Some("Attack Shark X3"));
        assert_eq!(changed_name(&x3, "Attack Shark X3"), None);
        assert_eq!(changed_name(&serde_json::json!({ "name": "" }), "Attack Shark X3"), None);
    }

    fn listed(known: Option<&str>, brands: &[&str], display_brand: Option<&str>) -> (String, String) {
        let known = known.map(|json| serde_json::from_str(json).unwrap());
        let candidate = serde_json::from_value(serde_json::json!({
            "info": { "key": "k", "vendorId": 1, "productId": 2, "productString": "Listed", "manufacturerString": "" },
            "brands": brands,
            "displayBrand": display_brand,
        }))
        .unwrap();
        listed_label(known.as_ref(), &candidate)
    }

    fn label(name: &str, brand: &str) -> (String, String) {
        (name.into(), brand.into())
    }

    #[test]
    fn a_saved_label_counts_only_for_the_driver_that_gave_it() {
        let koone = r#"{"name":"KO-ONE","brand":"CRDRAKO","driver":"Lamzu"}"#;
        assert_eq!(listed(Some(koone), &["Lamzu"], None), label("KO-ONE", "CRDRAKO"));
        assert_eq!(listed(Some(koone), &["Compx", "Lamzu"], None), label("KO-ONE", "CRDRAKO"));

        let wrong = r#"{"name":"Fantech mouse","brand":"Fantech","driver":"Fantech"}"#;
        assert_eq!(listed(Some(wrong), &["Attack Shark"], None), label("Listed", "Attack Shark"));
    }

    #[test]
    fn a_label_saved_before_drivers_were_kept_gives_only_its_name() {
        let old = r#"{"name":"X68HE","brand":"Fantech"}"#;
        assert_eq!(listed(Some(old), &["Attack Shark"], None), label("X68HE", "Attack Shark"));
        assert_eq!(listed(Some(old), &["Lamzu"], Some("CRDRAKO")), label("X68HE", "CRDRAKO"));
        assert_eq!(listed(None, &["Lamzu"], Some("CRDRAKO")), label("Listed", "CRDRAKO"));
    }

    const IDLE: [(&str, bool, bool); 3] = [("a", false, false), ("b", false, false), ("c", false, false)];

    #[test]
    fn the_last_used_mouse_comes_first() {
        assert_eq!(order(&IDLE, &["b"]), ["b", "a", "c"]);
        // Unplugged, or nothing remembered: list order.
        assert_eq!(order(&IDLE, &["c", "b"]), ["c", "b", "a"]);
        assert_eq!(order(&IDLE, &["gone"]), ["a", "b", "c"]);
        assert_eq!(order(&IDLE, &[]), ["a", "b", "c"]);
    }

    #[test]
    fn a_working_connection_is_left_unless_the_last_used_returns() {
        let one_up = [("a", false, true), ("b", false, false), ("c", false, false)];
        assert_eq!(order(&one_up, &["c"]), ["c"]);
        assert!(order(&one_up, &["a"]).is_empty());
        assert!(order(&one_up, &[]).is_empty());
    }

    #[test]
    fn a_connected_mouse_still_allows_an_idle_keyboard_to_connect() {
        let mixed = [
            ("046d:c547#fam1", false, true),
            ("046d:c547#fam2", false, false),
            ("046d:c547#fam2/keyboard", true, false),
        ];
        assert_eq!(order(&mixed, &["046d:c547#fam1"]), ["046d:c547#fam2/keyboard"]);
        assert_eq!(order(&mixed, &[]), ["046d:c547#fam2/keyboard"]);
    }

    #[test]
    fn a_keyboard_that_failed_over_via_waits_for_a_click() {
        let failed = || TileStatus::Failed("Keyboard did not answer VIA command 0x2.".into());
        assert!(!eligible(true, &failed()));
        assert!(eligible(true, &TileStatus::Failed("The Logitech keyboard is switched off or out of range.".into())));
        assert!(eligible(true, &TileStatus::Idle));
        assert!(eligible(false, &failed()));
        assert!(eligible(false, &TileStatus::Idle));
        assert!(!eligible(false, &TileStatus::Connecting));
        assert!(!eligible(true, &TileStatus::Connecting));
    }

    #[test]
    fn preferred_selection_restores_connected_mouse_over_failed_keyboard() {
        let tiles = [("mouse", true), ("keyboard", false)];
        assert_eq!(preferred_selection(&tiles, Some("mouse"), Some("mouse")), Some(0));
        assert_eq!(preferred_selection(&tiles, Some("other"), Some("mouse")), Some(0));

        // Nothing connected: fall back to the remembered device.
        let none_up = [("mouse", false), ("keyboard", false)];
        assert_eq!(preferred_selection(&none_up, Some("mouse"), None), Some(0));
        assert_eq!(preferred_selection(&none_up, None, None), None);
    }
}
