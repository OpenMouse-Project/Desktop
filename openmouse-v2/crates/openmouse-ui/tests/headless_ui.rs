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
    // has no M4 button, so unsupported rows collapse behind the disclosure (S-Class §1.4).
    assert!(rt.find("om/mouse_map/bind_side4").is_none(), "Side 4 row collapsed by default");
    assert!(rt.find("om/mouse_map/unsupported_toggle").is_some(), "unsupported disclosure mounted");
    click(&mut rt, "om/mouse_map/unsupported_toggle");
    assert!(rt.find("om/mouse_map/bind_side4").is_some(), "Side 4 row revealed after expanding disclosure");
}

#[test]
fn ui_staged_writes_bar() {
    let mut rt = runtime();
    rt.frame(0.0);
    rt.state.settings.apply_instantly = false;
    let dev_key = rt.state.selected_key.clone().expect("selected");
    rt.state.send_write(&dev_key, "polling_rate", json!(500), false);
    assert_eq!(rt.state.staged_writes.len(), 1);
    click(&mut rt, "om/sidebar/device_feed_0001");
    assert!(rt.presented("om/staged-bar/pill").is_some(), "staged bar pill mounted");
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("staged change"), "staged footer names the count: {tree}");
    assert!(tree.contains("Polling 1000"), "staged footer shows the exact diff: {tree}");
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
    // USB topology moved to its own page (sidebar key 5).
    rt.state.active_nav = Nav::UsbRouting;
    click(&mut rt, "om/sidebar/nav_usb_routing");
    assert!(rt.presented("usb/map_card").is_some(), "usb routing map mounted");
    assert!(rt.find("usb/wires").is_some(), "wire layer mounted");
    assert!(rt.find("usb/cpu").is_some(), "cpu node mounted");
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
    // Locked (S-Class Task 4): no top ribbon and no sidebar-footer duplicate —
    // the single Locked badge lives in the Profiles inspector header.
    assert!(rt.presented("om/ribbon").is_none(), "locked active game renders no ribbon duplicate");
    assert!(rt.presented("om/sidebar/footer_auto").is_none(), "locked renders no sidebar footer duplicate");
    rt.state.active_nav = Nav::Profiles;
    rt.frame(0.5);
    assert!(rt.presented("om/profiles/inspector_locked").is_some(), "inspector header Locked badge mounted");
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
    for tab in 1..3usize {
        rt.state.lab_tab = tab;
        click(&mut rt, "om/sidebar/nav_lab");
    }
    rt.state.active_nav = Nav::UsbRouting;
    click(&mut rt, "om/sidebar/nav_usb_routing");
    assert!(rt.presented("usb/map_card").is_some(), "usb routing renders empty-state safely");
}

#[test]
fn ui_palette_keyboard_navigation_and_ctrl_enter_apply() {
    let mut rt = runtime();
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    // Ctrl+Enter applies staged writes.
    rt.state.settings.apply_instantly = false;
    let dev_key = rt.state.selected_key.clone().expect("selected");
    rt.state.send_write(&dev_key, "polling_rate", json!(500), false);
    assert_eq!(rt.state.staged_writes.len(), 1);
    key(&mut rt, KeyEvent { key: Key::Enter, mods: Mods { ctrl: true, ..Default::default() } });
    assert!(rt.state.staged_writes.is_empty(), "Ctrl+Enter applied the staged batch");
    // Palette: Down moves the selection, Enter executes the highlighted row.
    key(&mut rt, KeyEvent { key: Key::Command('k'), mods: Mods::default() });
    assert!(rt.state.palette_open);
    assert_eq!(rt.state.palette_sel, 0);
    key(&mut rt, KeyEvent { key: Key::Down, mods: Mods::default() });
    assert_eq!(rt.state.palette_sel, 1, "Down moved palette selection");
    key(&mut rt, KeyEvent { key: Key::Enter, mods: Mods::default() });
    assert!(!rt.state.palette_open, "Enter executed and closed the palette");
    assert_eq!(rt.state.selected_key.as_deref(), Some("feed:0001"), "second palette row switches device");
}

