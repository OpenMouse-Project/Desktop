pub mod app;
pub mod client;
pub mod i18n;
pub mod state;
pub mod state_extras;
pub mod theme;
pub mod themes_catalog;
pub mod view;

pub use app::{on_key, view};
pub use state::{AppState, Nav, attach_worker, poll, setup};

pub fn app_spec() -> rune::AppSpec<AppState> {
    rune::AppSpec::<AppState> {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((860.0, 560.0)),
        scenes: &[
            ("devices", |s: &mut AppState| s.active_nav = Nav::Devices),
            ("profiles", |s: &mut AppState| s.active_nav = Nav::Profiles),
            ("settings", |s: &mut AppState| s.active_nav = Nav::Settings),
            ("confirm", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.pending_warning = Some(openmouse_core::PendingWarning {
                    key: s.selected_key.clone().unwrap_or_else(|| "046d:c547".into()),
                    control_id: "button.0".into(),
                    value: serde_json::json!("Right click"),
                    message: "Remapping left click away from its default can strand the cursor; a restore edit stays available.".into(),
                });
            }),
            ("omarchy-light", |s: &mut AppState| {
                s.settings.sync_omarchy_theme = true;
                s.omarchy_theme = Some(openmouse_core::engine::OmarchyThemeSeed {
                    theme_name: "catppuccin-latte".into(),
                    bg: crate::theme::CATPPUCCIN_LATTE_SEED.0,
                    fg: crate::theme::CATPPUCCIN_LATTE_SEED.1,
                    accent: crate::theme::CATPPUCCIN_LATTE_SEED.2,
                    is_light: true,
                });
            }),
            ("locked", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                if let Some(key) = s.selected_key.clone() {
                    let mut p = openmouse_core::GameProfile::new(std::collections::BTreeMap::from([
                        ("dpi".into(), serde_json::json!(1600)),
                    ]));
                    p.auto_apply = true;
                    s.profiles.set("VALORANT", &key, p);
                    s.profiles.mark_override("VALORANT", &key);
                    s.active_game = Some("VALORANT".into());
                }
            }),
            ("palette", |s: &mut AppState| {
                s.palette_open = true;
            }),
            ("lab", |s: &mut AppState| s.active_nav = Nav::Lab),
            ("lab-usb", |s: &mut AppState| {
                // Legacy alias: USB topology now lives on the USB Routing page.
                s.active_nav = Nav::UsbRouting;
            }),
            ("usb-routing", |s: &mut AppState| {
                s.active_nav = Nav::UsbRouting;
            }),
            ("usb-routing-inspect", |s: &mut AppState| {
                s.active_nav = Nav::UsbRouting;
                s.usb_controllers = openmouse_platform::usb_topology::scan();
                s.usb_inspect = s
                    .usb_controllers
                    .iter()
                    .flat_map(|c| c.devices.iter())
                    .find(|d| d.is_mouse_like)
                    .map(|d| d.port_label.clone());
            }),
            ("usb-routing-reduce", |s: &mut AppState| {
                s.active_nav = Nav::UsbRouting;
                s.settings.reduce_motion = true;
            }),
            ("lab-switches", |s: &mut AppState| {
                s.active_nav = Nav::Lab;
                s.lab_tab = 1;
            }),
            ("lab-calibrator", |s: &mut AppState| {
                s.active_nav = Nav::Lab;
                s.lab_tab = 2;
            }),
            ("staged", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.settings.apply_instantly = false;
                if let Some(k) = s.selected_key.clone() {
                    s.staged_writes.push((k.clone(), "dpi".into(), serde_json::json!(3200)));
                    s.staged_writes.push((k, "polling_rate".into(), serde_json::json!(500)));
                }
            }),
            ("mouse-map", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Buttons".into();
                s.mouse_zone = Some("lmb".into());
            }),
            ("profiles-locked", |s: &mut AppState| {
                s.active_nav = Nav::Profiles;
                if let Some(key) = s.selected_key.clone() {
                    let mut p = openmouse_core::GameProfile::new(std::collections::BTreeMap::from([
                        ("dpi".into(), serde_json::json!(1600)),
                        ("polling_rate".into(), serde_json::json!(1000)),
                    ]));
                    p.auto_apply = true;
                    s.profiles.set("VALORANT", &key, p);
                    s.profiles.mark_override("VALORANT", &key);
                    s.active_game = Some("VALORANT".into());
                }
            }),
            ("anim-speed", |s: &mut AppState| {
                s.anim_speed = 0.2;
            }),
            ("reduce-motion", |s: &mut AppState| {
                s.settings.reduce_motion = true;
            }),
            ("compact-off", |s: &mut AppState| {
                s.settings.compact_density = false;
            }),
            ("palette-row2", |s: &mut AppState| {
                s.palette_open = true;
                s.palette_sel = 1;
            }),
            ("usb-routing-active", |s: &mut AppState| {
                s.active_nav = Nav::UsbRouting;
                s.usb_active_only = true;
            }),
            ("profiles-armed", |s: &mut AppState| {
                // Unlocked profile with Delete armed (first click done, awaiting confirm).
                s.active_nav = Nav::Profiles;
                if let Some(key) = s.selected_key.clone() {
                    let mut p = openmouse_core::GameProfile::new(std::collections::BTreeMap::from([
                        ("dpi".into(), serde_json::json!(1600)),
                        ("polling_rate".into(), serde_json::json!(1000)),
                    ]));
                    p.auto_apply = true;
                    s.profiles.set("VALORANT", &key, p);
                    let id = format!("VALORANT|{key}");
                    s.profile_sel = Some(id.clone());
                    s.profile_delete_arm = Some(id);
                }
            }),
            ("devices-home", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.devices_mode = state_extras::DevicesViewMode::HomeShelf;
            }),
            ("overview", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Overview".into();
            }),
            ("macros", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Macros".into();
            }),
            ("lighting", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Lighting".into();
            }),
            ("advanced", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Advanced".into();
                s.settings.expand_advanced_editors = true;
            }),
            ("diagnostics", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                s.active_tab = "Diagnostics".into();
            }),
            ("keyboard-he", |s: &mut AppState| {
                s.active_nav = Nav::Devices;
                if let Some((k, _)) = s.tiles.iter().find(|(_, t)| t.readout().map(|r| r.is_keyboard).unwrap_or(false)) {
                    s.selected_key = Some(k.clone());
                }
                s.active_tab = "Keyboard".into();
                s.keyboard.subtab = 1;
                s.keyboard.selected_keys = vec![16, 29, 30, 31];
            }),
            ("daemon-status", |s: &mut AppState| {
                s.modal = state_extras::ActiveModal::DaemonStatus;
            }),
        ],
        ..rune::AppSpec::new("OpenMouse", (1080.0, 700.0), AppState::new, view)
    }
}
