use openmouse_core::engine::TileState;
use openmouse_core::{ActivationMode, HardwareTestPhase, LocalAppKind, Verdict};
use openmouse_platform::usb_power::PowerSavingPort;
use openmouse_platform::usb_topology::{UsbController, UsbDeviceInfo};
use openmouse_protocol::{ControlSpec, DeviceKey, DeviceReadout, DpiStage, mock_readouts, parse_mock_env};
use openmouse_ui::state_extras::{ActiveModal, DevicesViewMode};
use openmouse_ui::theme::build_kit;
use openmouse_ui::{AppState, Nav, on_key, view};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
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
    let mut state = AppState::with_readouts(readouts);
    state.settings.sidebar_collapsed = false;
    state.settings.news_dismissed_version.clear();
    state.settings.theme_preset = "default".into();
    state.settings.locale = "en".into();
    state.settings.show_experimental = false;
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (1280.0, 1600.0), env);
    rt.on_key = Some(on_key);
    rt
}

fn mutate(rt: &mut Runtime<AppState>, f: impl FnOnce(&mut AppState)) {
    rt.update(|st, _tx| f(st));
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn click(rt: &mut Runtime<AppState>, key: &str) {
    rt.click(key);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<AppState>, ev: KeyEvent) {
    rt.key(ev);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn walk_unnamed(v: &serde_json::Value, bad: &mut Vec<String>) {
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
            walk_unnamed(child, bad);
        }
    } else if let Some(arr) = v.as_array() {
        for child in arr {
            walk_unnamed(child, bad);
        }
    }
}