#[test]
fn ui_palette_autoscroll_keeps_selection_visible() {
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx,kb!")));
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (1080.0, 700.0), env);
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    key(&mut rt, KeyEvent { key: Key::Command('k'), mods: Mods::default() });
    assert!(rt.state.palette_open);
    for _ in 0..10 {
        key(&mut rt, KeyEvent { key: Key::Down, mods: Mods::default() });
    }
    for _ in 0..60 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.state.palette_sel, 10);
    let sel_key = rt.state.palette_items()[10].key.clone();
    let row = rt.presented(&sel_key).unwrap_or_else(|| panic!("selected row {sel_key} presented"));
    let view_rect = rt.presented("om/palette/scroll").expect("palette viewport presented");
    let (ry, rh) = (row.0[1], row.0[3]);
    assert!(
        ry >= view_rect.0[1] - 0.5 && ry + rh <= view_rect.0[1] + view_rect.0[3] + 0.5,
        "selected row {sel_key} rect y={ry} h={rh} inside palette viewport {view_rect:?} (scrolled)"
    );
}

#[test]
fn ui_palette_jk_type_into_filter_arrows_and_ctrl_n_navigate() {
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx,kb!")));
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (1080.0, 700.0), env);
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    key(&mut rt, KeyEvent { key: Key::Command('k'), mods: Mods::default() });
    assert!(rt.state.palette_open);
    // Bare k/j must type into the filter, not navigate (S-Class Task 1).
    for ch in ["k", "e", "y"] {
        key(&mut rt, text_key(ch));
    }
    assert_eq!(rt.state.palette_query.text, "key", "j/k/letters append to the filter query");
    assert_eq!(rt.state.palette_sel, 0, "typing j/k must not move selection");
    let items = rt.state.palette_items();
    assert!(
        items.first().map(|i| i.label.contains("VIA Keyboard")).unwrap_or(false),
        "top match for \"key\" is VIA Keyboard: {:?}",
        items.iter().map(|i| i.label.clone()).collect::<Vec<_>>()
    );
    // Clear the query, then ArrowDown and Ctrl+N both move selection.
    for _ in 0..3 {
        key(&mut rt, KeyEvent { key: Key::Backspace, mods: Mods::default() });
    }
    assert_eq!(rt.state.palette_query.text, "");
    assert_eq!(rt.state.palette_sel, 0);
    key(&mut rt, KeyEvent { key: Key::Down, mods: Mods::default() });
    assert_eq!(rt.state.palette_sel, 1, "ArrowDown moves selection");
    key(&mut rt, KeyEvent { key: Key::Command('n'), mods: Mods { ctrl: true, cmd: true, ..Default::default() } });
    assert_eq!(rt.state.palette_sel, 2, "Ctrl+N moves selection");
}

#[test]
fn ui_u_undoes_last_staged_change() {
    let mut rt = runtime();
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    rt.state.settings.apply_instantly = false;
    let dev_key = rt.state.selected_key.clone().expect("selected");
    rt.state.send_write(&dev_key, "polling_rate", json!(500), false);
    rt.state.send_write(&dev_key, "dpi", json!(3200), false);
    assert_eq!(rt.state.staged_writes.len(), 2);
    key(&mut rt, text_key("u"));
    assert_eq!(rt.state.staged_writes.len(), 1, "u undid the last staged change");
    assert_eq!(rt.state.staged_writes[0].1, "polling_rate", "the earlier edit remains staged");
}

