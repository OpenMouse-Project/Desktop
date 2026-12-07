use crate::state::AppState;
use crate::state_extras::{ActiveModal, FirmwareStage, ToastSeverity};
use crate::theme::{META, MONO_META};
use rune::{El, Shape, canvas_with, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, Dialog, Kit, SegmentedControl, ShortcutRecorder, Slider, TextInput};
use serde_json::json;

const COMMANDS: &[(&str, &str, usize)] = &[
    ("Left Click", "Left click", 1),
    ("Right Click", "Right click", 1),
    ("Middle Click", "Middle click", 1),
    ("Back (Mouse 4)", "Back", 1),
    ("Forward (Mouse 5)", "Forward", 1),
    ("DPI Cycle", "DPI cycle", 1),
    ("DPI Up", "DPI up", 1),
    ("DPI Down", "DPI down", 1),
    ("Sniper DPI", "Sniper DPI", 1),
    ("Scroll Up", "Scroll up", 1),
    ("Scroll Down", "Scroll down", 1),
    ("Copy (Ctrl+C)", "Ctrl+C", 2),
    ("Paste (Ctrl+V)", "Ctrl+V", 2),
    ("Undo (Ctrl+Z)", "Ctrl+Z", 2),
    ("Push-to-Talk (V)", "Key V", 2),
    ("Escape", "Escape", 2),
    ("Play / Pause", "Play/Pause", 3),
    ("Next Track", "Next track", 3),
    ("Previous Track", "Prev track", 3),
    ("Volume Up", "Volume up", 3),
    ("Volume Down", "Volume down", 3),
    ("Mute Audio", "Mute", 3),
    ("Macro Slot 1", "Macro 1", 4),
    ("Macro Slot 2", "Macro 2", 4),
    ("Macro Slot 3", "Macro 3", 4),
    ("Macro Slot 4", "Macro 4", 4),
    ("Show Desktop", "Show desktop", 5),
    ("Switch Profile", "Switch profile", 5),
    ("Unbound (Disabled)", "Disabled", 5),
];