#[test]
fn parity_00_shell_collapse_modals_and_escape() {
    let mut rt = runtime();
    rt.frame(0.0);

    // Sidebar collapse toggle + Ctrl+B shortcut
    assert!(!rt.state.settings.sidebar_collapsed);
    click(&mut rt, "om/sidebar/collapse_btn");
    assert!(rt.state.settings.sidebar_collapsed);
    key(&mut rt, KeyEvent { key: Key::Command('b'), mods: Mods::default() });
    assert!(!rt.state.settings.sidebar_collapsed);

    // What's New dialog opens and closes via Escape
    click(&mut rt, "om/sidebar/whats_new");
    assert!(matches!(rt.state.modal, ActiveModal::WhatsNew));
    assert!(rt.presented("whats_new-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));

    // Help & FAQ dialog opens and closes via Escape
    click(&mut rt, "om/sidebar/help");
    assert!(matches!(rt.state.modal, ActiveModal::HelpFaq { .. }));
    assert!(rt.presented("help_faq-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));

    // Daemon Status / Bridge Companion modal (Doc 11)
    click(&mut rt, "om/sidebar/daemon_status");
    assert!(matches!(rt.state.modal, ActiveModal::DaemonStatus));
    assert!(rt.presented("daemon_status-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));
}

#[test]
fn parity_01_devices_home_shelf_news_banner_and_empty_negative() {
    let mut rt = runtime();
    rt.frame(0.0);

    // Switch to Devices Home Shelf via All Devices button
    click(&mut rt, "om/hero/all_devices");
    assert_eq!(rt.state.devices_mode, DevicesViewMode::HomeShelf);
    assert!(rt.presented("om/devices_home").is_some());
    assert!(rt.presented("om/devices_home/add").is_some());

    // News banner visible on HomeShelf until dismissed
    assert!(rt.presented("om/news/banner").is_some());
    click(&mut rt, "om/news/dismiss");
    assert_eq!(rt.state.settings.news_dismissed_version, "2.0.0");
    assert!(rt.presented("om/news/banner").is_none());

    // Open device removal modal and confirm hiding a device
    mutate(&mut rt, |st| {
        st.modal = ActiveModal::DeviceRemoveConfirm {
            device_key: "046d:c547".into(),
            name: "Superlight X".into(),
        };
    });
    assert!(rt.presented("remove_device-dialog").is_some());
    mutate(&mut rt, |st| {
        st.hidden_devices.insert("046d:c547".into());
        st.modal = ActiveModal::None;
    });
    assert!(rt.presented("om/sidebar/device_046d_c547").is_none());

    // Negative boundary state: zero devices connected renders cleanly without panic
    mutate(&mut rt, |st| {
        st.tiles.clear();
        st.selected_key = None;
        st.devices_mode = DevicesViewMode::Workspace;
    });
    assert!(rt.accessibility_json().to_string().contains("No devices"));
}

#[test]
fn parity_02_overview_battery_chart_wired_negative_and_share_omk1() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_tab = "Overview".into());

    assert!(rt.presented("om/overview/setup_card").is_some());
    assert!(rt.presented("om/overview/firmware_card").is_some());
    assert!(rt.presented("om/overview/battery_card").is_some());
    assert!(rt.presented("om/overview/battery_chart").is_some());

    // Open Firmware Update modal
    click(&mut rt, "om/overview/check_fw");
    assert!(matches!(rt.state.modal, ActiveModal::FirmwareUpdate { .. }));
    assert!(rt.presented("fw_update-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));

    // Open Share OMK1 modal from Hero
    click(&mut rt, "om/hero/share");
    assert!(matches!(rt.state.modal, ActiveModal::ShareProfile { .. }));
    assert!(rt.presented("share_profile-dialog").is_some());
    assert!(rt.accessibility_json().to_string().contains("OMK1:"));
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });

    // Negative boundary state: wired device (battery_pct = None) hides chart and shows wired message
    mutate(&mut rt, |st| {
        if let Some((_, TileState::Connected(ro))) = st.tiles.first_mut() {
            ro.battery_pct = None;
        }
    });
    assert!(rt.presented("om/overview/battery_chart").is_none());
    assert!(rt.accessibility_json().to_string().contains("Wired device"));
}

#[test]
fn parity_03_performance_extras_angle_dial_colors_and_hits() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_tab = "Sensor".into());

    // Plain mock exposes none of the backing controls: the cards stay hidden.
    assert!(rt.presented("om/perf/dpi_colors_card").is_none());
    assert!(rt.presented("om/perf/angle_card").is_none());
    assert!(rt.presented("om/perf/superstrike_card").is_none());
    assert!(rt.presented("om/perf/mx_card").is_none());

    // A driver exposing the controls gets the cards (features preserved).
    mutate(&mut rt, |st| {
        if let Some((_, TileState::Connected(ro))) = st.tiles.first_mut() {
            ro.controls.push(ControlSpec::toggle("dpi_color.0", "DPI stage 1 color", "Sensor", true));
            ro.controls.push(ControlSpec::number("angle_tuning", "Sensor angle", "Sensor", 0.0, -30.0, 30.0, 1.0));
            ro.controls.push(ControlSpec::number("tmr_actuation", "TMR actuation", "Advanced", 0.4, 0.1, 4.0, 0.05));
            ro.controls.push(ControlSpec::toggle("smartshift", "SmartShift", "Sensor", false));
        }
    });
    assert!(rt.presented("om/perf/dpi_colors_card").is_some());
    assert!(rt.presented("om/perf/angle_card").is_some());
    assert!(rt.presented("om/perf/superstrike_card").is_some());
    assert!(rt.presented("om/perf/mx_card").is_some());

    // Angle dial buttons update state accurately
    click(&mut rt, "om/perf/angle_p5");
    assert_eq!(rt.state.advanced.angle_deg, 5);
    click(&mut rt, "om/perf/angle_0");
    assert_eq!(rt.state.advanced.angle_deg, 0);

    // DPI stage color chip opens inline rune-kit ColorPicker
    click(&mut rt, "om/perf/dpi_chip_0");
    assert_eq!(rt.state.dpi_colors.open_stage, Some(0));
    assert!(rt.presented("om/perf/dpi_picker_box").is_some());
    click(&mut rt, "om/perf/dpi_picker_done");
    assert_eq!(rt.state.dpi_colors.open_stage, None);

    // Launch Superstrike HITS oscilloscope modal
    click(&mut rt, "om/perf/hits_launch");
    assert!(matches!(rt.state.modal, ActiveModal::HitsTest { .. }));
    assert!(rt.presented("hits_test-dialog").is_some());
    assert!(rt.presented("om/hits/canvas").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));
}

#[test]
fn parity_04_buttons_command_picker_macros_and_lighting() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_tab = "Buttons".into());

    click(&mut rt, "om/buttons/open_picker");
    assert!(matches!(rt.state.modal, ActiveModal::CommandPicker { .. }));
    assert!(rt.presented("command_picker-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));

    // Macros tab: disabled on the plain mock (no macro_slot control exposed) —
    // setting active_tab directly falls back to an enabled tab.
    mutate(&mut rt, |st| st.active_tab = "Macros".into());
    assert!(rt.presented("om/macros_tab").is_none());

    // Once a driver exposes macro_slot/led_effect the tabs enable (features preserved).
    mutate(&mut rt, |st| {
        if let Some((_, TileState::Connected(ro))) = st.tiles.first_mut() {
            ro.controls.push(ControlSpec::info("macro_slot", "Macro slot", "Macros", serde_json::json!({})));
            ro.controls.push(ControlSpec::choice(
                "led_effect",
                "LED effect",
                "Lighting",
                serde_json::json!(0),
                vec![(serde_json::json!(0), "Static".to_string())],
            ));
        }
    });
    assert!(rt.presented("om/macros_tab").is_some());
    let before = rt.state.macro_editor.slots[0].steps.len();
    click(&mut rt, "om/macros/add_key");
    assert_eq!(rt.state.macro_editor.slots[0].steps.len(), before + 1);

    // Lighting tab
    mutate(&mut rt, |st| st.active_tab = "Lighting".into());
    assert!(rt.presented("om/lighting_tab").is_some());
}

#[test]
fn parity_05_advanced_31_cards_experimental_gate_and_diagnostics() {
    let mut rt = runtime();
    mutate(&mut rt, |st| {
        st.active_tab = "Advanced".into();
        st.settings.expand_advanced_editors = true;
        st.settings.show_experimental = false;
    });

    // Plain mock exposes no Advanced controls: tab disabled, page not rendered.
    assert!(rt.presented("om/adv_tab").is_none());
    assert!(rt.presented("om/adv/exp_callout").is_none());
    assert!(rt.presented("om/ctrl/wrap/egg_8k_divider").is_none());

    // A driver exposing sleep + the EGG divider enables Advanced (spec-driven rows).
    mutate(&mut rt, |st| {
        if let Some((_, TileState::Connected(ro))) = st.tiles.first_mut() {
            ro.controls.push(ControlSpec::number("sleep_seconds", "Sleep timeout", "Advanced", 300.0, 30.0, 1800.0, 30.0));
            ro.controls.push(ControlSpec::number("egg_8k_divider", "Raw 8K polling divider", "Advanced", 1.0, 1.0, 255.0, 1.0));
        }
    });

    // Experimental gate OFF: callout shown, raw EGG 8K divider hidden
    assert!(rt.presented("om/adv_tab").is_some());
    assert!(rt.presented("om/adv/exp_callout").is_some());
    assert!(rt.presented("om/ctrl/wrap/egg_8k_divider").is_none());
    assert!(rt.presented("om/ctrl/wrap/sleep_seconds").is_some());

    // Experimental gate ON: raw EGG 8K divider revealed
    mutate(&mut rt, |st| st.settings.show_experimental = true);
    assert!(rt.presented("om/adv/exp_callout").is_none());
    assert!(rt.presented("om/ctrl/wrap/egg_8k_divider").is_some());

    // Diagnostics tab + CaptureDiff modal (Logitech mock: no calibration control,
    // so no ASUS surface-cal card; HID++ tools stay available for Logitech).
    mutate(&mut rt, |st| st.active_tab = "Diagnostics".into());
    assert!(rt.presented("om/diag_tab").is_some());
    assert!(rt.presented("om/diag/surface_cal/canvas").is_none());
    assert!(rt.presented("om/diag/capture_diff").is_some());
    click(&mut rt, "om/diag/capture_diff");
    assert!(matches!(rt.state.modal, ActiveModal::CaptureDiff { .. }));
    assert!(rt.presented("capture_diff-dialog").is_some());
    key(&mut rt, KeyEvent { key: Key::Escape, mods: Mods::default() });
    assert!(matches!(rt.state.modal, ActiveModal::None));
}

#[test]
fn parity_06_keyboard_workspace_keydeck_he_dks_and_rgb() {
    let mut rt = runtime();
    mutate(&mut rt, |st| {
        st.selected_key = Some("feed:0001".into());
        st.active_tab = "Keyboard".into();
        st.keyboard.subtab = 0;
    });

    // KeyDeck 61-key ANSI matrix interactive selection
    assert!(rt.find("om/kb/key_16").is_some());
    click(&mut rt, "om/kb/key_16");
    assert!(rt.state.keyboard.selected_keys.contains(&16));

    // Sub-tab 1: Hall-Effect / Rapid Trigger + LineChart response curve
    mutate(&mut rt, |st| st.keyboard.subtab = 1);
    assert!(rt.presented("om/kb/he_card").is_some());
    assert!(rt.presented("om/kb/he_curve").is_some());

    // Sub-tab 2: Advanced Keys (DKS / SOCD / Mod-Tap / Toggle)
    mutate(&mut rt, |st| st.keyboard.subtab = 2);
    assert!(rt.presented("om/kb/adv_card").is_some());

    // Sub-tab 3: Per-Key RGB ColorPicker & Key Tester
    mutate(&mut rt, |st| st.keyboard.subtab = 3);
    assert!(rt.presented("om/kb/rgb_card").is_some());
}

#[test]
fn parity_07_games_15_presets_local_app_and_negative_validation() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_nav = Nav::Profiles);

    assert!(rt.presented("om/games/preset_valorant").is_some());
    assert!(rt.presented("om/games/preset_cs2").is_some());
    assert!(rt.presented("om/games/add_local_btn").is_some());

    // Clicking CS2 preset creates Counter-Strike 2 profile
    click(&mut rt, "om/games/preset_cs2");
    assert!(rt.state.profiles.store.contains_key("Counter-Strike 2"));

    // Negative validation rejects script targets & empty names
    assert!(rt.state.add_local_app("Bad", "evil.sh", LocalAppKind::App, ActivationMode::Focused).is_err());
    assert!(rt.state.add_local_app("", "blender", LocalAppKind::App, ActivationMode::Focused).is_err());
    assert!(rt.state.add_local_app("Blender", "blender", LocalAppKind::App, ActivationMode::Focused).is_ok());
}

