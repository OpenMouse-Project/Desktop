use crate::state::AppState;
use crate::theme::{META, MONO_META, TITLE};
use crate::view::{dot, micro};
use openmouse_core::GameProfile;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, Switch, TextInput};
fn sanitize(key: &str) -> String { key.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect() }
fn summary(profile: &GameProfile) -> String {
    profile.values.iter().map(|(k, v)| format!("{} = {}", crate::view::profile_human_label(k), crate::state::fmt_staged_value(v))).collect::<Vec<_>>().join(" · ")
}
struct Entry { id: String, game: String, device_key: String, profile: GameProfile }
fn entries_for(s: &AppState) -> Vec<Entry> {
    let selected = s.selected_key.clone();
    let mut out = Vec::new();
    for (game, devices) in &s.profiles.store {
        for (device_key, profile) in devices {
            if selected.as_ref().map(|dk| device_key == dk || device_key == "*").unwrap_or(true) {
                out.push(Entry { id: format!("{game}|{device_key}"), game: game.clone(), device_key: device_key.clone(), profile: profile.clone() });
            }
        }
    }
    out
}
fn profile_row(s: &AppState, kit: &Kit, entry: &Entry, selected: bool) -> El {
    let locked = s.profiles.overrides.contains(&entry.id);
    let running = s.active_game.as_deref() == Some(entry.game.as_str());
    let id = entry.id.clone();
    let sec_id = entry.id.clone();
    let sec_game = entry.game.clone();
    let sec_device = entry.device_key.clone();
    let sec_profile = entry.profile.clone();
    row()
        .key(format!("profiles/row/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key)))
        .role("button")
        .label(format!("{}{}", entry.game, match (running, locked) { (true, true) => ", running, locked", (true, false) => ", running", (false, true) => ", locked", (false, false) => "" }))
        .focusable(true)
        .focus_selected(selected)
        .h(48.0)
        .w_full()
        .radius(6.0)
        .px(10.0)
        .items_center()
        .gap(8.0)
        .fill(if selected { crate::theme::selected_fill(kit) } else { rune::Color::TRANSPARENT })
        .border_sides([0.0, 0.0, 0.0, 2.0], if selected { kit.c.bg_accent } else { rune::Color::TRANSPARENT })
        .hover(kit.c.hover)
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
            st.profile_sel = Some(id.clone());
            st.profile_delete_arm = None;
        })
        // Right-click exports this profile's TOML (power-user shortcut for the inspector button).
        .on_secondary_press_local(move |st: &mut AppState, _p, _tx: &mut rune::Tx| {
            st.profile_sel = Some(sec_id.clone());
            crate::view::export_profile_toml_file(st, &sec_game, &sec_device, &sec_profile);
        })
        .child(dot(if running { kit.c.success.fg } else { rune::Color::TRANSPARENT }))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(entry.game.clone())
                        .font(rune::TextStyle::new(13.0, 500.0).lh(16.0))
                        .color(kit.c.text_base)
                        .truncate(),
                )
                .child(text(summary(&entry.profile)).font(META).color(kit.c.text_muted).truncate()),
        )
        // Subtle dot only (S-Class Task 4): the one clear Locked badge lives in the inspector header.
        .child(if locked { dot(kit.c.warning.fg) } else { dot(rune::Color::TRANSPARENT) })
}

