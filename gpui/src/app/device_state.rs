//! State the app keeps about connected devices.

/// Overview device state, driven by `crate::hid` (the shared protocol
/// drivers; see that module for how).
#[derive(Default)]
pub(super) struct Devices {
    pub(super) scanning: bool,
    /// Something changed during a scan, so look again when it finishes.
    pub(super) rescan: bool,
    pub(super) error: Option<String>,
    pub(super) tiles: Vec<Tile>,
    /// Device keys that proved not to be configurable mice/keyboards (e.g. a
    /// Logitech HID++ headset) and should stay hidden for this session.
    pub(super) ignored_keys: std::collections::HashSet<String>,
    /// Device keys currently running a background wake-retry loop after a
    /// wireless sleep timeout (e.g. Razer `status 0x04`).
    pub(super) retrying_sleep: std::collections::HashSet<String>,
    pub(super) wake_connect: Option<String>,
    pub(super) selected: usize,
    /// Key of the device whose settings page is open, if any.
    pub(super) open: Option<String>,
    /// Edits made on that page and not yet written (instant apply off).
    pub(super) staged: Staged,
    /// X and Y DPI edited separately (mice with separate axes); linked by default,
    /// since a single number on screen hides a differing Y.
    pub(super) unlinked_axes: bool,
    pub(super) dpi_pending: Option<f64>,
    pub(super) dpi_pending_y: Option<f64>,
    pub(super) dpi_seq: u64,
    pub(super) tab: DeviceTab,
    /// Stored profiles of the open Logitech device, once read (on demand).
    pub(super) onboard: Option<crate::hid::OnboardProfiles>,
    pub(super) onboard_key: Option<String>,
    pub(super) onboard_loading: bool,
    /// The long-list control whose options are currently unfolded.
    pub(super) expanded: Option<String>,
    /// The Logitech button page's record box, and the press it heard (by button id).
    pub(super) button_listen: Option<gpui_kit::FocusHandle>,
    pub(super) button_heard: Option<(String, String)>,
    pub(super) button_mods: gpui_kit::Modifiers,
    /// The Logitech button page shows the G-Shift layer instead of the standard one.
    pub(super) button_gshift: bool,
    /// The lighting zone being edited: a zone's name, `ALL_ZONES`, or none for the first zone.
    pub(super) light_zone: Option<String>,
    /// Pending key and payload of the lighting write currently in flight.
    pub(super) light_writing: Option<(String, serde_json::Value)>,
    /// The DPI stage being edited; the active one until another is picked.
    pub(super) stage_picked: Option<usize>,
    /// A Logitech profile's DPI stages as edited, until saved.
    pub(super) stage_draft: Option<super::logitech_stages::StageDraft>,
    /// Magnetic buttons edited together or apart; until chosen, together
    /// when they match.
    pub(super) magnetic_both: Option<bool>,
    /// Label of the write in flight (disables further edits meanwhile).
    pub(super) writing: Option<String>,
    /// Edits made while the device was occupied, to be written in turn.
    pub(super) queued: Vec<super::safety::Queued>,
    /// Writes made to each device, so only the latest one reads it back.
    pub(super) write_rounds: std::collections::HashMap<String, u64>,
    pub(super) polling_written: std::collections::HashSet<String>,
    pub(super) sync_after_read: std::collections::HashSet<String>,
    pub(super) sync_on_free: std::collections::HashMap<String, u64>,
    pub(super) write_error: Option<String>,
}

/// Pending, unwritten lighting edits (each `None` field is untouched).
#[derive(Default, Clone, PartialEq)]
pub(super) struct LightEdit {
    pub(super) mode: Option<String>,
    pub(super) color: Option<String>,
    pub(super) color2: Option<String>,
    pub(super) speed: Option<f64>,
    pub(super) brightness: Option<f64>,
}

/// Pending, unwritten edits on a device page.
#[derive(Default, Clone, PartialEq)]
pub(super) struct Staged {
    pub(super) dpi: Option<f64>,
    /// Y-axis DPI, only while the axes are unlinked.
    pub(super) dpi_y: Option<f64>,
    pub(super) polling: Option<u32>,
    pub(super) lod: Option<String>,
    pub(super) surface: Option<String>,
    pub(super) light: LightEdit,
}

