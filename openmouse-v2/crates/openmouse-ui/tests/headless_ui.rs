use openmouse_core::engine::{EngineCmd, EngineEvent, OmarchyThemeSeed};
use openmouse_core::{GameProfile, PendingWarning};
use openmouse_protocol::{mock_readouts, parse_mock_env};
use openmouse_ui::theme::{CATPPUCCIN_LATTE_SEED, build_kit};
use openmouse_ui::{AppState, Nav, view};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Once;

static ENV_ONCE: Once = Once::new();

fn runtime() -> Runtime<AppState> {
    ENV_ONCE.call_once(|| {
        std::env::set_var("OPENMOUSE_MOCK", "slx,kb!");
    });
    let spec = parse_mock_env("slx,kb!");
    assert!(spec.suppress_real_hid);
    let readouts = mock_readouts(&spec);
    assert_eq!(readouts.len(), 2);
    let state = AppState::with_readouts(readouts);
    let env = Env { system_dark: true, scale: 2.0 };
    Runtime::new(state, view, (920.0, 620.0), env)
}

fn click(rt: &mut Runtime<AppState>, key: &str) {
    if let Some((x, y)) = rt.find(key) {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
}

fn key(rt: &mut Runtime<AppState>, ev: KeyEvent) {
    rt.key(ev);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
}

fn text_key(s: &str) -> KeyEvent {
    KeyEvent { key: Key::Text(s.into()), mods: Mods::default() }
}

#[test]
fn ui_devices_mocha_layout() {
    let mut rt = runtime();
    rt.frame(0.0);
    let tile = rt
        .presented("om/sidebar/device_046d_c547")
        .expect("slx sidebar tile mounted");
    assert!(tile.0[0] >= 0.0 && tile.0[0] + tile.0[2] <= 920.0, "tile within window: {tile:?}");
    assert!(tile.0[2] > 0.0 && tile.0[3] > 0.0, "tile rect non-empty: {tile:?}");
    let polling = rt.presented("om/ctrl/wrap/polling_rate").expect("polling control mounted");
    assert!(polling.0[2] > 0.0 && polling.0[3] > 0.0, "polling rect: {polling:?}");
    assert!(rt.accessibility_json().to_string().contains("1000 Hz"), "polling label rendered");
    let scroll = rt.presented("om/device/scroll").expect("device scroll viewport");
    assert!(scroll.0[3] > 0.0, "scroll viewport height: {scroll:?}");
}

#[test]
fn ui_omarchy_light_swap() {
    let mut rt = runtime();
    rt.state.omarchy_theme = None;
    rt.state.settings.sync_omarchy_theme = true;
    rt.frame(0.0);
    let dark = build_kit(&rt.state, true);
    assert!(dark.c.page.luminance() < 0.2, "dark page luminance {}", dark.c.page.luminance());
    {
        let mut q = rt.state.event_queue.lock().expect("queue lock");
        q.push_back(EngineEvent::OmarchyThemeChanged(Some(OmarchyThemeSeed {
            theme_name: "catppuccin-latte".into(),
            bg: CATPPUCCIN_LATTE_SEED.0,
            fg: CATPPUCCIN_LATTE_SEED.1,
            accent: CATPPUCCIN_LATTE_SEED.2,
            is_light: true,
        })));
    }
    assert!(rt.state.poll_events());
    assert!(rt.state.omarchy_theme.as_ref().map(|s| s.is_light).unwrap_or(false));
    let light = build_kit(&rt.state, true);
    assert!(light.c.page.luminance() > 0.7, "light page luminance {}", light.c.page.luminance());
}

#[test]
fn ui_override_lock_banner() {
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx,kb!")));
    let device_key = state.selected_key.clone().expect("selected device");
    state.profiles.set(
        "VALORANT",
        &device_key,
        GameProfile::new(BTreeMap::from([("dpi".into(), json!(1600))])),
    );
    state.profiles.mark_override("VALORANT", &device_key);
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (920.0, 620.0), env);
    rt.frame(0.0);
    assert!(rt.presented("om/device/override_banner").is_some(), "override banner mounted");
    let (tx, rx) = std::sync::mpsc::channel();
    rt.state.cmd_tx = Some(tx);
    rt.state.active_nav = Nav::Profiles;
    rt.frame(0.0);
    click(&mut rt, "profiles/delete/VALORANT_046d_c547");
    match rx.try_recv() {
        Err(_) => {}
        Ok(cmd) => panic!("locked delete must not emit a command, got {cmd:?}"),
    }
}