fn value_row(kit: &Kit, label: &str, value: String, key: &str) -> El {
    row()
        .key(key.to_string())
        .h(40.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(text(label.to_string()).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
        .child(text(value).font(MONO_META).color(kit.c.text_muted))
}

fn inspector(s: &AppState, kit: &Kit, entry: &Entry) -> El {
    let locked = s.profiles.overrides.contains(&entry.id);
    let running = s.active_game.as_deref() == Some(entry.game.as_str());
    let g1 = entry.game.clone();
    let dk1 = entry.device_key.clone();
    let auto_switch = Switch::new(entry.profile.auto_apply)
        .label(format!("Auto-apply {}", entry.game))
        .hide_label()
        .on_toggle(move |st: &mut AppState| {
            let Some(cur) = st.profiles.get(&g1, &dk1).cloned() else { return };
            let mut next = cur.clone();
            next.auto_apply = !cur.auto_apply;
            st.send(openmouse_core::engine::EngineCmd::SetProfile {
                game: g1.clone(),
                device_key: dk1.clone(),
                profile: next,
            });
        })
        .build(kit)
        .key(format!("profiles/auto/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key)));
    let g2 = entry.game.clone();
    let dk2 = entry.device_key.clone();
    let lock_btn = Button::new(if locked { "Release" } else { "Lock" })
        .variant(ButtonVariant::Ghost)
        .on_press(move |st: &mut AppState| {
            let now = st.profiles.overrides.contains(&format!("{g2}|{dk2}"));
            st.send(openmouse_core::engine::EngineCmd::SetProfileOverride {
                game: g2.clone(),
                device_key: dk2.clone(),
                overridden: !now,
            });
        })
        .build(kit)
        .key(format!("profiles/lock/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key)));
    let g3 = entry.game.clone();
    let dk3 = entry.device_key.clone();
    let armed = s.profile_delete_arm.as_deref() == Some(entry.id.as_str());
    let delete_btn = crate::view::danger_button(kit, if armed { "Confirm delete" } else { "Delete" }, &format!("profiles/delete/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key)), locked, move |st: &mut AppState| {
        let id = format!("{g3}|{dk3}");
        if st.profile_delete_arm.as_deref() == Some(id.as_str()) {
            st.profile_delete_arm = None;
            st.profile_sel = None;
            st.send(openmouse_core::engine::EngineCmd::DeleteProfile {
                game: g3.clone(),
                device_key: dk3.clone(),
            });
        } else {
            st.profile_delete_arm = Some(id);
        }
    });
    let g4 = entry.game.clone();
    let dk4 = entry.device_key.clone();
    let profile4 = entry.profile.clone();
    let export_btn = Button::new("Export TOML")
        .variant(ButtonVariant::Ghost)
        .on_press(move |st: &mut AppState| crate::view::export_profile_toml_file(st, &g4, &dk4, &profile4))
        .build(kit)
        .key(format!("profiles/export/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key)));

    let mut header_row = row()
        .key("om/profiles/inspector_header")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(text(entry.game.clone()).font(TITLE).color(kit.c.text_base));
    if locked {
        header_row = header_row.child(
            el()
                .key("om/profiles/inspector_locked")
                .radius(4.0)
                .border(1.0, kit.c.warning.fg.alpha(0.40))
                .px(6.0)
                .py(2.0)
                .child(text("Locked").font(META).color(kit.c.warning.fg)),
        );
    }
    let mut body = col()
        .key("om/profiles/inspector")
        .w_full()
        .gap(0.0)
        .child(header_row)
        .child(
            text(format!("Device: {}", if entry.device_key == "*" { "All devices (*)".to_string() } else { entry.device_key.clone() }))
                .font(MONO_META)
                .color(kit.c.text_muted)
                .pt(2.0)
                .pb(10.0),
        );
    let notice = |key: &str, c: rune::Color, label: &str| {
        row().key(key.to_string()).gap(6.0).items_center().pb(8.0)
            .child(dot(c))
            .child(text(label.to_string()).font(META).color(kit.c.text_muted))
    };
    if running {
        body = body.child(notice("om/profiles/inspector_running", kit.c.success.fg, "Running"));
    }
    body = body.child(col().pb(6.0).child(micro(kit, "Overrides")));
    if entry.profile.values.is_empty() {
        body = body.child(text("No overrides recorded.").font(META).color(kit.c.text_muted));
    }
    for (k, v) in &entry.profile.values {
        body = body.child(value_row(kit, &crate::view::profile_human_label(k), crate::state::fmt_staged_value(v), &format!("om/profiles/value_{}", sanitize(k))));
    }
    let exe_key = format!("profiles/executable/{}_{}", sanitize(&entry.game), sanitize(&entry.device_key));
    body = body.child(crate::view::executable_input_row(s, kit, &entry.game, &entry.device_key, &exe_key));
    // Hug content (S-Class Task 4): no grow spacer void between Executable and Auto-apply.
    body = body
        .child(el().h(12.0))
        .child(
            row()
                .key("om/profiles/inspector_actions")
                .h(48.0)
                .w_full()
                .items_center()
                .gap(16.0)
                .px(2.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], kit.c.border_weak)
                .child(text("Auto-apply").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
                .child(auto_switch),
        )
        .child(
            row()
                .key("om/profiles/inspector_buttons")
                .w_full()
                .gap(8.0)
                .justify_end()
                .pt(8.0)
                .child(export_btn)
                .child(lock_btn)
                .child(delete_btn),
        );
    body
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let entries = entries_for(s);
    let selected_entry = s
        .profile_sel
        .as_ref()
        .and_then(|id| entries.iter().find(|e| &e.id == id))
        .or_else(|| s.active_game.as_ref().and_then(|g| entries.iter().find(|e| &e.game == g)))
        .or_else(|| entries.first());
    let selected_id = selected_entry.map(|e| e.id.clone());
    let query = s
        .text_edits
        .get("profiles/search")
        .map(|e| e.text.to_lowercase())
        .unwrap_or_default();

    // Left column (35%): searchable list + new-profile capture.
    let blank = rune::TextEdit::new("");
    let search_edit = s.text_edits.get("profiles/search").unwrap_or(&blank);
    let search = TextInput::new(search_edit)
        .label("Search profiles")
        .placeholder("Search profiles")
        .width(Some(240.0))
        .on_edit(|state: &mut AppState| {
            state
                .text_edits
                .entry("profiles/search".to_string())
                .or_insert_with(|| rune::TextEdit::new(""))
        })
        .build(kit)
        .key("profiles/search_input");
    let mut list = col().key("profiles/list").w_full().gap(4.0);
    let mut shown = 0usize;
    for entry in entries.iter().filter(|e| query.is_empty() || e.game.to_lowercase().contains(&query)) {
        shown += 1;
        let selected = selected_id.as_deref() == Some(entry.id.as_str());
        list = list.child(profile_row(s, kit, entry, selected));
    }
    if entries.is_empty() {
        list = list.child(text("No profiles for this device yet.").font(META).color(kit.c.text_muted).wrap().w_full());
    } else if shown == 0 {
        list = list.child(text("No profiles match the search.").font(META).color(kit.c.text_muted));
    }
    let new_edit = s.text_edits.get("profiles/new_game").unwrap_or(&blank);
    let new_input = TextInput::new(new_edit)
        .label("Game name")
        .placeholder("Game name")
        .width(Some(124.0))
        .on_edit(|state: &mut AppState| {
            state
                .text_edits
                .entry("profiles/new_game".to_string())
                .or_insert_with(|| rune::TextEdit::new(""))
        })
        .build(kit)
        .key("profiles/new_game_input");
    let capture = Button::new("+ New Profile")
        .variant(ButtonVariant::Submit)
        .on_press(|state: &mut AppState| {
            let game = state
                .text_edits
                .get("profiles/new_game")
                .map(|e| e.text.trim().to_string())
                .unwrap_or_default();
            if game.is_empty() {
                state.toasts.push("Enter a game name first.".into());
                return;
            }
            let Some(readout) = state.selected_readout().cloned() else { return };
            let values = readout.values.into_iter().filter(|(_, v)| !v.is_null()).collect();
            let device_key = readout.key.as_str().to_string();
            state.profile_sel = Some(format!("{game}|{device_key}"));
            state.send(openmouse_core::engine::EngineCmd::SetProfile {
                game,
                device_key,
                profile: GameProfile { values, auto_apply: false },
            });
        })
        .build(kit)
        .key("profiles/capture");
    let left = crate::view::surface_card(kit)
        .key("om/profiles/left")
        .grow(0.54)
        .min_w(0.0)
        .h_full()
        .child(
            col()
                .key("om/profiles/left_inner")
                .w_full()
                .h_full()
                .min_h(0.0)
                .gap(8.0)
                .child(micro(kit, "Profiles"))
                .child(search)
                .child(
                    col()
                        .child(list)
                        .key("profiles/scroll")
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(crate::view::device::scroll_spec())
                        .scroll_bar(kit)
                        .clip_fade(0.0, 12.0, 0.0, 12.0),
                )
                .child(row().key("profiles/new_row").w_full().gap(8.0).items_center().pt(8.0).child(new_input).child(capture)),
        );

    // Right column (65%): selected profile inspector (or an honest placeholder).
    let right_body = match selected_entry {
        Some(entry) => inspector(s, kit, entry),
        None => col()
            .key("om/profiles/inspector_empty")
            .w_full()
            .items_center()
            .justify_center()
            .py(16.0)
            .gap(8.0)
            .child(text("No profile selected").font(TITLE).color(kit.c.text_base))
            .child(
                text("Capture the current device settings as a profile on the left, then tune its overrides here.")
                    .font(META)
                    .color(kit.c.text_muted)
                    .wrap()
                    .w(320.0),
            ),
    };
    // Hug content (final polish Task 4): no h_full stretch — the card wraps tightly
    // below the action buttons instead of leaving a void to the viewport bottom.
    let right = crate::view::surface_card(kit)
        .key("om/profiles/right")
        .grow(1.0)
        .min_w(0.0)
        .self_start()
        .child(right_body);

    let master_detail = row()
        .key("om/profiles/body")
        .w_full()
        .h(380.0)
        .gap(12.0)
        .child(left)
        .child(right);

    let full_page = col()
        .key("om/profiles/page_scroll_content")
        .w_full()
        .gap(16.0)
        .child(master_detail)
        .child(crate::view::games_catalog_view::catalog_strip(s, kit));

    col()
        .key("profiles")
        .h_full()
        .min_h(0.0)
        .grow(1.0)
        .w_full()
        .gap(12.0)
        .child(text(crate::i18n::tr(&s.settings.locale, "header.games_apps")).font(TITLE).color(kit.c.text_base))
        .child(
            col()
                .child(full_page)
                .key("om/profiles/page_scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(crate::view::device::scroll_spec())
                .scroll_bar(kit),
        )
}