impl Staged {
    pub(super) fn is_empty(&self) -> bool {
        *self == Staged::default()
    }

    pub(super) fn clear_written(&mut self, done: &Staged) {
        if (self.dpi, self.dpi_y) == (done.dpi, done.dpi_y) {
            (self.dpi, self.dpi_y) = (None, None);
        }
        if self.polling == done.polling {
            self.polling = None;
        }
        if self.lod == done.lod {
            self.lod = None;
        }
        if self.surface == done.surface {
            self.surface = None;
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeviceTab {
    #[default]
    Overview,
    Performance,
    Buttons,
    Lighting,
    /// A configurable receiver's buttons and light.
    Receiver,
    Advanced,
    /// The mouse's own stored profiles (Logitech).
    Profiles,
    /// A keyboard's per-key actuation and rapid trigger.
    Actuation,
    /// A keyboard's key assignments.
    Keys,
}

impl DeviceTab {
    /// Stable, untranslated key for element ids. Never derive an id from
    /// [`Self::label`]: translations can collide (Buttons and Keys are both
    /// 按键 in Simplified Chinese), which would break tab clicks.
    pub(super) fn id_key(self) -> &'static str {
        match self {
            DeviceTab::Overview => "overview",
            DeviceTab::Performance => "performance",
            DeviceTab::Buttons => "buttons",
            DeviceTab::Lighting => "lighting",
            DeviceTab::Receiver => "receiver",
            DeviceTab::Advanced => "advanced",
            DeviceTab::Profiles => "profiles",
            DeviceTab::Actuation => "actuation",
            DeviceTab::Keys => "keys",
        }
    }

    pub(super) fn label(self) -> &'static str {
        crate::i18n::t(match self {
            DeviceTab::Overview => "Overview",
            DeviceTab::Performance => "Performance",
            DeviceTab::Buttons => "Buttons",
            DeviceTab::Lighting => "Lighting",
            DeviceTab::Receiver => "Receiver",
            DeviceTab::Advanced => "Advanced",
            DeviceTab::Profiles => "Profiles",
            DeviceTab::Actuation => "Actuation",
            DeviceTab::Keys => "Keys",
        })
    }
}

#[derive(Clone)]
pub(super) struct Tile {
    pub(super) keyboard: bool,
    pub(super) key: String,
    pub(super) name: String,
    /// Name reported by the device, before the optional user override.
    pub(super) default_name: String,
    /// The registry's label for the driver; what gating and write routing use.
    pub(super) brand: String,
    /// The brand to show (the product's own - see `ConnectedDevice::display_brand`).
    pub(super) display_brand: String,
    pub(super) art: Option<LoadedArt>,
    pub(super) stock_art: Option<std::path::PathBuf>,
    pub(super) side_art: Option<std::path::PathBuf>,
    pub(super) status: TileStatus,
}

impl Tile {
    pub(super) fn is_tartarus(&self) -> bool {
        self.keyboard
            && (self.key.to_ascii_lowercase().contains("1532:022b")
                || self.default_name.eq_ignore_ascii_case("Razer Tartarus V2"))
    }

    pub(super) fn keyboard_features(&self) -> KeyboardFeatures {
        match &self.status {
            TileStatus::Connected(r) if self.keyboard => r.keyboard,
            _ => Default::default(),
        }
    }