#[test]
fn ui_no_unnamed_interactive_controls_on_any_screen() {
    fn walk(v: &serde_json::Value, bad: &mut Vec<String>) {
        if let Some(obj) = v.as_object() {
            if let Some(role) = obj.get("role").and_then(|r| r.as_str()) {
                if matches!(role, "button" | "switch" | "combobox" | "slider" | "tab" | "option" | "textbox") {
                    let name = obj.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    if name.trim().is_empty() {
                        bad.push(format!("{role}:{}", obj.get("key").and_then(|k| k.as_str()).unwrap_or("?")));
                    }
                }
            }
            for child in obj.values() {
                walk(child, bad);
            }
        } else if let Some(arr) = v.as_array() {
            for child in arr {
                walk(child, bad);
            }
        }
    }
    let mut rt = runtime();
    rt.frame(0.0);
    for nav in [Nav::Devices, Nav::Profiles, Nav::Lab, Nav::Settings] {
        rt.state.active_nav = nav;
        rt.frame(0.0);
        let mut bad = Vec::new();
        walk(&rt.accessibility_json(), &mut bad);
        assert!(bad.is_empty(), "unnamed interactive controls on {nav:?}: {bad:?}");
    }
    rt.state.active_nav = Nav::Devices;
    rt.state.palette_open = true;
    rt.frame(0.0);
    let mut bad = Vec::new();
    walk(&rt.accessibility_json(), &mut bad);
    assert!(bad.is_empty(), "unnamed interactive controls in palette: {bad:?}");
    rt.state.palette_open = false;
    rt.state.pending_warning = Some(PendingWarning {
        key: "046d:c547".into(),
        control_id: "button.0".into(),
        value: json!("Right click"),
        message: "Remapping left click may strand the cursor.".into(),
    });
    rt.frame(0.0);
    let mut bad = Vec::new();
    walk(&rt.accessibility_json(), &mut bad);
    assert!(bad.is_empty(), "unnamed interactive controls in confirm dialog: {bad:?}");
}

#[test]
fn ui_secondary_click_resets_mouse_zone_binding() {
    let mut rt = runtime();
    rt.frame(0.0);
    rt.state.settings.apply_instantly = false;
    rt.state.active_tab = "Buttons".into();
    rt.frame(0.0);
    let (x, y) = rt.find("om/mouse_map/zone_lmb").expect("LMB zone findable");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert!(
        rt.state.staged_writes.iter().any(|(k, c, v)| k == "046d:c547" && c == "button.0" && *v == json!("Left click")),
        "right-click on LMB zone staged the default binding: {:?}",
        rt.state.staged_writes
    );
}

#[test]
fn ui_secondary_click_dpi_node_activates_stage_and_pill_flies() {
    let mut rt = runtime();
    rt.frame(0.0);
    rt.state.settings.apply_instantly = false;
    let (x, y) = rt.find("om/dpi/node_1").expect("stage node findable");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert!(
        rt.state.staged_writes.iter().any(|(_, c, v)| c == "dpi_active" && *v == json!(1)),
        "right-click on node 1 staged dpi_active=1: {:?}",
        rt.state.staged_writes
    );
    rt.state.discard_staged();
    // Pill click requests the text flight to the hero numeral and stages the stage write.
    click(&mut rt, "om/dpi/stage_2");
    assert!(
        rt.state.staged_writes.iter().any(|(_, c, v)| c == "dpi_active" && *v == json!(2)),
        "pill click staged dpi_active=2: {:?}",
        rt.state.staged_writes
    );
}

#[test]
fn state_theme_source_mutation_marks_pending() {
    let mut state = AppState::new();
    assert!(!state.theme_changed_pending);
    state.mutate_settings(|s| s.opacity = 55);
    assert!(!state.theme_changed_pending, "unrelated setting does not mark theme pending");
    state.mutate_settings(|s| s.sync_omarchy_theme = !s.sync_omarchy_theme);
    assert!(state.theme_changed_pending, "theme-source change marks pending for CALM color motion");
    assert_eq!(state.anim_speed, 1.0, "anim speed defaults to real-time");
}

