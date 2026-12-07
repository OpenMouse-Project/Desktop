// Games & Apps 15-preset catalog strip + local apps (Doc 07).

use crate::state::AppState;
use crate::theme::{META, MONO_META, hex_color};
use crate::view::{dot, micro, surface_card};
use openmouse_core::{GAME_PRESETS, LocalAppKind};
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

pub fn catalog_strip(s: &AppState, kit: &Kit) -> El {
    // 1. Top Action Bar
    let add_game_btn = Button::new("+ Add game or app")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| {
            st.modal = crate::state_extras::ActiveModal::AddLocalApp {
                kind: LocalAppKind::Game,
                activation: openmouse_core::ActivationMode::Running,
                picker_open: false,
                running: Vec::new(),
                error: None,
            };
        })
        .build(kit)
        .key("om/games/add_local_btn");

    let request_btn = Button::new("Request a Game")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            st.modal = crate::state_extras::ActiveModal::GameRequest {
                submitted_tick: None,
                os_tab: 0,
            };
        })
        .build(kit)
        .key("om/games/request_btn");

    let share_btn = Button::new("Share OMK1")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            if let Some((ro, _)) = st.selected_display_readout() {
                let (k, n) = (ro.key.as_str().to_string(), ro.name.clone());
                st.open_share_profile(&k, &n, None);
            } else {
                st.open_share_profile("default", "OpenMouse Device", None);
            }
        })
        .build(kit)
        .key("om/games/share_omk1");

    let action_bar = row()
        .key("om/games/action_bar")
        .w_full()
        .items_center()
        .gap(12.0)
        .child(add_game_btn)
        .child(request_btn)
        .child(share_btn);

    // 2. Your Apps Section (`s.local_apps`)
    let mut your_apps_content = col()
        .key("om/games/your_apps_content")
        .w_full()
        .gap(8.0);

    if s.local_apps.is_empty() {
        your_apps_content = your_apps_content.child(
            text("Add custom games or desktop apps for automatic profile switching.")
                .font(META)
                .color(kit.c.text_muted)
                .key("om/games/empty_hint"),
        );
    } else {
        let mut row_el = row().key("om/games/your_apps_row").w_full().wrap().gap(8.0);
        for app in &s.local_apps {
            let id = app.id.clone();
            let name = app.name.clone();
            let exec = app.executable.clone();
            let is_game = matches!(app.kind, LocalAppKind::Game);
            let badge_label = if is_game { "Game" } else { "App" };
            let running = s.active_game.as_deref() == Some(name.as_str());

            let id_rm = id.clone();
            let remove_btn = Button::new(format!("Remove {name}"))
                .variant(ButtonVariant::Ghost)
                .on_press(move |st: &mut AppState| {
                    st.remove_local_app(&id_rm);
                })
                .build(kit)
                .key(format!("om/games/remove_{}", sanitize(&id)));

            let card = surface_card(kit)
                .key(format!("om/games/app_{}", sanitize(&id)))
                .w(240.0)
                .child(
                    col().w_full().gap(6.0)
                        .child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(6.0)
                                .child(text(name).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).grow(1.0).truncate())
                                .child(
                                    el()
                                        .radius(4.0)
                                        .fill(kit.c.layer_02)
                                        .px(6.0)
                                        .py(2.0)
                                        .child(text(badge_label).font(META).color(kit.c.text_muted)),
                                ),
                        )
                        .child(text(exec).font(MONO_META).color(kit.c.text_muted).truncate())
                        .child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(6.0)
                                .child(if running {
                                    row().items_center().gap(4.0).child(dot(kit.c.success.fg)).child(text("Running").font(META).color(kit.c.success.fg))
                                } else {
                                    row().items_center().gap(4.0).child(dot(kit.c.text_faint)).child(text("Idle").font(META).color(kit.c.text_faint))
                                })
                                .child(el().grow(1.0))
                                .child(remove_btn),
                        ),
                );
            row_el = row_el.child(card);
        }
        your_apps_content = your_apps_content.child(row_el);
    }

    let your_apps_section = col()
        .key("om/games/your_apps_section")
        .w_full()
        .gap(12.0)
        .child(micro(kit, "Your Custom Apps & Games"))
        .child(your_apps_content);

    // 3. OpenMouse 15 Built-in Game Presets Grid
    let mut grid_col = col().key("om/games/presets_grid").w_full().gap(12.0);
    
    let mut chunk_row = row().key("om/games/preset_chunk_0").w_full().gap(12.0);
    for (i, preset) in GAME_PRESETS.iter().enumerate() {
        if i > 0 && i % 3 == 0 {
            grid_col = grid_col.child(chunk_row);
            chunk_row = row().key(format!("om/games/preset_chunk_{}", i / 3)).w_full().gap(12.0);
        }

        let slug = preset.slug;
        let p_name = preset.name;
        let category = preset.category;
        let exec = preset.executables.first().copied().unwrap_or("game");
        let accent = hex_color(preset.accent_hex);
        let dpi = preset.suggested_dpi;
        let hz = preset.suggested_polling_hz;
        let configured = s.profiles.store.contains_key(p_name);

        let p_clone = *preset;
        let configure_btn = Button::new(if configured { "Re-apply" } else { "Configure" })
            .variant(if configured { ButtonVariant::Ghost } else { ButtonVariant::Submit })
            .on_press(move |st: &mut AppState| {
                st.apply_game_preset(&p_clone);
            })
            .build(kit)
            .key(format!("om/games/preset_{slug}"))
            .label(format!("Configure {p_name}"));

        let stripe = el().w(4.0).h(84.0).radius(2.0).fill(accent);
        let details = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(6.0)
                    .child(text(p_name).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).grow(1.0).truncate())
                    .child(
                        el()
                            .radius(4.0)
                            .fill(kit.c.layer_02)
                            .px(6.0)
                            .py(2.0)
                            .child(text(category).font(META).color(kit.c.text_muted)),
                    ),
            )
            .child(text(exec).font(MONO_META).color(kit.c.text_muted).truncate())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(text(format!("{dpi} DPI \u{00B7} {hz} Hz")).font(META).color(kit.c.text_muted))
                    .child(configure_btn),
            );

        let card = surface_card(kit)
            .key(format!("om/games/preset_card_{slug}"))
            .grow(1.0)
            .min_w(0.0)
            .child(row().w_full().items_center().gap(10.0).child(stripe).child(details));
        chunk_row = chunk_row.child(card);
    }
    grid_col = grid_col.child(chunk_row);

    let presets_section = col()
        .key("om/games/presets_section")
        .w_full()
        .gap(12.0)
        .child(micro(kit, "OpenMouse Built-in Game Presets"))
        .child(grid_col);

    col()
        .key("om/games/catalog_strip_root")
        .w_full()
        .gap(24.0)
        .px(24.0)
        .py(20.0)
        .child(action_bar)
        .child(your_apps_section)
        .child(presets_section)
}