pub fn mount_tool_modals(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    match &s.modal {
        ActiveModal::FirmwareUpdate { stage, progress, target_version } => {
            let (bv, sl) = match stage {
                FirmwareStage::Idle => (BadgeVariant::Neutral, "Idle"),
                FirmwareStage::Checking => (BadgeVariant::Accent, "Checking"),
                FirmwareStage::UpToDate => (BadgeVariant::Success, "Up to date"),
                FirmwareStage::Available => (BadgeVariant::Accent, "Update available"),
                FirmwareStage::Flashing => (BadgeVariant::Warning, "Flashing"),
                FirmwareStage::Done => (BadgeVariant::Success, "Completed"),
            };
            let tv = target_version.clone();
            let check_btn = Button::new("Check Updates")
                .variant(ButtonVariant::Ghost)
                .on_press(move |st: &mut AppState| {
                    st.modal = ActiveModal::FirmwareUpdate {
                        stage: FirmwareStage::Checking,
                        progress: 0.0,
                        target_version: tv.clone(),
                    };
                })
                .build(kit)
                .key("om/fw/check");
            let is_mock = crate::state::mock_active();
            let tv2 = target_version.clone();
            let flash_btn = Button::new(if is_mock { "Preview Flash (Mock)" } else { "Flash Firmware" })
                .variant(ButtonVariant::Submit)
                .disabled(!is_mock || !matches!(stage, FirmwareStage::Available | FirmwareStage::Idle))
                .on_press(move |st: &mut AppState| {
                    st.modal = ActiveModal::FirmwareUpdate {
                        stage: FirmwareStage::Flashing,
                        progress: 0.05,
                        target_version: tv2.clone(),
                    };
                })
                .build(kit)
                .key("om/fw/flash");
            let close_btn = Button::new("Close")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| st.modal = ActiveModal::None)
                .build(kit)
                .key("om/fw/close");

            let mut body = col().key("om/fw/body").gap(12.0).w_full().px(20.0).child(
                row().w_full().items_center().justify_between()
                    .child(text(format!("Target version: v{target_version}")).font(META).color(kit.c.text_base))
                    .child(Badge::new(sl).variant(bv).mono().build(kit).key("om/fw/badge")),
            );
            if !is_mock {
                body = body.child(
                    text("Direct OTA flashing requires verified vendor DFU bootloader support. Check Updates verifies local driver and protocol status without modifying device flash.")
                        .font(META)
                        .color(kit.c.text_muted)
                        .wrap()
                        .w_full(),
                );
            }
            if matches!(stage, FirmwareStage::Flashing | FirmwareStage::Done) {
                body = body.child(crate::view::widgets::progress_bar(kit, Some(*progress), "Firmware flash progress", "om/fw/progress"));
            }
            let footer = row().key("om/fw/footer").w_full().gap(8.0).justify_end().child(check_btn).child(flash_btn).child(close_btn);
            Dialog::new("fw_update", "Firmware & Driver Update").open(true).width(500.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .child(body).footer(footer).build(kit, layer);
        }
        ActiveModal::HitsTest { active, actuation_mm, rt_mm, samples, bounce_ms } => {
            let act_now = *active;
            let toggle_btn = if act_now {
                crate::view::danger_button(kit, "Stop", "om/hits/toggle", false, |st: &mut AppState| {
                    if let ActiveModal::HitsTest { active, .. } = &mut st.modal { *active = false; }
                })
            } else {
                Button::new("Start").variant(ButtonVariant::Submit).on_press(|st: &mut AppState| {
                    if let ActiveModal::HitsTest { active, .. } = &mut st.modal { *active = true; }
                }).build(kit).key("om/hits/toggle")
            };
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/hits/close");

            let sc = samples.clone();
            let act = *actuation_mm;
            let stroke_c = kit.c.bg_accent;
            let warn_c = kit.c.danger.fg;
            let waveform = canvas_with(move |size, _scale| {
                let mut sh = Shape::new();
                let (w, h) = (size[0].max(100.0), size[1].max(60.0));
                let n = sc.len().max(2) as f32;
                let sx = w / (n - 1.0);
                for i in 1..sc.len() {
                    let p0 = [(i as f32 - 1.0) * sx, h - (sc[i - 1] / 4.0 * h).clamp(2.0, h - 2.0)];
                    let p1 = [(i as f32) * sx, h - (sc[i] / 4.0 * h).clamp(2.0, h - 2.0)];
                    sh = sh.line(p0, p1, 1.8, rune::LineCap::Round, stroke_c);
                }
                let ty = h - (act / 4.0 * h).clamp(2.0, h - 2.0);
                sh.line([0.0, ty], [w, ty], 1.2, rune::LineCap::Butt, warn_c)
            }).w_full().h(100.0).key("om/hits/canvas");

            let act_s = Slider::new("om/hits/act", *actuation_mm).label("Actuation mm").hide_label()
                .range(0.1..=4.0).step(0.1).width(180.0)
                .on_change(|st: &mut AppState, v: f32, _| {
                    if let ActiveModal::HitsTest { actuation_mm, .. } = &mut st.modal { *actuation_mm = v; }
                }).build(kit);
            let rt_s = Slider::new("om/hits/rt", *rt_mm).label("Rapid Trigger mm").hide_label()
                .range(0.1..=1.5).step(0.05).width(180.0)
                .on_change(|st: &mut AppState, v: f32, _| {
                    if let ActiveModal::HitsTest { rt_mm, .. } = &mut st.modal { *rt_mm = v; }
                }).build(kit);

            let body = col().key("om/hits/body").gap(10.0).w_full().px(20.0)
                .child(text("Superstrike HITS Trigger Oscilloscope").font(META).color(kit.c.text_muted))
                .child(el().w_full().radius(8.0).fill(crate::view::plot_bg(kit)).border(1.0, kit.c.border_weak).px(8.0).py(6.0).child(waveform))
                .child(row().w_full().items_center().justify_between()
                    .child(col().gap(2.0).child(text(format!("Actuation {:.1} mm", actuation_mm)).font(MONO_META).color(kit.c.text_muted)).child(act_s))
                    .child(col().gap(2.0).child(text(format!("Rapid Trigger {:.2} mm", rt_mm)).font(MONO_META).color(kit.c.text_muted)).child(rt_s)))
                .child(row().w_full().items_center().gap(8.0)
                    .child(text(format!("Bounce: {bounce_ms:.1} ms")).font(MONO_META).color(kit.c.text_base))
                    .child(Badge::new(if *active { "Sampling" } else { "Paused" }).variant(if *active { BadgeVariant::Success } else { BadgeVariant::Neutral }).build(kit).key("om/hits/badge")));

            let footer = row().key("om/hits/footer").w_full().gap(8.0).justify_end().child(toggle_btn).child(close_btn);
            Dialog::new("hits_test", "Superstrike HITS Test").open(true).width(500.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None).child(body).footer(footer).build(kit, layer);
        }
        ActiveModal::CaptureDiff { baseline_hex, current_hex, diff_count } => {
            let snap_btn = Button::new("Capture Snapshot").variant(ButtonVariant::Submit).on_press(|st: &mut AppState| {
                let live = st.selected_readout().and_then(|ro| serde_json::to_string_pretty(&ro.values).ok()).unwrap_or_default();
                if let ActiveModal::CaptureDiff { baseline_hex, current_hex, diff_count } = &mut st.modal {
                    *current_hex = live;
                    *diff_count = baseline_hex.bytes().zip(current_hex.bytes()).filter(|(a, b)| a != b).count()
                        + baseline_hex.len().abs_diff(current_hex.len());
                }
            }).build(kit).key("om/diff/cap");
            let diff_txt = format!("--- baseline\n{baseline_hex}\n+++ live\n{current_hex}");
            let copy_btn = Button::new("Copy Diff").variant(ButtonVariant::Ghost).on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                tx.copy(diff_txt.clone());
                st.push_toast(ToastSeverity::Ok, "Copied HID++ sector diff");
            }).build(kit).key("om/diff/copy");
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/diff/close");

            let body = col().key("om/diff/body").gap(10.0).w_full().px(20.0)
                .child(row().w_full().items_center().justify_between()
                    .child(text("Logitech HID++ Sector Diff").font(META).color(kit.c.text_muted))
                    .child(Badge::new(format!("{diff_count} changed")).variant(if *diff_count > 0 { BadgeVariant::Warning } else { BadgeVariant::Success }).mono().build(kit).key("om/diff/badge")))
                .child(row().w_full().gap(10.0)
                    .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Baseline").font(META).color(kit.c.text_muted)).child(el().radius(6.0).fill(kit.c.layer_02).px(8.0).py(6.0).child(text(baseline_hex.chars().take(260).collect::<String>()).font(MONO_META).color(kit.c.text_base).wrap().w_full())))
                    .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Live").font(META).color(kit.c.text_muted)).child(el().radius(6.0).fill(kit.c.layer_02).px(8.0).py(6.0).child(text(current_hex.chars().take(260).collect::<String>()).font(MONO_META).color(kit.c.text_base).wrap().w_full()))));

            let footer = row().key("om/diff/footer").w_full().gap(8.0).justify_end().child(snap_btn).child(copy_btn).child(close_btn);
            Dialog::new("capture_diff", "HID++ Capture Sector Diff").open(true).width(540.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None).child(body).footer(footer).build(kit, layer);
        }
        ActiveModal::AddLocalApp { kind, activation, picker_open, running, error } => {
            let blank = rune::TextEdit::new("");
            let ne = s.text_edits.get("games/local_name").unwrap_or(&blank);
            let ee = s.text_edits.get("games/local_exe").unwrap_or(&blank);
            let name_input = TextInput::new(ne).label("App Name").placeholder("e.g. Blender or Cyberpunk").width(Some(440.0))
                .on_edit(|st: &mut AppState| st.text_edits.entry("games/local_name".into()).or_insert_with(|| rune::TextEdit::new("")))
                .build(kit).key("games/local_name");
            let exe_input = TextInput::new(ee).label("Executable path").placeholder("e.g. blender or /usr/bin/blender").width(Some(440.0))
                .on_edit(|st: &mut AppState| st.text_edits.entry("games/local_exe".into()).or_insert_with(|| rune::TextEdit::new("")))
                .build(kit).key("games/local_exe");

            let ki = match kind { openmouse_core::LocalAppKind::Game => 0, openmouse_core::LocalAppKind::App => 1 };
            let k_ctrl = SegmentedControl::new(&["Game", "App"], Some(ki)).fit().on_pick(|st: &mut AppState, i: usize, _| {
                if let ActiveModal::AddLocalApp { kind, .. } = &mut st.modal {
                    *kind = if i == 0 { openmouse_core::LocalAppKind::Game } else { openmouse_core::LocalAppKind::App };
                }
            }).build(kit).key("games/local_kind").label("Application kind");
            let ai = match activation { openmouse_core::ActivationMode::Running => 0, openmouse_core::ActivationMode::Focused => 1 };
            let a_ctrl = SegmentedControl::new(&["Running", "Focused"], Some(ai)).fit().on_pick(|st: &mut AppState, i: usize, _| {
                if let ActiveModal::AddLocalApp { activation, .. } = &mut st.modal {
                    *activation = if i == 0 { openmouse_core::ActivationMode::Running } else { openmouse_core::ActivationMode::Focused };
                }
            }).build(kit).key("games/local_act").label("Activation trigger");

            let pick_btn = Button::new("Pick from running apps").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| {
                if let ActiveModal::AddLocalApp { picker_open, running, .. } = &mut st.modal {
                    *picker_open = !*picker_open;
                    if *picker_open && running.is_empty() {
                        *running = openmouse_platform::running_apps::list_running_apps();
                    }
                }
            }).build(kit).key("games/pick");

            let mut body = col().key("games/add_local_body").gap(10.0).w_full().px(20.0)
                .child(name_input).child(exe_input).child(row().gap(10.0).child(k_ctrl).child(a_ctrl)).child(pick_btn);
            if *picker_open {
                let mut rl = col().key("games/running_list").gap(4.0).w_full();
                for app in running.iter().take(6) {
                    let (an, ae) = (app.name.clone(), app.executable.clone());
                    let item = el().h(28.0).w_full().radius(4.0).px(8.0).items_center().fill(kit.c.layer_02)
                        .role("button").label(format!("Pick running app {}", app.name)).focusable(true)
                        .child(text(format!("{} \u{00B7} {}", app.name, app.executable)).font(MONO_META).color(kit.c.text_base).truncate())
                        .on_press(move |st: &mut AppState| {
                            st.text_edits.insert("games/local_name".into(), rune::TextEdit::new(an.clone()));
                            st.text_edits.insert("games/local_exe".into(), rune::TextEdit::new(ae.clone()));
                            if let ActiveModal::AddLocalApp { picker_open, .. } = &mut st.modal { *picker_open = false; }
                        });
                    rl = rl.child(kit.interactive(item).key(format!("games/runapp/{}", app.pid)));
                }
                if running.is_empty() {
                    rl = rl.child(text("No user processes found.").font(META).color(kit.c.text_muted));
                }
                body = body.child(rl);
            }
            if let Some(err) = error { body = body.child(text(err.clone()).font(META).color(kit.c.danger.fg)); }

            let cur_kind = *kind;
            let cur_act = *activation;
            let add_btn = Button::new("Add App").variant(ButtonVariant::Submit).on_press(move |st: &mut AppState| {
                let name = st.text_edits.get("games/local_name").map(|e| e.text.clone()).unwrap_or_default();
                let exe = st.text_edits.get("games/local_exe").map(|e| e.text.clone()).unwrap_or_default();
                match st.add_local_app(&name, &exe, cur_kind, cur_act) {
                    Ok(()) => {
                        st.text_edits.insert("games/local_name".into(), rune::TextEdit::new(""));
                        st.text_edits.insert("games/local_exe".into(), rune::TextEdit::new(""));
                        st.modal = ActiveModal::None;
                    }
                    Err(msg) => {
                        if let ActiveModal::AddLocalApp { error, .. } = &mut st.modal { *error = Some(msg); }
                    }
                }
            }).build(kit).key("games/submit");
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("games/close");
            let footer = row().key("games/add_local_footer").w_full().gap(8.0).justify_end().child(close_btn).child(add_btn);
            Dialog::new("add_local_app", "Add Game or Application").open(true).width(500.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None).child(body).footer(footer).build(kit, layer);
        }
        ActiveModal::GameRequest { submitted_tick, os_tab } => {
            let blank = rune::TextEdit::new("");
            let ne = s.text_edits.get("games/request_name").unwrap_or(&blank);
            let ee = s.text_edits.get("games/request_exe").unwrap_or(&blank);
            let name_input = TextInput::new(ne).label("Game Name").placeholder("e.g. Hades II").width(Some(440.0))
                .on_edit(|st: &mut AppState| st.text_edits.entry("games/request_name".into()).or_insert_with(|| rune::TextEdit::new("")))
                .build(kit).key("games/request_name");
            let exe_input = TextInput::new(ee).label("Executable Name").placeholder("e.g. Hades2.exe").width(Some(440.0))
                .on_edit(|st: &mut AppState| st.text_edits.entry("games/request_exe".into()).or_insert_with(|| rune::TextEdit::new("")))
                .build(kit).key("games/request_exe");
            let os_ctrl = SegmentedControl::new(&["Linux", "Windows", "macOS"], Some(*os_tab)).fit().on_pick(|st: &mut AppState, i: usize, _| {
                if let ActiveModal::GameRequest { os_tab, .. } = &mut st.modal { *os_tab = i; }
            }).build(kit).key("games/req_os").label("Operating System");
            let helper_cmd = match *os_tab {
                0 => "ps -eo comm,args | grep -i game",
                1 => "Get-Process | Select-Object ProcessName, Path",
                _ => "ps -Ao comm | sort -u",
            };
            let copy_h = Button::new("Copy helper command").variant(ButtonVariant::Ghost).on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                tx.copy(helper_cmd.to_string());
                st.push_toast(ToastSeverity::Ok, "Copied OS process command");
            }).build(kit).key("games/copy_helper");
            let embed_btn = Button::new("Copy Request Embed").variant(ButtonVariant::Submit).on_press_tx(|st: &mut AppState, tx: &mut rune::Tx| {
                let n = st.text_edits.get("games/request_name").map(|e| e.text.clone()).unwrap_or_default();
                let x = st.text_edits.get("games/request_exe").map(|e| e.text.clone()).unwrap_or_default();
                tx.copy(format!("**Game Request**\nName: {n}\nExecutable: `{x}`"));
                let tick = st.sample_tick;
                if let ActiveModal::GameRequest { submitted_tick, .. } = &mut st.modal { *submitted_tick = Some(tick); }
                st.push_toast(ToastSeverity::Ok, "Copied Discord game request embed");
            }).build(kit).key("games/copy_embed");
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("games/request_close");
            let mut body = col().key("games/req_body").gap(10.0).w_full().px(20.0)
                .child(name_input).child(exe_input).child(os_ctrl)
                .child(el().w_full().radius(6.0).fill(kit.c.layer_02).px(10.0).py(8.0).child(text(helper_cmd).font(MONO_META).color(kit.c.text_base)))
                .child(row().gap(8.0).child(copy_h).child(embed_btn));
            if submitted_tick.is_some() {
                body = body.child(text("Copied Discord request embed! Paste into #game-requests.").font(META).color(kit.c.success.fg));
            }
            let footer = row().key("games/req_footer").w_full().gap(8.0).justify_end().child(close_btn);
            Dialog::new("game_request", "Request a Game Preset").open(true).width(500.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None).child(body).footer(footer).build(kit, layer);
        }
        ActiveModal::CommandPicker { target_zone, category } => {
            let blank = rune::TextEdit::new("");
            let se = s.text_edits.get("command_picker/search").unwrap_or(&blank);
            let q = se.text.to_lowercase();
            let search_input = TextInput::new(se).label("Search commands").placeholder("Search 25+ actions\u{2026}").autofocus().width(Some(440.0))
                .on_edit(|st: &mut AppState| st.text_edits.entry("command_picker/search".into()).or_insert_with(|| rune::TextEdit::new("")))
                .build(kit).key("command_picker/search");
            let cat_ctrl = SegmentedControl::new(&["All", "Mouse", "Keyboard", "Media", "Macros", "System"], Some(*category)).fit().on_pick(|st: &mut AppState, i: usize, _| {
                if let ActiveModal::CommandPicker { category, .. } = &mut st.modal { *category = i; }
            }).build(kit).key("command_picker/cat").label("Command category");

            let mut cl = col().key("command_picker/list").gap(4.0).w_full();
            let zone_id = target_zone.clone();
            for (lbl, val, cat) in COMMANDS.iter().filter(|(l, _, c)| (*category == 0 || *c == *category) && (q.is_empty() || l.to_lowercase().contains(&q))).take(10) {
                let (l, v, z) = ((*lbl).to_string(), (*val).to_string(), zone_id.clone());
                let item = el().h(30.0).w_full().radius(4.0).px(8.0).items_center().fill(kit.c.layer_02)
                    .role("option").label(l.clone()).focusable(true)
                    .child(row().w_full().justify_between()
                        .child(text(l).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
                        .child(text(v.clone()).font(MONO_META).color(kit.c.text_muted)))
                    .on_press(move |st: &mut AppState| {
                        if let Some(dk) = st.selected_key.clone() {
                            st.send_write(&dk, &z, json!(v), false);
                        }
                        st.modal = ActiveModal::None;
                    });
                cl = cl.child(kit.interactive(item).key(format!("om/cmd/{}_{}", cat, crate::view::device_list_key(val))));
            }
            let z_sc = target_zone.clone();
            let sr = ShortcutRecorder::new("om/cmd/sc", &s.button_shortcut, |st: &mut AppState| &mut st.button_shortcut)
                .label("Custom keystroke")
                .on_change(move |st: &mut AppState, sc, _| {
                    if let (Some(dk), Some(chord)) = (st.selected_key.clone(), sc) {
                        st.send_write(&dk, &z_sc, json!(format!("{chord:?}")), false);
                        st.modal = ActiveModal::None;
                    }
                    Ok(())
                }).build(kit);
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("command_picker/close");
            let body = col().key("command_picker/body").gap(10.0).w_full().px(20.0).child(search_input).child(cat_ctrl).child(sr).child(cl);
            let footer = row().key("command_picker/footer").w_full().gap(8.0).justify_end().child(close_btn);
            Dialog::new("command_picker", "Button Action Picker").open(true).width(500.0).fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None).child(body).footer(footer).build(kit, layer);
        }
        _ => {}
    }
}