#[test]
fn parity_08_hardware_lab_driver_verification_lifecycle_and_negative() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_nav = Nav::Lab);

    assert!(rt.presented("om/lab/verification").is_some());
    assert!(matches!(rt.state.hardware_test.phase, HardwareTestPhase::Ready { .. }));

    click(&mut rt, "om/lab/verify_start");
    assert!(matches!(rt.state.hardware_test.phase, HardwareTestPhase::Running { .. }));

    // Step ticks until Completed
    for _ in 0..120 {
        rt.state.sample_tick += 1;
        rt.state.tick_modals();
        if matches!(rt.state.hardware_test.phase, HardwareTestPhase::Completed(_)) {
            break;
        }
    }
    match &rt.state.hardware_test.phase {
        HardwareTestPhase::Completed(rep) => {
            assert_eq!(rep.verdict, Verdict::Pass);
            assert_eq!(rep.results.len(), 5);
        }
        other => panic!("expected Completed report, got {other:?}"),
    }
    let exported = rt.state.hardware_test.export_json().expect("report JSON");
    assert!(exported.contains("\"verdict\": \"Pass\""));

    // Negative state: no device connected -> Idle with disabled button
    mutate(&mut rt, |st| st.hardware_test.reset(None));
    assert!(matches!(rt.state.hardware_test.phase, HardwareTestPhase::Idle));
    assert!(rt.presented("om/lab/verify_start_disabled").is_some());
}

