use crate::state::{AppState, Nav};
use crate::theme::META;
use crate::view::icons::{icon_activity, icon_keyboard, icon_layers, icon_mouse, icon_refresh, icon_settings, icon_sliders, icon_usb};
use crate::view::{RAIL_W, device_list_key, dot, hairline, micro};
use openmouse_core::engine::{EngineCmd, TileState};
use rune::{Color, El, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

fn device_subtitle(tile: &TileState) -> String {
    match tile {
        TileState::Connected(ro) => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(dpi) = ro.value("dpi").and_then(|v| v.as_f64()) {
                parts.push(format!("{dpi:.0} DPI"));
            }
            if let Some(hz) = ro.value("polling_rate").and_then(|v| v.as_f64()) {
                parts.push(format!("{hz:.0} Hz"));
            }
            if parts.is_empty() {
                ro.driver.clone()
            } else {
                parts.join(" \u{00B7} ")
            }
        }
        TileState::Connecting => "Connecting\u{2026}".to_string(),
        TileState::Idle => "Idle".to_string(),
        TileState::Asleep { message, .. } => message.clone(),
        TileState::PermissionDenied(msg) => msg.clone(),
        TileState::Disconnected => "Disconnected".to_string(),
        TileState::Failed(msg) => msg.clone(),
    }
}

fn status_color(s: &AppState, kit: &Kit, tile: &TileState) -> Color {
    match tile {
        TileState::Connected(ro) => {
            let low = ro
                .battery_pct
                .map(|b| (b as i32) <= s.settings.low_battery_threshold as i32)
                .unwrap_or(false);
            if low {
                kit.c.warning.fg
            } else {
                kit.c.success.fg
            }
        }
        TileState::Connecting | TileState::Asleep { .. } => kit.c.warning.fg,
        TileState::Failed(_) | TileState::PermissionDenied(_) => kit.c.danger.fg,
        TileState::Idle | TileState::Disconnected => kit.c.text_faint,
    }
}

fn device_row(s: &AppState, kit: &Kit, key: &str, tile: &TileState) -> El {
    let selected = s.selected_key.as_deref() == Some(key);
    let (name, detail) = match tile {
        TileState::Connected(ro) => (
            ro.name.clone(),
            ro.battery_pct.map(|b| format!("{b}%")).unwrap_or_else(|| "Wired".to_string()),
        ),
        TileState::Asleep { last, .. } => (
            last.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| key.to_string()),
            "Asleep".to_string(),
        ),
        TileState::PermissionDenied(_) => (key.to_string(), "No permission".to_string()),
        TileState::Disconnected => (key.to_string(), "Disconnected".to_string()),
        TileState::Failed(_) => (key.to_string(), String::new()),
        TileState::Connecting => ("Connecting\u{2026}".to_string(), String::new()),
        TileState::Idle => (key.to_string(), String::new()),
    };
    let k2 = key.to_string();
    row()
        .key(format!("om/sidebar/device_{}", device_list_key(key)))
        .role("button")
        .label(format!("{name} {} {detail}", device_subtitle(tile)))
        .focusable(true)
        .focus_selected(selected)
        .h(54.0)
        .w_full()
        .radius(8.0)
        .fill(if selected { crate::theme::selected_fill(kit) } else { Color::TRANSPARENT })
        .border_sides([0.0, 0.0, 0.0, 2.0], if selected { kit.c.bg_accent } else { Color::TRANSPARENT })
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
            st.selected_key = Some(k2.clone());
            st.send(EngineCmd::Select { key: k2.clone() });
            if let Some((ro, _)) = st.selected_display_readout() {
                st.active_tab = ro.tabs.first().cloned().unwrap_or_default();
            }
        })
        .child(
            row()
                .h_full()
                .w_full()
                .items_center()
                .gap(10.0)
                .px(10.0)
                .child(dot(status_color(s, kit, tile)))
                .child(if tile.readout().map(|ro| ro.is_keyboard).unwrap_or(false) {
                    icon_keyboard(if selected { kit.c.text_base } else { kit.c.text_muted })
                } else {
                    icon_mouse(if selected { kit.c.text_base } else { kit.c.text_muted })
                })
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(name)
                                .font(rune::TextStyle::new(11.5, 500.0).lh(16.0))
                                .truncate()
                                .color(kit.c.text_base),
                        )
                        .child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(8.0)
                                .child(
                                    col()
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .child(
                                            text(device_subtitle(tile))
                                                .font(rune::TextStyle::new(10.5, 400.0).lh(14.0).mono())
                                                .truncate()
                                                .color(kit.c.text_muted),
                                        ),
                                )
                                .child(text(detail).font(META).color(kit.c.text_muted)),
                        ),
                ),
        )
        .hover(kit.c.hover)
}

