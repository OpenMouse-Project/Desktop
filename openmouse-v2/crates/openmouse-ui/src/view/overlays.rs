use crate::state::{AppState, Nav};
use crate::theme::MONO_META;
use crate::theme::specular_top;
use crate::view::{RAIL_W, with_specular};
use openmouse_core::engine::{EngineCmd, TileState};
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextInput};

fn confirm_dialog(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    let Some(warning) = &s.pending_warning else { return };
    let confirm = crate::view::danger_button(kit, "Confirm write", "om/confirm/confirm", false, |st: &mut AppState| st.confirm_pending());
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.pending_warning = None)
        .build(kit)
        .key("om/confirm/cancel");
    let footer = row().key("om/confirm/footer").w_full().gap(8.0).justify_end().child(cancel).child(confirm);
    Dialog::new("confirm_write", "Confirm write")
        .open(true)
        .width(440.0)
        .fit()
        .on_close(|st: &mut AppState| st.pending_warning = None)
        .description(warning.message.clone())
        .child(el().key("om/confirm/specular").h(1.0).w_full().fill(specular_top(kit)))
        .child(
            col()
                .px(20.0)
                .gap(4.0)
                .child(
                    text(format!("{} \u{2192} {}", warning.control_id, warning.value))
                        .font(MONO_META)
                        .color(kit.c.text_base),
                )
                .child(text(warning.key.clone()).font(MONO_META).color(kit.c.text_muted)),
        )
        .footer(footer)
        .build(kit, layer);
}

fn palette_row(kit: &Kit, parent: El, label: String, key: String, selected: bool, action: Box<dyn Fn(&mut AppState) + Send + Sync>) -> El {
    let r = el()
        .h(36.0)
        .w_full()
        .radius(6.0)
        .px(12.0)
        .fill(if selected { kit.c.layer_02 } else { rune::Color::TRANSPARENT })
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| action(st))
        .child(row().h_full().items_center().child(text(label).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base)));
    parent.child(kit.interactive(r).key(key))
}

fn palette_dialog(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    if !s.palette_open {
        return;
    }
    let query = s.palette_query.text.to_lowercase();
    let mut items = col().key("om/palette/items").gap(2.0).w_full();
    let mut first_row = true;
    let mut take_first = |items: El, label: String, key: String, action: Box<dyn Fn(&mut AppState) + Send + Sync>| {
        let selected = first_row;
        first_row = false;
        palette_row(kit, items, label, key, selected, action)
    };
    for (device_key, tile) in &s.tiles {
        let TileState::Connected(ro) = tile else { continue };
        let label = format!("Device: {}", ro.name);
        if !query.is_empty() && !label.to_lowercase().contains(&query) {
            continue;
        }
        let dk = device_key.clone();
        items = take_first(
            items,
            label,
            format!("om/palette/device_{}", crate::view::device_list_key(device_key)),
            Box::new(move |st: &mut AppState| {
                st.selected_key = Some(dk.clone());
                st.send(EngineCmd::Select { key: dk.clone() });
                if let Some(ro) = st.selected_readout() {
                    st.active_tab = ro.tabs.first().cloned().unwrap_or_default();
                }
                st.palette_open = false;
            }),
        );
    }
    for (page, label) in [
        (Nav::Devices, "Go to Devices"),
        (Nav::Profiles, "Go to Game Profiles"),
        (Nav::Lab, "Go to Hardware Lab"),
        (Nav::Settings, "Go to Settings"),
    ] {
        if !query.is_empty() && !label.to_lowercase().contains(&query) {
            continue;
        }
        items = take_first(items, label.to_string(), format!("om/palette/page_{page:?}"), Box::new(move |st: &mut AppState| {
            st.active_nav = page;
            st.palette_open = false;
        }));
    }
    if query.is_empty() || "rescan devices".contains(&query) {
        items = take_first(items, "Rescan Devices".to_string(), "om/palette/rescan".to_string(), Box::new(|st: &mut AppState| {
            st.send(EngineCmd::Rescan);
            st.palette_open = false;
        }));
    }
    if query.is_empty() || "toggle omarchy theme sync".contains(&query) {
        items = take_first(items, "Toggle Omarchy Theme Sync".to_string(), "om/palette/toggle_sync".to_string(), Box::new(|st: &mut AppState| {
            st.mutate_settings(|settings| settings.sync_omarchy_theme = !settings.sync_omarchy_theme);
            st.palette_open = false;
        }));
    }
    if query.is_empty() || format!("about openmouse {}", env!("CARGO_PKG_VERSION")).contains(&query) {
        items = take_first(items, format!("About OpenMouse v{}", env!("CARGO_PKG_VERSION")), "om/palette/about".to_string(), Box::new(|st: &mut AppState| {
            st.toasts.push(format!("OpenMouse v{} \u{00B7} settings \u{2192} System for details", env!("CARGO_PKG_VERSION")));
            st.palette_open = false;
        }));
    }
    let input = TextInput::new(&s.palette_query)
        .label("Command palette")
        .placeholder("Type a command\u{2026}")
        .autofocus()
        .width(Some(400.0))
        .on_edit(|st: &mut AppState| &mut st.palette_query)
        .build(kit)
        .key("om/palette/input");
    let body = col().key("om/palette/body").gap(12.0).w_full().px(20.0).child(input).child(items);
    Dialog::new("om/palette", "Command Palette")
        .open(true)
        .width(440.0)
        .fit()
        .on_close(|st: &mut AppState| st.palette_open = false)
        .child(el().key("om/palette/specular").h(1.0).w_full().fill(specular_top(kit)))
        .child(body)
        .build(kit, layer);
}

