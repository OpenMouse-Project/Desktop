pub mod app;
pub mod client;
pub mod state;
pub mod theme;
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
                s.active_nav = Nav::Lab;
                s.lab_tab = 3;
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
        ],
        ..rune::AppSpec::new("OpenMouse", (1080.0, 700.0), AppState::new, view)
    }
}