#[test]
fn parity_09_usb_routing_swap_plan_power_saving_and_inline_inspector() {
    fn dev(label: &str, name: &str, mouse: bool, hibw: bool, class: u8) -> UsbDeviceInfo {
        UsbDeviceInfo {
            port_label: label.into(),
            name: name.into(),
            vid: 0x1d57,
            pid: 0xfa60,
            speed_mbps: 480,
            device_class: class,
            is_mouse_like: mouse,
            is_high_bandwidth: hibw,
            usb_version: "2.00".into(),
            max_power_ma: 100,
            b_interval: Some(1),
            endpoint_type: "Interrupt".into(),
        }
    }

    let mut rt = runtime();
    mutate(&mut rt, |st| {
        st.usb_controllers = vec![
            UsbController {
                name: "CPU Direct".into(),
                bus: 1,
                devices: vec![dev("1-1", "HD Webcam Stream", false, true, 0x0e)],
                contention: false,
                pci_address: "0000:00:01.0".into(),
                is_cpu_direct: true,
                root_port_count: 2,
            },
            UsbController {
                name: "Chipset".into(),
                bus: 3,
                devices: vec![
                    dev("3-1", "2.4G Wireless Mouse", true, false, 0),
                    dev("3-3.1", "USB Audio DAC", false, false, 0x01),
                ],
                contention: true,
                pci_address: "0000:00:14.0".into(),
                is_cpu_direct: false,
                root_port_count: 4,
            },
        ];
        st.usb_power_saving = vec![PowerSavingPort {
            port_label: "3-1".into(),
            product: "2.4G Wireless Mouse".into(),
            control: "auto".into(),
        }];
        st.active_nav = Nav::UsbRouting;
    });

    assert!(rt.presented("usb/swap_plan").is_some(), "green Swap Plan callout mounted");
    assert!(rt.presented("usb/power_saving_banner").is_some(), "amber Power Saving banner mounted");
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("H1"), "nested Hub depth badge H1 present");
    assert!(tree.contains("Audio"), "Audio class badge present");

    // Inspect mouse port -> inline inspector mounts with Open device + Clear
    click(&mut rt, "usb/port/3-1");
    assert!(rt.presented("usb/inline_inspector").is_some());
    assert!(rt.presented("usb/inline/open_device").is_some());
    click(&mut rt, "usb/inline/clear");
    assert!(rt.state.usb_inspect.is_none());
}