#[test]
fn ui_confirm_dialog_and_escape() {
    let mut rt = runtime();
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    rt.state.pending_warning = Some(PendingWarning {
        key: "046d:c547".into(),
        control_id: "button.0".into(),
        value: json!("Right click"),
        message: "Remapping left click may strand the cursor.".into(),
    });
    click(&mut rt, "om/sidebar/device_feed_0001");
    assert!(rt.presented("confirm_write-dialog").is_some(), "confirm dialog mounted");
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(rt.state.pending_warning.is_none(), "Escape cleared pending warning");
    for _ in 0..120 { rt.frame(1.0 / 60.0); }
    assert!(rt.presented("confirm_write-dialog").is_none(), "dialog unmounted after Escape");
}

#[test]
fn ui_command_palette_and_shortcuts() {
    let mut rt = runtime();
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    key(&mut rt, KeyEvent { key: Key::Command('k'), mods: Mods::default() });
    assert!(rt.state.palette_open, "Ctrl+K opened palette");
    assert!(rt.presented("om/palette-dialog").is_some(), "palette dialog mounted");
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(!rt.state.palette_open, "Escape closed palette");
    key(&mut rt, text_key("2"));
    assert_eq!(rt.state.active_nav, Nav::Profiles);
    key(&mut rt, text_key("3"));
    assert_eq!(rt.state.active_nav, Nav::Lab);
    key(&mut rt, text_key("4"));
    assert_eq!(rt.state.active_nav, Nav::Settings);
    key(&mut rt, text_key("1"));
    assert_eq!(rt.state.active_nav, Nav::Devices);
}

#[test]
fn headless_text_control_uses_textedit_state() {
    let mut readout = mock_readouts(&parse_mock_env("slx")).remove(0);
    readout.controls.push(openmouse_protocol::ControlSpec::text(
        "profile_name",
        "Profile name",
        "Profiles",
        "Default",
    ));
    let readout = readout.finish();
    let mut state = AppState::with_readouts(vec![readout]);
    state.active_tab = "Profiles".into();
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (920.0, 620.0), env);
    let _ = rt.state.poll_events();
    rt.frame(0.0);
    assert_eq!(
        rt.state.text_edits.get("profile_name").map(|e| e.text.as_str()),
        Some("Default"),
        "TextEdit draft seeded for Text control"
    );
    assert!(rt.presented("om/ctrl/profile_name").is_some(), "TextInput control mounted");
}

#[test]
fn state_mutate_settings_emits_save_command() {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel();
    let mut state = AppState::new();
    state.cmd_tx = Some(tx);
    state.mutate_settings(|st| st.opacity = 55);
    assert_eq!(state.settings.opacity, 55);
    match rx.try_recv() {
        Ok(EngineCmd::SaveSettings(saved)) => {
            assert_eq!(saved.opacity, 55);
        }
        other => panic!("expected SaveSettings command, got {other:?}"),
    }
    state.mutate_settings(|st| st.opacity = 5);
    assert_eq!(state.settings.opacity, 40);
}

#[test]
fn staged_writes_dedup_discard_apply() {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel();
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx")));
    state.cmd_tx = Some(tx);
    state.settings.apply_instantly = false;
    let key = state.selected_key.clone().expect("selected");
    state.send_write(&key, "dpi", json!(1600), false);
    state.send_write(&key, "dpi", json!(3200), false);
    state.send_write(&key, "polling_rate", json!(500), false);
    assert_eq!(state.staged_writes.len(), 2, "dedup by control_id");
    assert_eq!(state.staged_writes[0].2, json!(3200), "newest wins");
    state.discard_staged();
    assert!(state.staged_writes.is_empty());
    assert!(rx.try_recv().is_err(), "discard sent nothing");
    state.send_write(&key, "dpi", json!(1600), false);
    state.send_write(&key, "polling_rate", json!(500), false);
    state.apply_staged();
    assert!(state.staged_writes.is_empty());
    let mut got = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        got.push(cmd);
    }
    assert_eq!(got.len(), 2, "batch apply sent both edits: {got:?}");
}