fn nav_row(kit: &Kit, icon: El, label: &str, shortcut: &str, selected: bool, key: &str, action: Box<dyn Fn(&mut AppState) + Send + Sync>) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(format!("{label}, shortcut {shortcut}"))
        .focusable(true)
        .focus_selected(selected)
        .h(34.0)
        .w_full()
        .radius(6.0)
        .fill(if selected { crate::theme::selected_fill(kit) } else { Color::TRANSPARENT })
        .border_sides([0.0, 0.0, 0.0, 2.0], if selected { kit.c.bg_accent } else { Color::TRANSPARENT })
        .items_center()
        .gap(8.0)
        .px(10.0)
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| action(st))
        .child(icon)
        .child(
            text(label.to_string())
                .font(rune::TextStyle::new(13.0, if selected { 500.0 } else { 400.0 }).lh(16.0))
                .color(if selected { kit.c.text_base } else { kit.c.text_muted }),
        )
        .child(el().grow(1.0))
        .child(text(shortcut.to_string()).font(META).color(kit.c.text_muted))
        .hover(kit.c.hover)
}

fn automation_line(s: &AppState, kit: &Kit) -> Option<El> {
    // Locked state is shown once, in the Profiles inspector header (S-Class Task 4) —
    // no duplicate sidebar-footer line here.
    if s.settings.battery_saver_polling {
        if let Some(ro) = s.selected_readout() {
            let low = ro.battery_pct.map(|b| (b as i32) <= s.settings.battery_saver_threshold as i32).unwrap_or(false);
            if low && !ro.is_charging.unwrap_or(false) {
                return Some(
                    row()
                        .key("om/sidebar/footer_auto")
                        .gap(8.0)
                        .items_center()
                        .child(dot(kit.c.warning.fg))
                        .child(text("Battery saver").font(META).color(kit.c.text_muted)),
                );
            }
        }
    }
    None
}fn rail(s: &AppState, kit: &Kit) -> El {
    let connected = s.tiles.iter().any(|(_, t)| matches!(t, TileState::Connected(_)));
    let any_asleep = s.tiles.iter().any(|(_, t)| matches!(t, TileState::Asleep { .. }));
    let mut devices = col().key("om/sidebar/devices").w_full().gap(4.0).px(12.0).child(micro(kit, "Devices"));
    for (key, tile) in &s.tiles {
        devices = devices.child(device_row(s, kit, key, tile));
    }
    if s.tiles.is_empty() {
        devices = devices.child(text("No devices").font(META).color(kit.c.text_faint));
    }
    let (foot_dot, foot_label) = if connected {
        (kit.c.success.fg, "Connected")
    } else if any_asleep {
        (kit.c.warning.fg, "Auto-wake ready")
    } else {
        (kit.c.text_faint, "Offline")
    };
    let footer = {
        let mut f = col()
            .key("om/sidebar/footer")
            .w_full()
            .px(16.0)
            .py(10.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_weak)
            .child(
                row()
                    .h(24.0)
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(dot(foot_dot))
                    .child(text(foot_label).font(META).color(kit.c.text_muted))
                    .child(el().grow(1.0))
                    .child(
                        el()
                            .key("om/sidebar/rescan")
                            .role("button")
                            .label("Rescan devices")
                            .focusable(true)
                            .h(24.0)
                            .radius(6.0)
                            .px(6.0)
                            .hover(kit.c.hover)
                            .on_press_tx(|st: &mut AppState, _tx: &mut rune::Tx| {
                                st.send(EngineCmd::Rescan);
                            })
                            .child(
                                row()
                                    .h_full()
                                    .items_center()
                                    .gap(6.0)
                                    .child(icon_refresh(kit.c.text_muted))
                                    .child(text("Rescan").font(META).color(kit.c.text_muted)),
                            ),
                    ),
            );
        if let Some(line) = automation_line(s, kit) {
            f = f.child(line);
        }
        f
    };
    col()
        .key("om/rail")
        .w(RAIL_W)
        .h_full()
        .min_h(0.0)
        .fill(kit.c.bg_deep)
        .border_sides([0.0, 1.0, 0.0, 0.0], kit.c.border_base)
        .child(
            row()
                .key("om/sidebar/top")
                .h(44.0)
                .w_full()
                .px(16.0)
                .items_center()
                .gap(8.0)
                .child(
                    text("OpenMouse")
                        .font(rune::TextStyle::new(13.0, 600.0).lh(16.0).tracking(0.2))
                        .color(kit.c.text_base),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new("Ctrl+K")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(|st: &mut AppState| {
                            st.palette_open = true;
                        })
                        .build(kit)
                        .key("om/sidebar/palette_btn"),
                ),
        )
        .child(hairline(kit))
        .child(col().w_full().px(4.0).pt(14.0).child(devices))
        .child(
            col()
                .w_full()
                .px(16.0)
                .pt(18.0)
                .gap(6.0)
                .child(micro(kit, "Workspace"))
                .child(nav_row(kit, icon_sliders(if s.active_nav == Nav::Devices { kit.c.text_base } else { kit.c.text_muted }), "Devices", "1", s.active_nav == Nav::Devices, "om/sidebar/nav_devices", Box::new(|st: &mut AppState| st.active_nav = Nav::Devices)))
                .child(nav_row(kit, icon_layers(if s.active_nav == Nav::Profiles { kit.c.text_base } else { kit.c.text_muted }), "Profiles", "2", s.active_nav == Nav::Profiles, "om/sidebar/nav_profiles", Box::new(|st: &mut AppState| st.active_nav = Nav::Profiles)))
                .child(nav_row(kit, icon_activity(if s.active_nav == Nav::Lab { kit.c.text_base } else { kit.c.text_muted }), "Hardware Lab", "3", s.active_nav == Nav::Lab, "om/sidebar/nav_lab", Box::new(|st: &mut AppState| st.active_nav = Nav::Lab)))
                .child(nav_row(kit, icon_settings(if s.active_nav == Nav::Settings { kit.c.text_base } else { kit.c.text_muted }), "Settings", "4", s.active_nav == Nav::Settings, "om/sidebar/nav_settings", Box::new(|st: &mut AppState| st.active_nav = Nav::Settings)))
                .child(nav_row(kit, icon_usb(if s.active_nav == Nav::UsbRouting { kit.c.text_base } else { kit.c.text_muted }), "USB Routing", "5", s.active_nav == Nav::UsbRouting, "om/sidebar/nav_usb_routing", Box::new(|st: &mut AppState| st.active_nav = Nav::UsbRouting))),
        )
        .child(el().key("om/sidebar/spacer").grow(1.0))
        .child(footer)
}