#[test]
fn parity_10_settings_13_themes_12_locales_and_omk1_roundtrip() {
    let mut rt = runtime();
    mutate(&mut rt, |st| st.active_nav = Nav::Settings);

    assert!(rt.presented("om/settings/themes_card").is_some());
    assert!(rt.presented("om/settings/omk1_card").is_some());

    // Select OLED manual theme -> pure black page background
    click(&mut rt, "om/settings/theme_oled");
    assert_eq!(rt.state.settings.theme_preset, "oled");
    let kit = build_kit(&rt.state, true);
    assert!(kit.c.page.luminance() < 0.01, "OLED preset has true-black page luminance");

    // Switch locale to Japanese -> localized nav strings render
    mutate(&mut rt, |st| st.settings.locale = "ja".into());
    assert_eq!(openmouse_ui::i18n::tr("ja", "nav.settings"), "\u{8a2d}\u{5b9a}");

    // OMK1 export & import roundtrip + invalid rejection
    let omk1 = rt.state.current_device_omk1();
    assert!(omk1.starts_with("OMK1:"));
    assert!(rt.state.import_omk1_key(&omk1).is_ok());
    assert!(rt.state.import_omk1_key("BAD:not-omk1").is_err());
}

#[test]
fn parity_a11y_zero_unnamed_controls_across_all_new_views() {
    let mut rt = runtime();

    // Check Devices Home Shelf
    mutate(&mut rt, |st| {
        st.active_nav = Nav::Devices;
        st.devices_mode = DevicesViewMode::HomeShelf;
    });
    let mut bad = Vec::new();
    walk_unnamed(&rt.accessibility_json(), &mut bad);
    assert!(bad.is_empty(), "unnamed controls on Devices HomeShelf: {bad:?}");

    // Check every mouse workspace tab
    mutate(&mut rt, |st| st.devices_mode = DevicesViewMode::Workspace);
    for tab in ["Sensor", "Buttons", "Overview", "Macros", "Lighting", "Advanced", "Diagnostics"] {
        mutate(&mut rt, |st| st.active_tab = tab.into());
        let mut bad = Vec::new();
        walk_unnamed(&rt.accessibility_json(), &mut bad);
        assert!(bad.is_empty(), "unnamed controls on mouse tab {tab}: {bad:?}");
    }

    // Check every keyboard sub-tab
    mutate(&mut rt, |st| {
        st.selected_key = Some("feed:0001".into());
        st.active_tab = "Keyboard".into();
    });
    for sub in 0..4 {
        mutate(&mut rt, |st| st.keyboard.subtab = sub);
        let mut bad = Vec::new();
        walk_unnamed(&rt.accessibility_json(), &mut bad);
        assert!(bad.is_empty(), "unnamed controls on Keyboard sub-tab {sub}: {bad:?}");
    }

    // Check top-level views
    for nav in [Nav::Profiles, Nav::Lab, Nav::UsbRouting, Nav::Settings] {
        mutate(&mut rt, |st| st.active_nav = nav);
        let mut bad = Vec::new();
        walk_unnamed(&rt.accessibility_json(), &mut bad);
        assert!(bad.is_empty(), "unnamed controls on {nav:?}: {bad:?}");
    }

    // Check key new modals
    let modals = [
        ActiveModal::WhatsNew,
        ActiveModal::HelpFaq { expanded: Some(0) },
        ActiveModal::DaemonStatus,
        ActiveModal::ShareProfile { device_key: "046d:c547".into(), device_name: "SLX".into(), code: "OMK1:test".into() },
        ActiveModal::AddLocalApp { kind: LocalAppKind::Game, activation: ActivationMode::Focused, picker_open: false, running: Vec::new(), error: None },
        ActiveModal::GameRequest { submitted_tick: None, os_tab: 0 },
        ActiveModal::CommandPicker { target_zone: "button.0".into(), category: 0 },
    ];
    for modal in modals {
        let dbg = format!("{modal:?}");
        mutate(&mut rt, |st| {
            st.active_nav = Nav::Devices;
            st.modal = modal;
        });
        let mut bad = Vec::new();
        walk_unnamed(&rt.accessibility_json(), &mut bad);
        assert!(bad.is_empty(), "unnamed controls in modal {dbg}: {bad:?}");
    }
}