    pub(super) fn tabs(&self, game_profile: bool) -> Vec<DeviceTab> {
        let features = self.keyboard_features();
        let read = match &self.status {
            TileStatus::Connected(r) => Some(r),
            _ => None,
        };
        let has = |test: fn(&DeviceReadout) -> bool| read.is_some_and(test);
        let lighting = has(|r| r.tabs.lighting.is_some() || !r.tabs.lighting_sections.is_empty() || !r.tabs.keyboard_lighting.is_empty());
        [
            (DeviceTab::Overview, !game_profile),
            (DeviceTab::Performance, !self.keyboard),
            (DeviceTab::Actuation, features.actuation),
            (DeviceTab::Keys, features.remap || self.is_tartarus()),
            (DeviceTab::Lighting, features.lighting),
            (DeviceTab::Buttons, has(|r| !r.tabs.buttons.is_empty() || r.onboard_profiles || r.tabs.macros.is_some())),
            (DeviceTab::Lighting, lighting && !features.lighting),
            (DeviceTab::Receiver, has(|r| !r.tabs.receiver.is_empty())),
            (DeviceTab::Advanced, has(|r| !r.tabs.advanced.is_empty())),
            (DeviceTab::Profiles, has(|r| r.onboard_profiles) && !game_profile),
        ]
        .into_iter()
        .filter_map(|(tab, shown)| shown.then_some(tab))
        .collect()
    }
}

#[derive(Clone)]
pub(super) struct LoadedArt {
    pub(super) path: std::path::PathBuf,
    pub(super) placement: Option<crate::hid::ArtPlacement>,
}

#[derive(Clone)]
pub(super) enum TileStatus {
    Idle,
    Connecting,
    Connected(DeviceReadout),
    Failed(String),
}

/// What this app can change on a keyboard.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct KeyboardFeatures {
    pub(super) actuation: bool,
    pub(super) remap: bool,
    pub(super) lighting: bool,
    #[serde(rename = "noSave")]
    pub(super) no_save: bool,
}

#[derive(Clone)]
pub(super) struct DeviceReadout {
    pub(super) keyboard: KeyboardFeatures,
    /// Y-axis DPI, when the mouse reports one (it can differ from `dpi`).
    pub(super) dpi_y: Option<f64>,
    /// The mouse can hold X and Y sensitivity apart.
    pub(super) separate_axes: bool,
    /// The driver's own UI hints (`MouseUiHints`): what is meaningful for this
    /// protocol generation.
    pub(super) polling_read_only: bool,
    pub(super) hide_lod_low: bool,
    pub(super) lod_requires_surface: bool,
    /// A Logitech mouse with stored profiles the library can read.
    pub(super) onboard_profiles: bool,
    /// Whether the protocol supports writing profile contents (stages/buttons) to flash.
    pub(super) onboard_profiles_writable: bool,
    /// Protocol-reported onboard profile format id (e.g. 5, 7, 8).
    pub(super) onboard_profile_format_id: Option<u64>,
    pub(super) onboard_factory: bool,
    /// `Onboard`, `Host` or `Unknown` (Logitech).
    pub(super) mode: Option<String>,
    pub(super) tabs: crate::hid::Tabs,
    pub(super) controls: Option<crate::hid::Controls>,
    pub(super) polling_rates: Vec<u32>,
    pub(super) lod: Option<String>,
    pub(super) lod_options: Vec<String>,
    pub(super) surface: Option<String>,
    pub(super) battery: Option<f64>,
    pub(super) awaits_battery: bool,
    pub(super) charging: bool,
    pub(super) full: bool,
    pub(super) level_due: bool,
    pub(super) charge_heard: Option<std::time::Instant>,
    pub(super) dpi: Option<f64>,
    pub(super) polling_hz: Option<f64>,
    pub(super) connection: Option<String>,
    pub(super) unit_id: Option<String>,
    pub(super) firmware: Vec<String>,
    /// `ui.settingsReady` reported by the protocol driver (`true` when absent).
    pub(super) settings_ready: bool,
    /// `ui.valuesVerified` reported by the protocol driver (`true` when absent).
    /// `false` for write-only drivers (e.g. SteelSeries Prime Mini Wireless)
    /// whose status read returns fallback defaults rather than hardware state.
    pub(super) values_verified: bool,
    /// `ui.statusNote` reported by the protocol driver when settings could not
    /// be read (e.g. a sleeping wireless mouse behind a receiver).
    pub(super) status_note: Option<String>,
}

impl DeviceReadout {
    pub(super) fn keep_newer_charge(&mut self, shown: &Self, read_since: std::time::Instant) {
        if shown.charge_heard.is_some_and(|heard| heard >= read_since) {
            (self.charging, self.full, self.level_due, self.charge_heard) = (shown.charging, shown.full, shown.level_due, shown.charge_heard);
            if !shown.level_due {
                self.battery = shown.battery;
            }
        }
    }