/// Context ribbon: rendered ONLY when it carries information (active game or battery saver).
fn ribbon(s: &AppState, kit: &Kit) -> Option<El> {
    let hz = s.selected_readout().and_then(|ro| ro.value("polling_rate").and_then(|v| v.as_f64())).unwrap_or(0.0) as u64;
    let (label, active) = if let Some(g) = &s.active_game {
        let locked = s.selected_key.as_ref().map(|dk| s.profiles.overrides.contains(&format!("{g}|{dk}"))).unwrap_or(false);
        if locked {
            // Locked is badged once in the inspector header; no top ribbon duplicate (Task 4).
            return None;
        } else {
            (format!("{g} \u{00B7} Active \u{00B7} {hz} Hz"), true)
        }
    } else if s.settings.battery_saver_polling {
        let low = s.selected_readout().map(|ro| {
            ro.battery_pct.map(|b| (b as i32) <= s.settings.battery_saver_threshold as i32).unwrap_or(false)
                && !ro.is_charging.unwrap_or(false)
        }).unwrap_or(false);
        if low && hz > 0 {
            (format!("Battery Saver \u{00B7} <{}% \u{2192} 1000 Hz", s.settings.battery_saver_threshold), false)
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some(
        row()
            .key("om/ribbon")
            .role("button")
            .label(format!("{label}. Open Game Profiles"))
            .focusable(true)
            .h(28.0)
            .w_full()
            .items_center()
            .gap(8.0)
            .on_press_tx(|st: &mut AppState, _tx: &mut rune::Tx| st.active_nav = Nav::Profiles)
            .child(dot(if active { kit.c.bg_accent } else { kit.c.warning.fg }))
            .child(text(label).font(META).color(kit.c.text_muted)),
    )
}

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>) -> El {
    let main_content = match s.active_nav {
        Nav::Devices => crate::view::device::view(s, kit, layer),
        Nav::Profiles => crate::view::profiles::view(s, kit),
        Nav::Settings => crate::view::settings::view(s, kit),
        Nav::Lab => crate::view::lab::view(s, kit),
        Nav::UsbRouting => crate::view::usb_routing::view(s, kit),
    };
    let mut main = col()
        .key("om/main")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(kit.c.page)
        .px(32.0)
        .py(24.0)
        .gap(12.0);
    if let Some(r) = ribbon(s, kit) {
        main = main.child(r);
    }
    let main = main.child(
        col()
            .key("om/main_content")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .w_full()
            .transition(Transition::blur_replace())
            .child(main_content),
    );
    let body = row()
        .key("om/shell")
        .w_full()
        .h_full()
        .fill(kit.c.page)
        .child(rail(s, kit))
        .child(main);
    if s.settings.opacity < 100 {
        body.opacity(s.settings.opacity as f32 / 100.0)
    } else {
        body
    }
}