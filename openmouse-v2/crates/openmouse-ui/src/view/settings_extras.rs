//! Doc 10 Settings Page cards: 13 manual themes grid, 12-locale selector,
//! Behaviour toggles, Rescue Hotkey ShortcutRecorder, OMK1 Profile Key card, and Reset.

use crate::state::AppState;
use crate::state_extras::ToastSeverity;
use crate::theme::{META, MONO_META};
use crate::themes_catalog::THEME_PRESETS;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Select, ShortcutRecorder, Switch, TextInput};

fn rgb_color(rgb: [u8; 3]) -> rune::Color {
    crate::theme::hex_color(&format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
}

pub fn themes_grid_card(s: &AppState, kit: &Kit) -> El {
    let mut grid = col().key("om/settings/themes_grid").w_full().gap(8.0);
    for (ri, chunk) in THEME_PRESETS.chunks(4).enumerate() {
        let mut r = row().key(format!("om/settings/themes_r{ri}")).w_full().gap(8.0);
        for p in chunk {
            let id = p.id;
            let name = p.name;
            let is_light = p.is_light;
            let selected = s.settings.theme_preset == id && !s.settings.sync_omarchy_theme;
            let dots = row()
                .gap(4.0)
                .items_center()
                .child(el().size(9.0, 9.0).radius(4.5).fill(rgb_color(p.bg)).border(1.0, kit.c.border_strong))
                .child(el().size(9.0, 9.0).radius(4.5).fill(rgb_color(p.fg)))
                .child(el().size(9.0, 9.0).radius(4.5).fill(rgb_color(p.accent)));
            let tile = el()
                .key(format!("om/settings/theme_{id}"))
                .role("button")
                .label(format!("Theme {name}"))
                .focusable(true)
                .focus_selected(selected)
                .grow(1.0)
                .min_w(0.0)
                .h(56.0)
                .radius(8.0)
                .px(8.0)
                .py(8.0)
                .fill(if selected { crate::theme::selected_fill(kit) } else { kit.c.layer_02 })
                .border(1.0, if selected { kit.c.bg_accent } else { kit.c.border_weak })
                .hover(kit.c.hover)
                .on_press(move |st: &mut AppState| {
                    st.mutate_settings(|x| {
                        x.sync_omarchy_theme = false;
                        x.theme_preset = id.into();
                        x.theme_force_dark = Some(!is_light);
                    });
                })
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_center()
                        .gap(5.0)
                        .child(dots)
                        .child(text(name).font(META).color(kit.c.text_base).truncate()),
                );
            r = r.child(tile);
        }
        grid = grid.child(r);
    }
    crate::view::surface_card(kit).key("om/settings/themes_card").w_full().child(
        col()
            .w_full()
            .gap(10.0)
            .child(crate::view::micro(kit, "Color Themes (13 Manual Presets)"))
            .child(grid),
    )
}