fn r1_runtime() -> Runtime<AppState> {
    ENV_ONCE.call_once(|| {
        std::env::set_var("OPENMOUSE_MOCK", "slx,kb!");
    });
    let mut r = DeviceReadout::new(
        DeviceKey::from_vid_pid(0x1d57, 0xfa60),
        "Attack Shark R1",
        "Attack Shark",
        "compx",
        false,
    );
    r.battery_pct = Some(100);
    r.is_charging = Some(false);
    r.values_verified = true;
    r.is_wireless = true;
    r.controls = vec![
        ControlSpec::dpi_stages(
            [400u32, 3200].iter().map(|d| DpiStage { dpi: *d, x: None, y: None, lod: None }).collect(),
            1, 50, 22000, 50,
        ),
        ControlSpec::choice(
            "polling_rate",
            "Polling rate",
            "Sensor",
            serde_json::json!(1000),
            [125u64, 250, 500, 1000].iter().map(|v| (serde_json::json!(v), format!("{v} Hz"))).collect(),
        ),
        ControlSpec::toggle("angle_snap", "Angle snapping", "Sensor", true),
        ControlSpec::toggle("ripple_control", "Ripple control", "Sensor", false),
        ControlSpec::number("debounce", "Debounce", "Buttons", 8.0, 4.0, 50.0, 2.0).with_unit("ms"),
        ControlSpec::number("sleep_seconds", "Sleep timeout", "Advanced", 300.0, 30.0, 1800.0, 30.0).with_unit("s"),
        ControlSpec::number("x.shark.deep_sleep", "Deep sleep", "Advanced", 5.0, 1.0, 60.0, 1.0).with_unit("min"),
        ControlSpec::info("firmware", "Firmware", "Sensor", serde_json::json!("1.0.0")),
    ];
    let r = r.finish();
    assert_eq!(r.tabs, vec!["Sensor".to_string(), "Buttons".to_string(), "Advanced".to_string()]);
    let mut state = AppState::with_readouts(vec![r]);
    state.settings.sidebar_collapsed = false;
    state.settings.theme_preset = "default".into();
    state.settings.locale = "en".into();
    let env = Env { system_dark: true, scale: 2.0 };
    let mut rt = Runtime::new(state, view, (1280.0, 1600.0), env);
    rt.on_key = Some(on_key);
    rt
}