#[test]
fn ui_dpi_curve_and_mouse_map() {
    let readouts = mock_readouts(&parse_mock_env("slx,kb!"));
    let state = AppState::with_readouts(readouts);
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (920.0, 620.0), env);
    rt.frame(0.0);
    let curve = rt.presented("om/dpi/canvas_wrap").expect("dpi curve canvas mounted");
    assert!(curve.0[2] > 0.0 && curve.0[3] > 0.0, "curve rect: {curve:?}");
    assert!(rt.presented("om/dpi/node_2").is_some(), "active stage node mounted");
    rt.state.active_tab = "Buttons".into();
    click(&mut rt, "om/sidebar/nav_devices");
    let map = rt.presented("om/mouse_map/shape").expect("mouse map canvas mounted");
    assert!(map.0[2] > 0.0 && map.0[3] > 0.0, "mouse map rect: {map:?}");
    assert!(rt.find("om/mouse_map/zone_lmb").is_some(), "LMB zone clickable");
    // Zones render only for controls the device exposes: the mock Superlight
    // has no M4 button, so its zone is absent and its row reads Unsupported.
    assert!(rt.find("om/mouse_map/bind_side4").is_some(), "Side 4 row present (unsupported or bound)");
}

#[test]
fn ui_staged_writes_bar() {
    let mut rt = runtime();
    rt.frame(0.0);
    rt.state.settings.apply_instantly = false;
    let key = rt.state.selected_key.clone().expect("selected");
    rt.state.send_write(&key, "polling_rate", json!(500), false);
    assert_eq!(rt.state.staged_writes.len(), 1);
    click(&mut rt, "om/sidebar/device_feed_0001");
    assert!(rt.presented("om/staged-bar/pill").is_some(), "staged bar pill mounted");
    assert!(rt.accessibility_json().to_string().contains("unsaved change"));
    click(&mut rt, "om/staged-bar/discard");
    assert!(rt.state.staged_writes.is_empty(), "discard cleared staged writes");
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert!(rt.presented("om/staged-bar/pill").is_none(), "staged bar gone after discard");
}

#[test]
fn ui_hardware_lab_tabs() {
    let mut rt = runtime();
    rt.on_key = Some(openmouse_ui::on_key);
    for _ in 0..64 {
        rt.state.poll_samples.push_back(1.0);
        rt.state.switch_samples.push_back(100.0);
    }
    rt.frame(0.0);
    key(&mut rt, text_key("3"));
    assert_eq!(rt.state.active_nav, Nav::Lab, "key 3 opens Hardware Lab");
    let polling = rt.presented("om/lab/polling_canvas").expect("oscilloscope canvas");
    assert!(polling.0[2] > 0.0 && polling.0[3] > 0.0, "polling canvas rect: {polling:?}");
    rt.state.lab_tab = 1;
    click(&mut rt, "om/sidebar/nav_lab");
    let switches = rt.presented("om/lab/switches_canvas").expect("switch histogram canvas");
    assert!(switches.0[2] > 0.0 && switches.0[3] > 0.0, "switch canvas rect: {switches:?}");
    rt.state.lab_tab = 2;
    click(&mut rt, "om/sidebar/nav_lab");
    assert!(rt.find("om/lab/cal_toggle").is_some(), "calibrator toggle mounted");
    rt.state.lab_tab = 3;
    click(&mut rt, "om/sidebar/nav_lab");
    assert!(rt.presented("om/lab/usb_list").is_some(), "usb radar list mounted");
}