#[test]
fn ui_usb_routing_page_map_inspect_and_copy() {
    use openmouse_platform::usb_topology::{UsbController, UsbDeviceInfo};
    fn dev(label: &str, name: &str, mouse: bool, hibw: bool) -> UsbDeviceInfo {
        UsbDeviceInfo {
            port_label: label.into(),
            name: name.into(),
            vid: 0x1d57,
            pid: 0xfa60,
            speed_mbps: 12,
            device_class: 0,
            is_mouse_like: mouse,
            is_high_bandwidth: hibw,
            usb_version: "2.00".into(),
            max_power_ma: 100,
            b_interval: Some(1),
            endpoint_type: "Interrupt".into(),
        }
    }
    let mut state = AppState::with_readouts(mock_readouts(&parse_mock_env("slx,kb!")));
    state.usb_controllers = vec![
        UsbController {
            name: "USB Host Controller 1".into(), bus: 1, devices: vec![], contention: false,
            pci_address: "0000:00:0d.0".into(), is_cpu_direct: true, root_port_count: 2,
        },
        UsbController {
            name: "USB Host Controller 3".into(), bus: 3,
            devices: vec![dev("3-1", "2.4G Wireless Device", true, false), dev("3-2", "HD Webcam", false, true)],
            contention: true,
            pci_address: "0000:00:14.0".into(), is_cpu_direct: false, root_port_count: 4,
        },
    ];
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (1080.0, 700.0), env);
    rt.on_key = Some(openmouse_ui::on_key);
    rt.frame(0.0);
    key(&mut rt, text_key("5"));
    assert_eq!(rt.state.active_nav, Nav::UsbRouting, "key 5 opens USB Routing");
    assert!(rt.presented("usb/map_card").is_some(), "live port map mounted");
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("Best Open"), "empty CPU-direct port flagged Best Open: {tree}");
    assert!(tree.contains("Suboptimal"), "chipset mouse flagged Suboptimal: {tree}");
    assert!(tree.contains("480") || tree.contains("12 Mb/s") || tree.contains("Mb/s"), "speeds in Mb/s: {tree}");
    assert!(!tree.contains("max 0 Mb/s"), "no max 0 Mb/s noise for empty controllers: {tree}");
    assert!(!tree.contains("\u{00B7} - Hz"), "no dash-Hz noise when polling unknown: {tree}");
    assert!(!tree.contains("Quick Guide"), "quick guide hidden by default: {tree}");
    click(&mut rt, "usb/guide_btn");
    assert!(rt.presented("usb/guide_popover").is_some(), "quick guide popover opens from ? button");
    click(&mut rt, "usb/guide_close");
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    assert!(rt.presented("usb/guide_popover").is_none(), "quick guide popover closes (guide_open={})", rt.state.usb_guide_open);
    // Click the mouse port → inspector popover mounts.
    click(&mut rt, "usb/port/3-1");
    assert!(rt.presented("usb/inspect/panel").is_some(), "port inspector popover open");
    // Right-click copies diagnostics (toast).
    let (x, y) = rt.find("usb/port/3-1").expect("mouse port findable");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert!(
        rt.state.toasts.iter().any(|t| t.contains("Copied port 3-1")),
        "right-click copied diagnostics: {:?}",
        rt.state.toasts
    );
}

#[test]
fn ui_lab_shows_mock_badge_under_mock_env() {
    std::env::set_var("OPENMOUSE_MOCK", "slx,kb!");
    let mut rt = runtime();
    rt.frame(0.0);
    click(&mut rt, "om/sidebar/nav_lab");
    assert!(rt.find("om/lab/mock_badge").is_some(), "Mock Signal badge under OPENMOUSE_MOCK");
    assert!(rt.accessibility_json().to_string().contains("Mock Signal"));
    assert!(rt.find("om/lab/tabs").is_none(), "redundant Lab tab bar removed (Task 5)");
    assert!(rt.accessibility_json().to_string().contains("Hardware Lab"), "single-row Lab header title");
    assert!(rt.find("om/lab/live_pill").is_none(), "no duplicate MOCK pill inside the oscilloscope card (Task 5)");
    // Calibrator ruler labels (Task 5): all five tick labels present, guide label gone.
    rt.state.lab_tab = 2;
    click(&mut rt, "om/sidebar/nav_lab");
    let tree = rt.accessibility_json().to_string();
    for label in ["0 cm", "2.5", "7.5", "10 cm"] {
        assert!(tree.contains(label), "calibrator label {label:?} present: {tree}");
    }
    assert!(!tree.contains("10 cm ruler guide"), "redundant ruler-guide label removed: {tree}");
}