#[test]
fn capability_honest_compx_r1_tabs_and_pages() {
    let mut rt = r1_runtime();
    mutate(&mut rt, |st| st.active_tab = "Sensor".into());

    // Inverse-bug fixes: real compx controls render in Sensor quick-controls.
    assert!(rt.presented("om/ctrl/wrap/ripple_control").is_some());
    assert!(rt.presented("om/ctrl/wrap/x.shark.deep_sleep").is_some());
    assert!(rt.presented("om/ctrl/wrap/firmware").is_some());
    // Unbacked Sensor extras stay hidden.
    assert!(rt.presented("om/perf/dpi_colors_card").is_none());
    assert!(rt.presented("om/perf/angle_card").is_none());
    assert!(rt.presented("om/perf/superstrike_card").is_none());
    assert!(rt.presented("om/perf/mx_card").is_none());

    // Tab bar order: Sensor, Buttons, Advanced, Overview, Macros, Lighting, Diagnostics.
    // Overview (tab_3) is enabled framework chrome; Macros (tab_4) / Lighting
    // (tab_5) are present but disabled, so clicking them changes nothing.
    click(&mut rt, "om/device/tabs/tab_3");
    assert_eq!(rt.state.active_tab, "Overview");
    click(&mut rt, "om/device/tabs/tab_4");
    assert_eq!(rt.state.active_tab, "Overview");
    click(&mut rt, "om/device/tabs/tab_5");
    assert_eq!(rt.state.active_tab, "Overview");

    // [/] cycling follows enabled tabs only: Overview -> Diagnostics -> Sensor.
    mutate(&mut rt, |st| st.cycle_tab(1));
    assert_eq!(rt.state.active_tab, "Diagnostics");
    mutate(&mut rt, |st| st.cycle_tab(1));
    assert_eq!(rt.state.active_tab, "Sensor");

    // Diagnostics on compx: details render, no ASUS card, no HID++ button.
    mutate(&mut rt, |st| st.active_tab = "Diagnostics".into());
    assert!(rt.presented("om/diag/details").is_some());
    assert!(rt.presented("om/diag/surface_cal").is_none());
    assert!(rt.presented("om/diag/capture_diff").is_none());

    // Advanced is spec-driven: real compx rows only, no fake RF badge or motion sync.
    mutate(&mut rt, |st| {
        st.active_tab = "Advanced".into();
        st.settings.expand_advanced_editors = true;
    });
    assert!(rt.presented("om/adv_tab").is_some());
    assert!(rt.presented("om/ctrl/wrap/sleep_seconds").is_some());
    assert!(rt.presented("om/ctrl/wrap/x.shark.deep_sleep").is_some());
    assert!(rt.presented("om/ctrl/wrap/debounce").is_some());
    assert!(rt.presented("om/ctrl/wrap/motion_sync").is_none());
    assert!(rt.presented("om/adv/rf").is_none());

    // Buttons: picker is present but disabled (no button.* spec on compx).
    mutate(&mut rt, |st| st.active_tab = "Buttons".into());
    assert!(rt.presented("om/buttons/open_picker").is_some());
    click(&mut rt, "om/buttons/open_picker");
    assert!(matches!(rt.state.modal, ActiveModal::None));

    // Write-only negative state: only dpi/polling remain -> Advanced/Macros unreachable.
    mutate(&mut rt, |st| {
        if let Some((_, TileState::Connected(ro))) = st.tiles.first_mut() {
            ro.values_verified = false;
            ro.controls.retain(|c| c.id == "dpi" || c.id == "polling_rate");
            ro.tabs = vec!["Sensor".to_string()];
        }
        st.active_tab = "Advanced".into();
    });
    assert!(rt.presented("om/adv_tab").is_none());
    mutate(&mut rt, |st| st.active_tab = "Macros".into());
    assert!(rt.presented("om/macros_tab").is_none());
}
