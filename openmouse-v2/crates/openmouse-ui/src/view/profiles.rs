use crate::state::AppState;
use crate::theme::{META, TITLE};
use crate::view::dot;
use openmouse_core::GameProfile;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, Switch, TextInput};

fn sanitize(key: &str) -> String {
    key.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn summary(profile: &GameProfile) -> String {
    profile
        .values
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn profile_row(s: &AppState, kit: &Kit, game: &str, device_key: &str, profile: &GameProfile) -> El {
    let locked = s.profiles.overrides.contains(&format!("{game}|{device_key}"));
    let running = s.active_game.as_deref() == Some(game);
    let g1 = game.to_string();
    let dk1 = device_key.to_string();
    let auto_switch = Switch::new(profile.auto_apply)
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
        .key(format!("profiles/auto/{}_{}", sanitize(game), sanitize(device_key)));
    let g2 = game.to_string();
    let dk2 = device_key.to_string();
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
        .key(format!("profiles/lock/{}_{}", sanitize(game), sanitize(device_key)));
    let g3 = game.to_string();
    let dk3 = device_key.to_string();
    let delete_key = format!("profiles/delete/{}_{}", sanitize(game), sanitize(device_key));
    let delete_btn = crate::view::danger_button(kit, "Delete", &delete_key, locked, move |st: &mut AppState| {
        st.send(openmouse_core::engine::EngineCmd::DeleteProfile {
            game: g3.clone(),
            device_key: dk3.clone(),
        });
    });

    let mut r = row()
        .key(format!("profiles/row/{}_{}", sanitize(game), sanitize(device_key)))
        .h(48.0)
        .w_full()
        .items_center()
        .gap(12.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            col()
                .w(170.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(game.to_string())
                        .font(rune::TextStyle::new(13.0, 500.0).lh(16.0))
                        .color(kit.c.text_base),
                )
                .child(text(summary(profile)).font(META).color(kit.c.text_muted)),
        )
        .child(row().gap(8.0).items_center().child(text("Auto-apply").font(META).color(kit.c.text_muted)).child(auto_switch));
    if device_key == "*" {
        r = r.child(text("Shared").font(META).color(kit.c.text_muted));
    }
    if locked {
        r = r.child(row().gap(6.0).items_center().child(dot(kit.c.warning.fg)).child(text("Locked").font(META).color(kit.c.text_muted)));
    }
    if running {
        r = r.child(row().gap(6.0).items_center().child(dot(kit.c.success.fg)).child(text("Running").font(META).color(kit.c.text_muted)));
    }
    r.child(el().grow(1.0)).child(lock_btn).child(delete_btn)
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let mut list = col().key("profiles/list").w_full();
    match s.selected_readout() {
        Some(ro) => {
            let device_key = ro.key.as_str().to_string();
            list = list.child(
                text(format!("Device: {} ({})", ro.name, device_key))
                    .font(META)
                    .color(kit.c.text_muted)
                    .pb(10.0),
            );
            let blank = rune::TextEdit::new("");
            let current = s.text_edits.get("profiles/new_game").unwrap_or(&blank);
            let input = TextInput::new(current)
                .placeholder("Game name")
                .width(Some(320.0))
                .on_edit(|state: &mut AppState| {
                    state
                        .text_edits
                        .entry("profiles/new_game".to_string())
                        .or_insert_with(|| rune::TextEdit::new(""))
                })
                .build(kit)
                .key("profiles/new_game_input");
            let capture_key = device_key.clone();
            let capture = Button::new("Capture Current Device")
                .variant(ButtonVariant::Submit)
                .on_press(move |state: &mut AppState| {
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
                    state.send(openmouse_core::engine::EngineCmd::SetProfile {
                        game,
                        device_key: capture_key.clone(),
                        profile: GameProfile { values, auto_apply: false },
                    });
                })
                .build(kit)
                .key("profiles/capture");
            list = list.child(
                row()
                    .key("profiles/capture_row")
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .pb(10.0)
                    .child(input)
                    .child(capture),
            );
            for (game, devices) in &s.profiles.store {
                if let Some(profile) = devices.get(&device_key) {
                    list = list.child(profile_row(s, kit, game, &device_key, profile));
                }
                if let Some(profile) = devices.get("*") {
                    list = list.child(profile_row(s, kit, game, "*", profile));
                }
            }
        }
        None => {
            list = list.child(
                text("Connect a device to capture profiles.")
                    .font(META)
                    .color(kit.c.text_muted)
                    .pb(10.0),
            );
            for (game, devices) in &s.profiles.store {
                for (device_key, profile) in devices {
                    list = list.child(profile_row(s, kit, game, device_key, profile));
                }
            }
        }
    }
    if s.profiles.store.is_empty() {
        list = list.child(text("No game profiles yet.").font(META).color(kit.c.text_muted).pt(12.0));
    }

    col()
        .key("profiles")
        .h_full()
        .min_h(0.0)
        .grow(1.0)
        .w_full()
        .gap(14.0)
        .child(text("Game Profiles").font(TITLE).color(kit.c.text_base))
        .child(
            col()
                .w_full()
                .max_w(680.0)
                .self_center()
                .child(list)
                .key("profiles/scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(crate::view::device::scroll_spec())
                .scroll_bar(kit),
        )
}