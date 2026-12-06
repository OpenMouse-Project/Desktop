use crate::state::AppState;
use crate::theme::MONO_META;
use crate::theme::specular_top;
use crate::view::{RAIL_W, with_specular};
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, ScrollBar, TextInput};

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

fn palette_row(kit: &Kit, parent: El, item: &crate::state::PaletteItem, selected: bool) -> El {
    let cmd = item.cmd.clone();
    let mut r = el()
        .h(36.0)
        .w_full()
        .radius(6.0)
        .px(12.0)
        .role("option")
        .label(item.label.clone())
        .focusable(true)
        .focus_selected(selected)
        // Selected row: `bg.selected` + left 2px accent bar (spec §4).
        .fill(if selected { crate::theme::selected_fill(kit) } else { rune::Color::TRANSPARENT })
        .border_sides([0.0, 0.0, 0.0, 2.0], if selected { kit.c.bg_accent } else { rune::Color::TRANSPARENT })
        .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| st.run_palette_cmd(&cmd, tx));
    let mut inner = row()
        .h_full()
        .w_full()
        .items_center()
        .child(text(item.label.clone()).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
        .child(el().grow(1.0));
    if selected {
        inner = inner.child(text("\u{21B5}").font(crate::theme::META).color(kit.c.text_muted));
    }
    r = r.child(inner);
    parent.child(kit.interactive(r).key(item.key.clone()))
}

fn palette_dialog(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    if !s.palette_open {
        return;
    }
    let items = s.palette_items();
    let sel = if items.is_empty() { 0 } else { s.palette_sel.min(items.len() - 1) };
    // Filter results land instantly (no layout-spring lag while typing); the dialog
    // container itself keeps its animated entrance/exit.
    let mut list = col().key("om/palette/items").gap(4.0).w_full().instant_changes();
    for (i, item) in items.iter().enumerate() {
        list = palette_row(kit, list, item, i == sel);
    }
    if items.is_empty() {
        list = list.child(text("No matching commands").font(crate::theme::META).color(kit.c.text_muted));
    }
    let input = TextInput::new(&s.palette_query)
        .label("Command palette")
        .placeholder("Type a command\u{2026}")
        .autofocus()
        .width(Some(480.0))
        .on_edit(|st: &mut AppState| &mut st.palette_query)
        .build(kit)
        .key("om/palette/input")
        // The focused input would otherwise consume arrows/Enter for caret movement;
        // preview intercepts them for palette selection + execution.
        .on_key_preview(|st: &mut AppState, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            match &ev.key {
                rune::Key::Down => {
                    st.palette_navigate(true, tx);
                    true
                }
                rune::Key::Up => {
                    st.palette_navigate(false, tx);
                    true
                }
                // Bare j/k type into the filter (S-Class patch Task 1); Ctrl+N/P navigate.
                rune::Key::Command('n') => {
                    st.palette_navigate(true, tx);
                    true
                }
                rune::Key::Command('p') => {
                    st.palette_navigate(false, tx);
                    true
                }
                rune::Key::Enter => st.execute_palette_selected(tx),
                _ => false,
            }
        });
    // Bounded scroll viewport so the full command list never overflows the window;
    // soft edge fade instead of a hard clip.
    let list_view = col()
        .child(list)
        .key("om/palette/scroll")
        .w_full()
        .h(360.0)
        .min_h(0.0)
        .scroll(crate::view::device::scroll_spec())
        .scroll_bar(kit)
        .clip_fade(0.0, 12.0, 0.0, 12.0);
    let body = col().key("om/palette/body").gap(12.0).w_full().px(20.0).child(input).child(list_view);
    Dialog::new("om/palette", "Command Palette")
        .open(true)
        .width(520.0)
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
    let discard = Button::new("Discard (Esc)")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.discard_staged())
        .build(kit)
        .key("om/staged-bar/discard");
    let apply = Button::new("Apply (Ctrl+Enter)")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| st.apply_staged())
        .build(kit)
        .key("om/staged-bar/apply");
    // Sticky footer (spec Screen 1): full-width elevated bar with the exact staged
    // diff, docked to the bottom of the main canvas (offset by the rail width).
    // Presence transition: the footer blur-fades in/out instead of popping.
    let bar = el()
        .key("om/staged-bar/pill")
        .transition(rune::Transition::blur_replace())
        .w_full()
        .h(56.0)
        .fill(kit.c.layer_03)
        .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_base)
        .child(
            row()
                .h_full()
                .w_full()
                .px(16.0)
                .gap(12.0)
                .items_center()
                .child(
                    text(s.staged_diff_summary())
                        .font(crate::theme::META)
                        .color(kit.c.text_base)
                        .truncate()
                        .key("om/staged-bar/summary")
                        .role("label")
                        .label(s.staged_diff_summary()),
                )
                .child(el().grow(1.0))
                .child(discard)
                .child(apply),
        );
    let bar = with_specular(kit, bar);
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
                    .child(bar),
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
    crate::view::usb_cards::usb_inspector(s, kit, layer);
    crate::view::usb_cards::usb_guide_popover(s, kit, layer);
    conflict_banner(s, kit, layer);
    confirm_dialog(s, kit, layer);
    staged_bar(s, kit, layer);
    inspector_dialog(s, kit, layer);
    palette_dialog(s, kit, layer);
    toasts(s, kit, layer);
}