    pub(super) fn active_stage(&self) -> Option<u64> {
        let find = |id: &str| self.tabs.controls().find(|c| c.id == id);
        match find("perf.dpiStage") {
            Some(active) => active.current.as_u64(),
            None => (find("perf.stage.x.0").is_some() && find("perf.stage.x.1").is_none()).then_some(0),
        }
    }

    pub(super) fn follow_stage_write(&mut self, id: &str, before: Option<u64>) {
        let Some(active) = self.active_stage() else { return };
        let edited = id.starts_with("perf.stage.") && id.ends_with(&format!(".{active}"));
        if id != "perf.dpiStage" && !edited && before == Some(active) {
            return;
        }
        let current = |id: String| self.tabs.controls().find(|c| c.id == id).map(|c| &c.current);
        let x = current(format!("perf.stage.x.{active}")).and_then(|v| v.as_f64()).or_else(|| {
            current(format!("perf.info.stage{active}"))?.as_str()?.strip_suffix(" DPI")?.parse().ok()
        });
        let Some(x) = x.filter(|x| *x > 0.0) else { return };
        let y = current(format!("perf.stage.y.{active}")).and_then(|v| v.as_f64());
        self.dpi = Some(x);
        self.dpi_y = if self.separate_axes { y.or(self.dpi_y) } else { self.dpi_y.and(self.dpi) };
    }

    pub(super) fn note_stage_dpi(&mut self) {
        if self.values_verified {
            return;
        }
        let (Some(active), Some(dpi)) = (self.active_stage(), self.dpi) else { return };
        let (value, text) = (format!("perf.stage.x.{active}"), format!("perf.info.stage{active}"));
        for row in self.tabs.controls_mut() {
            if row.id == value {
                row.current = dpi.into();
            } else if row.id == text {
                row.current = format!("{dpi} DPI").into();
            }
        }
    }

    pub(super) fn reads_battery(&self) -> bool {
        self.battery.is_some() || self.awaits_battery
    }

    pub(super) fn is_low(&self, threshold: u8) -> bool {
        !self.charging && !self.level_due && self.battery.is_some_and(|level| level.round() <= f64::from(threshold))
    }

    pub(super) fn is_full(&self, latest: Option<f64>) -> bool {
        self.full || self.charging && !self.level_due && latest.is_some_and(|level| level >= 99.5)
    }