fn toasts(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    if s.toasts.is_empty() {
        return;
    }
    let mut stack = col().key("om/toasts").gap(6.0);
    for toast in s.toasts.iter().rev().take(3) {
        stack = stack.child(with_specular(
            kit,
            el()
                .radius(12.0)
                .fill(kit.c.layer_03)
                .border(1.0, kit.c.border_base)
                .px(12.0)
                .py(7.0)
                .child(text(toast.clone()).font(crate::theme::META).color(kit.c.text_base)),
        ));
    }
    layer.push(row().key("om/toasts_anchor").child(stack));
}

fn staged_bar(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    if s.staged_writes.is_empty() {
        return;
    }
    let n = s.staged_writes.len();
    let label = if n == 1 {
        "1 unsaved change".to_string()
    } else {
        format!("{n} unsaved changes")
    };
    let discard = Button::new("Discard")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.discard_staged())
        .build(kit)
        .key("om/staged-bar/discard");
    let apply = Button::new("Apply")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| st.apply_staged())
        .build(kit)
        .key("om/staged-bar/apply");
    let pill = el()
        .key("om/staged-bar/pill")
        .radius(22.0)
        .fill(kit.c.layer_03)
        .border(1.0, kit.c.border_base)
        .child(
            row()
                .h(44.0)
                .px(14.0)
                .gap(8.0)
                .items_center()
                .child(text(label).font(crate::theme::META).color(kit.c.text_base))
                .child(discard)
                .child(apply),
        );
    let pill = with_specular(kit, pill);
    // Offset the full-window layer by the rail width so the dock centers in the main canvas,
    // with a full-width column so items_center actually centers (content-width was the old bug).
    layer.push(
        el()
            .key("om/staged-bar")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pl(RAIL_W)
            .child(
                col()
                    .key("om/staged-bar/col")
                    .w_full()
                    .h_full()
                    .justify_end()
                    .items_center()
                    .pb(16.0)
                    .child(pill),
            ),
    );
}

fn inspector_dialog(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    if !s.inspector_open {
        return;
    }
    let mut body = col().key("om/inspector/body").gap(4.0).w_full();
    if s.sniff_lines.is_empty() {
        body = body.child(text("No packets captured yet. Run: omctl sniff").font(MONO_META).color(kit.c.text_muted));
    }
    for line in s.sniff_lines.iter().rev().take(15) {
        body = body.child(text(line.clone()).font(MONO_META).color(kit.c.text_base));
    }
    Dialog::new("om/inspector", "Packet Inspector")
        .open(true)
        .width(560.0)
        .fit()
        .on_close(|st: &mut AppState| st.inspector_open = false)
        .child(body)
        .build(kit, layer);
}

fn conflict_banner(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    // Shown for detected rival peripheral suites; `always_alert_conflicts`
    // widens it beyond active games (v1 alerted always for G HUB/Synapse).
    if s.conflicting_apps.is_empty() || s.conflict_dismissed {
        return;
    }
    if !s.settings.always_alert_conflicts && s.active_game.is_none() {
        return;
    }
    let names = s.conflicting_apps.join(", ");
    let dismiss = Button::new("Dismiss")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.conflict_dismissed = true)
        .build(kit)
        .key("om/conflict-banner/dismiss");
    let pill = with_specular(
        kit,
        el()
            .key("om/conflict-banner")
            .radius(12.0)
            .fill(kit.c.layer_03)
            .border(1.0, kit.c.border_base)
            .child(
                row()
                    .px(14.0)
                    .py(9.0)
                    .gap(10.0)
                    .items_center()
                    .child(
                        text(format!("{names} running in the background may fight OpenMouse for this device."))
                            .font(crate::theme::META)
                            .color(kit.c.text_base),
                    )
                    .child(dismiss),
            ),
    );
    layer.push(
        el()
            .key("om/conflict-banner-anchor")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pl(crate::view::RAIL_W)
            .child(
                col()
                    .key("om/conflict-banner/col")
                    .w_full()
                    .h_full()
                    .items_center()
                    .pt(12.0)
                    .child(pill),
            ),
    );
}

pub fn mount(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    conflict_banner(s, kit, layer);
    confirm_dialog(s, kit, layer);
    staged_bar(s, kit, layer);
    inspector_dialog(s, kit, layer);
    palette_dialog(s, kit, layer);
    toasts(s, kit, layer);
}