#[test]
fn ui_context_ribbon_and_omarchy() {
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx,kb!")));
    let device_key = state.selected_key.clone().expect("selected");
    state.profiles.set(
        "VALORANT",
        &device_key,
        GameProfile::new(BTreeMap::from([("polling_rate".into(), json!(4000))])),
    );
    state.profiles.mark_override("VALORANT", &device_key);
    state.active_game = Some("VALORANT".into());
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (920.0, 620.0), env);
    rt.frame(0.0);
    let ribbon = rt.presented("om/ribbon").expect("context ribbon mounted");
    assert!(ribbon.0[3] > 0.0, "ribbon rect: {ribbon:?}");
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("VALORANT"), "ribbon shows active game: {tree}");
    assert!(tree.contains("Focus Active"), "ribbon shows focus state: {tree}");
    rt.state.omarchy_theme = None;
    rt.state.settings.sync_omarchy_theme = true;
    let dark = build_kit(&rt.state, true);
    assert!(dark.c.page.luminance() < 0.2);
    {
        let mut q = rt.state.event_queue.lock().expect("queue lock");
        q.push_back(EngineEvent::OmarchyThemeChanged(Some(OmarchyThemeSeed {
            theme_name: "catppuccin-latte".into(),
            bg: CATPPUCCIN_LATTE_SEED.0,
            fg: CATPPUCCIN_LATTE_SEED.1,
            accent: CATPPUCCIN_LATTE_SEED.2,
            is_light: true,
        })));
    }
    assert!(rt.state.poll_events());
    let light = build_kit(&rt.state, true);
    assert!(light.c.page.luminance() > 0.7, "light luminance {}", light.c.page.luminance());
}

#[test]
fn staged_batch_with_dangerous_edit_sends_nothing_until_confirmed() {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel();
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx")));
    state.cmd_tx = Some(tx);
    state.settings.apply_instantly = false;
    let key = state.selected_key.clone().expect("selected");
    state.send_write(&key, "polling_rate", json!(500), false);
    state.send_write(&key, "button.0", json!("Right click"), false);
    assert_eq!(state.staged_writes.len(), 2);
    state.apply_staged();
    assert!(state.pending_warning.is_some(), "dangerous edit prompted before dispatch");
    assert_eq!(state.staged_writes.len(), 2, "batch intact after pre-flight stop");
    match rx.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => {}
        other => panic!("nothing must be sent before confirm, got {other:?}"),
    }
    state.confirm_pending();
    assert!(state.pending_warning.is_none());
    let mut confirmed_count = 0;
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            EngineCmd::Write { confirmed, .. } if confirmed => confirmed_count += 1,
            other => panic!("expected confirmed writes, got {other:?}"),
        }
    }
    assert_eq!(confirmed_count, 2, "whole batch sent confirmed");
    assert!(state.staged_writes.is_empty());
}

#[test]
fn ui_lab_empty_state_no_panic() {
    std::env::remove_var("OPENMOUSE_MOCK");
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx")));
    state.active_nav = Nav::Lab;
    assert!(state.poll_samples.is_empty(), "no synthetic seeding without mock env");
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (920.0, 620.0), env);
    rt.frame(0.0);
    let polling = rt.presented("om/lab/polling_canvas").expect("empty polling canvas mounted");
    assert!(polling.0[2] > 0.0 && polling.0[3] > 0.0);
    for tab in 1..4usize {
        rt.state.lab_tab = tab;
        click(&mut rt, "om/sidebar/nav_lab");
    }
    assert!(rt.presented("om/lab/usb_list").is_some(), "usb tab renders empty-state safely");
}

#[test]
fn ui_lab_shows_mock_badge_under_mock_env() {
    std::env::set_var("OPENMOUSE_MOCK", "slx,kb!");
    let mut rt = runtime();
    rt.frame(0.0);
    click(&mut rt, "om/sidebar/nav_lab");
    assert!(rt.find("om/lab/mock_badge").is_some(), "Mock Signal badge under OPENMOUSE_MOCK");
    assert!(rt.accessibility_json().to_string().contains("Mock Signal"));
}
