use crate::state::AppState;
use crate::theme::{META, MICRO};
use openmouse_protocol::DeviceReadout;
use rune::{Color, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl};

/// Keyboard Workspaces Main View & Interactive KeyDeck Matrix supporting all 11 verified families:
/// ("wooting", "keychron", "via", "arbiter", "glorious", "steelseries", "razer", "kochi", "logitech", "mchose", "wuque").
pub fn view(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let fam = s.keyboard.family.to_lowercase();
    let family_name = match fam.as_str() {
        "wooting" => "Wooting",
        "keychron" => "Keychron HE",
        "via" => "VIA / QMK",
        "arbiter" => "Arbiter",
        "glorious" => "Glorious",
        "steelseries" => "SteelSeries",
        "razer" => "Razer",
        "kochi" => "Kochi",
        "logitech" => "Logitech G915 X",
        "mchose" => "MCHOSE",
        "wuque" => "Wuque",
        _ => "VIA / QMK",
    };

    let families = [
        ("via", "VIA"),
        ("wooting", "Wooting"),
        ("keychron", "Keychron HE"),
        ("mchose", "MCHOSE"),
        ("wuque", "Wuque"),
        ("logitech", "Logitech"),
        ("razer", "Razer"),
        ("steelseries", "SteelSeries"),
        ("arbiter", "Arbiter"),
        ("glorious", "Glorious"),
        ("kochi", "Kochi"),
    ];

    let mut fam_pill_row = row().w_full().wrap().items_center().gap(6.0);
    for (id, label) in families.iter() {
        let is_sel = fam == *id;
        let id_owned = (*id).to_string();
        let bg_c = if is_sel { kit.c.bg_accent } else { kit.c.layer_02 };
        let fg_c = if is_sel { kit.c.submit_fg } else { kit.c.text_base };
        let el_btn = el()
            .h(24.0)
            .px(8.0)
            .radius(4.0)
            .fill(bg_c)
            .items_center()
            .justify_center()
            .child(text((*label).to_string()).font(MICRO).color(fg_c))
            .role("button")
            .label(format!("Select family {label}"))
            .focusable(true)
            .key(format!("om/kb/pill_{id}"))
            .on_press(move |st: &mut AppState| {
                st.keyboard.family = id_owned.clone();
            });
        fam_pill_row = fam_pill_row.child(el_btn);
    }

    let header_card = el()
        .radius(8.0)
        .fill(kit.c.layer_01)
        .border(1.0, kit.c.border_weak)
        .px(16.0)
        .py(12.0)
        .child(
            col().w_full().gap(10.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .items_center()
                                .gap(10.0)
                                .child(text(family_name.to_string()).font(rune::TextStyle::new(15.0, 600.0).lh(18.0)).color(kit.c.text_base))
                                .child(
                                    el()
                                        .h(20.0)
                                        .px(6.0)
                                        .radius(3.0)
                                        .fill(kit.c.bg_accent.alpha(0.16))
                                        .items_center()
                                        .justify_center()
                                        .child(text("ACTIVE FAMILY").font(MICRO).color(kit.c.bg_accent)),
                                ),
                        )
                        .child(
                            text(format!(
                                "{} \u{00B7} Polling {} Hz \u{00B7} Hall-Effect Ready",
                                ro.driver,
                                ro.value("polling_rate").and_then(|v| v.as_u64()).unwrap_or(1000)
                            ))
                            .font(META)
                            .color(kit.c.text_muted),
                        ),
                )
                .child(fam_pill_row),
        );

    let subtabs = [
        "Keymap & Layers",
        "Hall-Effect & RT",
        "DKS & SOCD",
        "Per-Key RGB & Tester",
    ];

    let sub_control = SegmentedControl::new(&subtabs, Some(s.keyboard.subtab))
        .fit()
        .on_pick(|st: &mut AppState, idx: usize, _| {
            st.keyboard.subtab = idx;
        })
        .build(kit)
        .key("om/kb/subtabs")
        .label("Keyboard Workspace Subtabs");

    // Interactive KeyDeck Matrix (61 keys ANSI 60%)
    let row1_keys = [
        ("Esc", 0), ("1", 1), ("2", 2), ("3", 3), ("4", 4), ("5", 5),
        ("6", 6), ("7", 7), ("8", 8), ("9", 9), ("0", 10), ("-", 11), ("=", 12), ("Bksp", 13)
    ];
    let row2_keys = [
        ("Tab", 14), ("Q", 15), ("W", 16), ("E", 17), ("R", 18), ("T", 19),
        ("Y", 20), ("U", 21), ("I", 22), ("O", 23), ("P", 24), ("[", 25), ("]", 26), ("\\", 27)
    ];
    let row3_keys = [
        ("Caps", 28), ("A", 29), ("S", 30), ("D", 31), ("F", 32), ("G", 33),
        ("H", 34), ("J", 35), ("K", 36), ("L", 37), (";", 38), ("'", 39), ("Enter", 40)
    ];
    let row4_keys = [
        ("Shift", 41), ("Z", 42), ("X", 43), ("C", 44), ("V", 45), ("B", 46),
        ("N", 47), ("M", 48), (",", 49), (".", 50), ("/", 51), ("RShift", 52)
    ];
    let row5_keys = [
        ("Ctrl", 53), ("Win", 54), ("Alt", 55), ("Space", 56), ("Alt2", 57), ("Fn", 58), ("Menu", 59), ("Ctrl2", 60)
    ];

    let render_key_row = |keys: &[(&str, usize)], s: &AppState, kit: &Kit| {
        let mut r = row().gap(4.0).items_center();
        for (legend, idx) in keys {
            let is_sel = s.keyboard.selected_keys.contains(idx);
            let painted = s.keyboard.key_colors.get(idx).map(|h| crate::theme::hex_color(h));
            let bg = if is_sel { kit.c.bg_accent } else { painted.unwrap_or(kit.c.layer_02) };
            let fg = if is_sel { kit.c.submit_fg } else if painted.is_some() { Color::WHITE } else { kit.c.text_base };
            let idx_val = *idx;
            let legend_str = legend.to_string();
            let legend_log = legend.to_string();

            let key_el = el()
                .h(34.0)
                .px(6.0)
                .radius(4.0)
                .fill(bg)
                .border(1.0, if is_sel { kit.c.bg_accent } else { kit.c.border_weak })
                .items_center()
                .justify_center()
                .child(text(legend_str).font(rune::TextStyle::new(11.0, 500.0).lh(14.0)).color(fg))
                .role("button")
                .label(format!("Key {legend}"))
                .focusable(true)
                .key(format!("om/kb/key_{idx_val}"))
                .on_press(move |st: &mut AppState| {
                    if let Some(pos) = st.keyboard.selected_keys.iter().position(|&x| x == idx_val) {
                        st.keyboard.selected_keys.remove(pos);
                    } else {
                        st.keyboard.selected_keys.push(idx_val);
                    }
                    st.keyboard.key_tester_log.push(format!("Pressed {legend_log}"));
                    if st.keyboard.key_tester_log.len() > 12 {
                        st.keyboard.key_tester_log.remove(0);
                    }
                });
            r = r.child(key_el);
        }
        r
    };

    let deck_card = el()
        .radius(8.0)
        .fill(kit.c.layer_01)
        .border(1.0, kit.c.border_weak)
        .px(16.0)
        .py(14.0)
        .child(
            col().w_full().gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(text("Interactive KeyDeck Matrix (61 Keys ANSI)").font(META).color(kit.c.text_base))
                        .child(
                            row()
                                .gap(8.0)
                                .child(
                                    Button::new("Select WASD")
                                        .variant(ButtonVariant::Ghost)
                                        .on_press(|st: &mut AppState| {
                                            st.keyboard.selected_keys = vec![16, 29, 30, 31];
                                        })
                                        .build(kit)
                                        .key("om/kb/sel_wasd")
                                        .label("Select WASD keys"),
                                )
                                .child(
                                    Button::new("Select All")
                                        .variant(ButtonVariant::Ghost)
                                        .on_press(|st: &mut AppState| {
                                            st.keyboard.selected_keys = (0..61).collect();
                                        })
                                        .build(kit)
                                        .key("om/kb/sel_all")
                                        .label("Select all keys"),
                                )
                                .child(
                                    Button::new("Clear")
                                        .variant(ButtonVariant::Ghost)
                                        .on_press(|st: &mut AppState| {
                                            st.keyboard.selected_keys.clear();
                                        })
                                        .build(kit)
                                        .key("om/kb/sel_clear")
                                        .label("Clear key selection"),
                                ),
                        ),
                )
                .child(
                    col()
                        .gap(4.0)
                        .child(render_key_row(&row1_keys, s, kit))
                        .child(render_key_row(&row2_keys, s, kit))
                        .child(render_key_row(&row3_keys, s, kit))
                        .child(render_key_row(&row4_keys, s, kit))
                        .child(render_key_row(&row5_keys, s, kit)),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(text(format!("Selected: {} keys", s.keyboard.selected_keys.len())).font(MICRO).color(kit.c.text_muted))
                        .child(text(format!("Actuation Depth: {:.2} mm", s.keyboard.actuation_mm)).font(MICRO).color(kit.c.bg_accent)),
                ),
        );

    // Active sub-panel selection
    let panel_content = match s.keyboard.subtab {
        0 => crate::view::keyboard_panels::keymap_panel(s, kit, ro),
        1 => crate::view::keyboard_panels::he_actuation_panel(s, kit, ro),
        2 => crate::view::keyboard_panels::advanced_keys_panel(s, kit, ro),
        _ => crate::view::keyboard_panels::rgb_and_tester_panel(s, kit, ro),
    };

    col()
        .px(24.0)
        .py(20.0)
        .gap(16.0)
        .w_full()
        .child(header_card)
        .child(sub_control)
        .child(deck_card)
        .child(panel_content)
}