pub fn locale_and_behaviour_rows(s: &AppState, kit: &Kit, layer: &mut Vec<El>) -> Vec<El> {
    let mut rows = Vec::new();
    let labels: Vec<String> = crate::i18n::LOCALES.iter().map(|l| l.native_name.to_string()).collect();
    let current = crate::i18n::locale_name(&s.settings.locale).to_string();
    let lang_select = Select::new("om/settings/locale", &labels)
        .label("Language")
        .current_label(Some(current))
        .width(200.0)
        .on_choose(|st: &mut AppState, chosen: &str, _tx: &mut rune::Tx| {
            if let Some(loc) = crate::i18n::LOCALES.iter().find(|l| l.native_name == chosen) {
                let code = loc.code.to_string();
                st.mutate_settings(|x| x.locale = code);
            }
        })
        .build(kit, layer);

    rows.push(
        row()
            .key("om/settings/locale_row")
            .h(48.0)
            .w_full()
            .items_center()
            .justify_between()
            .px(2.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
            .child(text("Language (12 locales)").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
            .child(lang_select),
    );

    let sw = |key: &str, title: &str, val: bool, f: fn(&mut openmouse_core::AppSettings)| {
        row()
            .key(key.to_string())
            .h(48.0)
            .w_full()
            .items_center()
            .justify_between()
            .px(2.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
            .child(text(title.to_string()).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
            .child(
                Switch::new(val)
                    .flat()
                    .label(title.to_string())
                    .hide_label()
                    .on_toggle(move |st: &mut AppState| st.mutate_settings(f))
                    .build(kit)
                    .key(format!("{key}/switch")),
            )
    };
    rows.push(sw("om/settings/sound_fx", "Sound effects", s.settings.sound_effects, |x| x.sound_effects = !x.sound_effects));
    rows.push(sw("om/settings/expand_adv", "Expand advanced editors", s.settings.expand_advanced_editors, |x| x.expand_advanced_editors = !x.expand_advanced_editors));
    rows.push(sw("om/settings/experimental", "Experimental controls", s.settings.show_experimental, |x| x.show_experimental = !x.show_experimental));

    let recorder = ShortcutRecorder::new(
        "om/settings/rescue_recorder",
        &s.rescue_shortcut,
        |st: &mut AppState| &mut st.rescue_shortcut,
    )
    .label("Rescue hotkey recorder")
    .on_change(|st: &mut AppState, sc, _| {
        if let Some(chord) = sc {
            st.mutate_settings(|x| x.rescue_hotkey = format!("{chord:?}"));
        }
        Ok(())
    })
    .build(kit);

    rows.push(
        row()
            .key("om/settings/rescue_row")
            .h(48.0)
            .w_full()
            .items_center()
            .justify_between()
            .px(2.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
            .child(
                col().gap(2.0)
                    .child(text("Rescue hotkey").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base))
                    .child(text(s.settings.rescue_hotkey.clone()).font(MONO_META).color(kit.c.text_muted)),
            )
            .child(recorder),
    );
    rows
}

pub fn profile_key_card(s: &AppState, kit: &Kit) -> El {
    let code = s.current_device_omk1();
    let code_copy = code.clone();
    let preview: String = if code.len() > 54 { format!("{}…", &code[..54]) } else { code };
    let copy_btn = Button::new("Copy Key")
        .variant(ButtonVariant::Ghost)
        .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
            tx.copy(code_copy.clone());
            st.push_toast(ToastSeverity::Ok, "Copied OMK1 profile key");
        })
        .build(kit)
        .key("om/settings/copy_omk1");

    let blank = rune::TextEdit::new("");
    let edit = s.text_edits.get("settings/omk1_import").unwrap_or(&blank);
    let import_input = TextInput::new(edit)
        .label("Import OMK1 profile key")
        .placeholder("Paste an OMK1: profile key here\u{2026}")
        .width(Some(420.0))
        .on_edit(|st: &mut AppState| {
            st.text_edits.entry("settings/omk1_import".into()).or_insert_with(|| rune::TextEdit::new(""))
        })
        .build(kit)
        .key("om/settings/omk1_input");

    let import_btn = Button::new("Import")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| {
            let raw = st.text_edits.get("settings/omk1_import").map(|e| e.text.clone()).unwrap_or_default();
            match st.import_omk1_key(&raw) {
                Ok(_) => {
                    st.text_edits.insert("settings/omk1_import".into(), rune::TextEdit::new(""));
                }
                Err(e) => {
                    st.push_toast(ToastSeverity::Bad, format!("OMK1 import failed: {e}"));
                }
            }
        })
        .build(kit)
        .key("om/settings/import_omk1");

    crate::view::surface_card(kit).key("om/settings/omk1_card").w_full().child(
        col()
            .w_full()
            .gap(10.0)
            .child(crate::view::micro(kit, "Profile Key (OMK1: Export / Import)"))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .child(el().grow(1.0).min_w(0.0).radius(6.0).fill(kit.c.layer_02).px(10.0).py(6.0).child(text(preview).font(MONO_META).color(kit.c.text_muted).truncate()))
                    .child(copy_btn),
            )
            .child(row().w_full().items_center().gap(10.0).child(import_input).child(import_btn)),
    )
}

pub fn reset_preferences_row(kit: &Kit) -> El {
    let reset_btn = crate::view::danger_button(kit, "Reset Preferences", "om/settings/reset_prefs", false, |st: &mut AppState| {
        st.mutate_settings(|x| *x = openmouse_core::AppSettings::default());
        st.push_toast(ToastSeverity::Ok, "Restored default preferences");
    });
    row()
        .key("om/settings/reset_row")
        .h(48.0)
        .w_full()
        .items_center()
        .justify_between()
        .px(2.0)
        .child(text("Reset all UI preferences to defaults").font(META).color(kit.c.text_muted))
        .child(reset_btn)
}
