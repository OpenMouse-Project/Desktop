//! Which mouse the app picks up by itself, at launch and when one is plugged in:
//! the one last opened, or else the first that answers.

use super::*;

/// The devices to try, in order. `devices` is each tile's key and whether it is
/// connected; a device already connecting or connected is not tried again.
/// While some mouse is connected, only the last-used one is worth going after.
fn order(devices: &[(&str, bool)], last: Option<&str>) -> Vec<String> {
    let anything_connected = devices.iter().any(|(_, connected)| *connected);
    let waiting = devices.iter().filter(|(_, connected)| !connected).map(|(key, _)| *key);
    let preferred = waiting.clone().filter(|key| Some(*key) == last);
    let others = waiting.filter(|key| Some(*key) != last && !anything_connected);
    preferred.chain(others).map(str::to_string).collect()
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
        let devices: Vec<(&str, bool)> = self
            .devices
            .tiles
            .iter()
            .filter(|t| eligible(t.keyboard, &t.status))
            .map(|t| (t.key.as_str(), matches!(t.status, TileStatus::Connected(_))))
            .collect();
        let order = order(&devices, self.settings.last_device.as_deref());
        if order.is_empty() {
            return;
        }
        cx.spawn(async move |view, cx| {
            for key in order {
                let attempt = view.update(cx, |v: &mut Self, cx| {
                    if v.devices.open.is_some() {
                        return None;
                    }
                    v.connect_task(&key, false, cx)
                });
                let Ok(Some(attempt)) = attempt else { return };
                if attempt.await {
                    return;
                }
            }
            // Nothing answered: leave the last-used mouse selected.
            let _ = view.update(cx, |v: &mut Self, cx| {
                let last = v.settings.last_device.as_deref();
                if let Some(i) = v.devices.tiles.iter().position(|t| Some(t.key.as_str()) == last) {
                    if v.devices.open.is_none() {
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

#[cfg(test)]
mod tests {
    use super::{eligible, listed_label, order, TileStatus};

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

    const IDLE: [(&str, bool); 3] = [("a", false), ("b", false), ("c", false)];

    #[test]
    fn the_last_used_mouse_comes_first() {
        assert_eq!(order(&IDLE, Some("b")), ["b", "a", "c"]);
        // Unplugged, or nothing remembered: list order.
        assert_eq!(order(&IDLE, Some("gone")), ["a", "b", "c"]);
        assert_eq!(order(&IDLE, None), ["a", "b", "c"]);
    }

    #[test]
    fn a_working_connection_is_left_unless_the_last_used_returns() {
        let one_up = [("a", true), ("b", false), ("c", false)];
        assert_eq!(order(&one_up, Some("c")), ["c"]);
        assert!(order(&one_up, Some("a")).is_empty());
        assert!(order(&one_up, None).is_empty());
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
}