    pub(super) fn status_banner_text(&self) -> Option<String> {
        if let Some(note) = self.status_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(crate::i18n::lookup(note).map(str::to_string).unwrap_or_else(|| note.to_string()));
        }
        if !self.settings_ready {
            return Some(
                crate::i18n::t(
                    "Connected to the receiver, but the device did not answer settings reads. Wake the device and reconnect.",
                )
                .to_string(),
            );
        }
        None
    }

    pub(super) fn from_status(s: &serde_json::Value, controls: Option<crate::hid::Controls>, tabs: crate::hid::Tabs) -> Self {
        let num = |k: &str| s.get(k).and_then(|v| v.as_f64());
        let strings = |k: &str| -> Vec<String> {
            s.get(k)
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };
        let ui_flag = |k: &str| s.get("ui").and_then(|u| u.get(k)).and_then(|v| v.as_bool()).unwrap_or(false);
        let battery_state = s.get("batteryState").and_then(|v| v.as_str()).unwrap_or_default();
        Self {
            keyboard: s
                .get("keyboardFeatures")
                .and_then(|f| serde_json::from_value(f.clone()).ok())
                .unwrap_or_default(),
            dpi_y: num("dpiY"),
            separate_axes: s.get("supportsSeparateDpiAxes").and_then(|v| v.as_bool()).unwrap_or(false),
            polling_read_only: ui_flag("pollingReadOnly"),
            hide_lod_low: ui_flag("hideLodLow"),
            lod_requires_surface: ui_flag("lodRequiresSurface"),
            onboard_profiles: s
                .get("onboardProfileFormat")
                .and_then(|f| f.get("supported"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                && s.get("brand").and_then(|b| b.as_str()) == Some("Logitech"),
            onboard_profiles_writable: s
                .get("onboardProfileFormat")
                .and_then(|f| f.get("writable"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            onboard_factory: s
                .get("onboardProfileFormat")
                .and_then(|f| f.get("factory"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            onboard_profile_format_id: s
                .get("onboardProfileFormat")
                .and_then(|f| f.get("id").or_else(|| f.get("formatId")))
                .and_then(|v| v.as_u64()),
            mode: s.get("deviceMode").and_then(|v| v.as_str()).map(str::to_string),
            tabs,
            controls,
            polling_rates: s
                .get("supportedPollingRates")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect())
                .unwrap_or_default(),
            lod: s.get("liftOffDistance").and_then(|v| v.as_str()).map(str::to_string),
            lod_options: strings("supportedLiftOffDistances"),
            surface: s.get("gamingSurfaceMode").and_then(|v| v.as_str()).map(str::to_string),
            battery: num("batteryPercent"),
            awaits_battery: s.get("awaitsBattery").and_then(|v| v.as_bool()).unwrap_or(false),
            charging: battery_state.starts_with("Charging") || battery_state == "Almost full",
            full: battery_state == "Full",
            level_due: false,
            charge_heard: None,
            dpi: num("dpi"),
            polling_hz: num("pollingRateHz"),
            connection: s.get("connectionType").and_then(|v| v.as_str()).map(str::to_string),
            unit_id: s.get("unitId").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_string),
            firmware: s
                .get("firmware")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            settings_ready: s
                .get("ui")
                .and_then(|u| u.get("settingsReady"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            values_verified: s
                .get("ui")
                .and_then(|u| u.get("valuesVerified"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            status_note: s
                .get("ui")
                .and_then(|u| u.get("statusNote"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        }
    }
}

#[cfg(test)]
impl Tile {
    pub(super) fn test_mouse(key: &str, lighting: Option<crate::hid::LightingSpec>) -> Self {
        let mut read = DeviceReadout::from_status(&serde_json::json!({}), None, Default::default());
        read.tabs.lighting = lighting;
        Self {
            keyboard: false,
            key: key.into(),
            name: String::new(),
            default_name: String::new(),
            brand: "Logitech".into(),
            display_brand: "Logitech".into(),
            art: None,
            stock_art: None,
            side_art: None,
            status: TileStatus::Connected(read),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DeviceReadout;

    fn readout(state: &str) -> DeviceReadout {
        DeviceReadout::from_status(&serde_json::json!({ "batteryState": state }), None, Default::default())
    }

    fn staged(verified: bool, active: u64, stages: &[f64], dpi: f64) -> DeviceReadout {
        let mut controls = vec![serde_json::json!({ "id": "perf.dpiStage", "kind": "choice", "label": "Active stage", "current": active })];
        controls.extend(stages.iter().enumerate().map(|(i, dpi)| serde_json::json!({ "id": format!("perf.info.stage{i}"), "kind": "info", "label": "Stage", "current": format!("{dpi} DPI") })));
        let tabs = serde_json::from_value(serde_json::json!({ "performance": [{ "title": "DPI stages", "controls": controls }] })).unwrap();
        DeviceReadout::from_status(&serde_json::json!({ "dpi": dpi, "pollingRateHz": 1000, "ui": { "valuesVerified": verified } }), None, tabs)
    }

    fn write(r: &mut DeviceReadout, id: &str, value: serde_json::Value) {
        let before = r.active_stage();
        r.tabs.controls_mut().find(|c| c.id == id).unwrap().current = value;
        r.follow_stage_write(id, before);
    }

    #[test]
    fn a_picked_stage_sets_the_dpi() {
        let mut r = staged(false, 1, &[600.0, 1200.0, 2400.0], 1200.0);
        write(&mut r, "perf.dpiStage", 2.into());
        assert_eq!(r.dpi, Some(2400.0));
        write(&mut r, "perf.dpiStage", 0.into());
        assert_eq!(r.dpi, Some(600.0));
    }

    #[test]
    fn a_dpi_set_on_a_stage_is_still_there_when_the_stage_is_picked_again() {
        let mut r = staged(false, 0, &[600.0, 1200.0], 600.0);
        r.dpi = Some(1000.0);
        r.note_stage_dpi();
        write(&mut r, "perf.dpiStage", 1.into());
        assert_eq!(r.dpi, Some(1200.0));
        write(&mut r, "perf.dpiStage", 0.into());
        assert_eq!(r.dpi, Some(1000.0));
    }

    #[test]
    fn a_mouse_that_reports_its_stages_keeps_their_text_until_it_is_read() {
        let mut r = staged(true, 1, &[400.0, 800.0, 3200.0], 800.0);
        r.dpi = Some(3200.0);
        r.note_stage_dpi();
        let text = r.tabs.controls().find(|c| c.id == "perf.info.stage1").map(|c| c.current.clone());
        assert_eq!(text, Some("800 DPI".into()));
    }

    #[test]
    fn only_the_active_stage_changes_the_dpi() {
        let mut r = staged(false, 1, &[], 1200.0);
        for (i, dpi) in [600, 1200, 2400].into_iter().enumerate() {
            let slider = serde_json::json!({ "id": format!("perf.stage.x.{i}"), "kind": "number", "label": "Stage", "current": dpi });
            r.tabs.performance[0].controls.push(serde_json::from_value(slider).unwrap());
        }
        write(&mut r, "perf.stage.x.2", 5500.into());
        assert_eq!(r.dpi, Some(1200.0));
        write(&mut r, "perf.stage.x.1", 1300.into());
        assert_eq!((r.dpi, r.dpi_y), (Some(1300.0), None));
        r.dpi = Some(1400.0);
        r.note_stage_dpi();
        write(&mut r, "perf.dpiStage", 0.into());
        assert_eq!(r.dpi, Some(600.0));
        write(&mut r, "perf.dpiStage", 1.into());
        assert_eq!(r.dpi, Some(1400.0));
        write(&mut r, "perf.dpiStage", serde_json::Value::Null);
        assert_eq!(r.dpi, Some(1400.0));
    }

    #[test]
    fn a_stage_shown_only_as_text_or_with_its_own_y_still_sets_the_dpi() {
        let tabs = |controls: serde_json::Value| serde_json::from_value(serde_json::json!({ "performance": [{ "title": "DPI stages", "controls": controls }] })).unwrap();
        let active = serde_json::json!({ "id": "perf.dpiStage", "kind": "choice", "label": "Active stage", "current": 0 });
        let text = |i: u8, dpi: &str| serde_json::json!({ "id": format!("perf.info.stage{i}"), "kind": "info", "label": "Stage", "current": dpi });
        let mut r = DeviceReadout::from_status(&serde_json::json!({ "dpi": 800, "dpiY": 800 }), None, tabs(serde_json::json!([active, text(0, "800 DPI"), text(1, "1600 DPI")])));
        write(&mut r, "perf.dpiStage", 1.into());
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.0), Some(1600.0)));
        let axis = |axis: &str, i: u8, dpi: u32| serde_json::json!({ "id": format!("perf.stage.{axis}.{i}"), "kind": "number", "label": "Stage", "current": dpi });
        let mut r = DeviceReadout::from_status(
            &serde_json::json!({ "dpi": 800, "dpiY": 900, "supportsSeparateDpiAxes": true }),
            None,
            tabs(serde_json::json!([active, axis("x", 0, 800), axis("y", 0, 900), axis("x", 1, 1600), axis("y", 1, 1700)])),
        );
        write(&mut r, "perf.dpiStage", 1.into());
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.0), Some(1700.0)));
    }

    #[test]
    fn readout_maps_keyboard_battery_fields() {
        let r = DeviceReadout::from_status(
            &serde_json::json!({
                "batteryPercent": 2,
                "batteryState": "Discharging",
                "firmware": ["Firmware: 1.2.3"],
            }),
            None,
            Default::default(),
        );
        assert_eq!(r.battery, Some(2.0));
        assert!(!r.charging && !r.full);
        assert_eq!(r.firmware, vec!["Firmware: 1.2.3".to_string()]);
    }

    #[test]
    fn readout_maps_full_and_almost_full() {
        let almost = readout("Almost full");
        assert!(almost.charging && !almost.full);
        let full = readout("Full");
        assert!(full.full && !full.charging);
        let slow = readout("Charging slowly");
        assert!(slow.charging && !slow.full);
        let draining = readout("Discharging");
        assert!(!draining.charging && !draining.full);
    }
}
