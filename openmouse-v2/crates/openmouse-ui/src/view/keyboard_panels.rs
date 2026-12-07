//! Doc 06 Keyboard Workspace Sub-Panels: Keymap/Layers, Hall-Effect/RT + LineChart,
//! Advanced Keys (DKS/SOCD/Mod-Tap/Toggle), and Per-Key RGB Painter + Key Tester.

use crate::state::AppState;
use crate::state_extras::ToastSeverity;
use crate::theme::{META, MONO_META};
use openmouse_protocol::DeviceReadout;
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ColorPicker, Hsv, Kit, LineChart, SegmentedControl, Slider, Switch, TextInput};
use serde_json::json;

pub fn keymap_panel(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let dk = ro.key.as_str().to_string();
    let d1 = dk.clone();
    let layer_seg = SegmentedControl::new(
        &["Layer 0 · Win", "Layer 1 · Win Fn", "Layer 2 · Mac", "Layer 3 · Mac Fn"],
        Some(s.keyboard.layer),
    )
    .fit()
    .on_pick(move |st: &mut AppState, idx: usize, _| {
        st.keyboard.layer = idx;
        st.send_write(&d1, "layer", json!(idx), false);
    })
    .build(kit)
    .key("om/kb/layer_seg")
    .label("Keyboard Layer");

    let keycodes = [
        "KC_A", "KC_S", "KC_D", "KC_W", "KC_ESC", "KC_LCTL", "KC_LSFT", "KC_LALT",
        "KC_MUTE", "KC_VOLU", "KC_VOLD", "MO(1)", "MO(2)", "TG(1)", "MACRO_0", "MACRO_1",
    ];
    let mut grid = col().w_full().gap(6.0);
    for (ci, chunk) in keycodes.chunks(4).enumerate() {
        let mut g_row = row().key(format!("om/kb/kcr_{ci}")).w_full().gap(6.0);
        for kc in chunk {
            let val = (*kc).to_string();
            let d = dk.clone();
            let btn = Button::new(*kc)
                .variant(ButtonVariant::Ghost)
                .on_press(move |st: &mut AppState| {
                    if let Some(&k) = st.keyboard.selected_keys.first() {
                        st.send_write(&d, &format!("keymap.{}.{k}", st.keyboard.layer), json!(val), false);
                        st.push_toast(ToastSeverity::Ok, format!("Mapped key #{k} -> {val}"));
                    } else {
                        st.push_toast(ToastSeverity::Warn, "Select a key on the KeyDeck first");
                    }
                })
                .build(kit)
                .key(format!("om/kb/kc_{kc}"))
                .label(format!("Assign keycode {kc}"));
            g_row = g_row.child(btn);
        }
        grid = grid.child(g_row);
    }

    let hex_in = TextInput::new(&s.keyboard.custom_hex)
        .label("Custom Hex Keycode")
        .placeholder("0x0000..0xFFFF")
        .width(Some(180.0))
        .on_edit(|st: &mut AppState| &mut st.keyboard.custom_hex)
        .build(kit)
        .key("om/kb/hex");

    let d2 = dk.clone();
    let hex_btn = Button::new("Assign Hex")
        .variant(ButtonVariant::Submit)
        .on_press(move |st: &mut AppState| {
            let v = st.keyboard.custom_hex.text.trim().to_string();
            if let Some(&k) = st.keyboard.selected_keys.first() {
                if !v.is_empty() {
                    st.send_write(&d2, &format!("keymap.{}.{k}", st.keyboard.layer), json!(v), false);
                }
            }
        })
        .build(kit)
        .key("om/kb/assign_hex_btn");

    let copy_btn = Button::new("Copy VIA .layout.json")
        .variant(ButtonVariant::Ghost)
        .on_press_tx(|st: &mut AppState, tx: &mut rune::Tx| {
            let payload = json!({
                "version": 2,
                "family": st.keyboard.family,
                "layer": st.keyboard.layer,
                "actuation_mm": st.keyboard.actuation_mm,
                "rt_enabled": st.keyboard.rt_enabled
            });
            tx.copy(serde_json::to_string_pretty(&payload).unwrap_or_default());
            st.push_toast(ToastSeverity::Ok, "Copied VIA layout JSON");
        })
        .build(kit)
        .key("om/kb/copy_btn");

    crate::view::surface_card(kit).key("om/kb/keymap_card").w_full().child(
        col().w_full().gap(10.0)
            .child(crate::view::micro(kit, "Keymap & QMK / VIA Assignment"))
            .child(layer_seg)
            .child(crate::view::hairline(kit).key("om/kb/km_hr1"))
            .child(grid)
            .child(crate::view::hairline(kit).key("om/kb/km_hr2"))
            .child(row().w_full().gap(8.0).items_center().child(hex_in).child(hex_btn).child(rune::el().grow(1.0)).child(copy_btn)),
    )
}

pub fn he_actuation_panel(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let dk = ro.key.as_str().to_string();
    let (d1, d2, d3, d4, d5, d6) = (dk.clone(), dk.clone(), dk.clone(), dk.clone(), dk.clone(), dk);

    let act = Slider::new("om/kb/act", s.keyboard.actuation_mm)
        .label("Actuation Depth mm").hide_label().range(0.1..=4.0).step(0.1).width(200.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.keyboard.actuation_mm = v;
            if fin { st.send_write(&d1, "actuation", json!(v), false); }
        }).build(kit);

    let rt = Switch::new(s.keyboard.rt_enabled)
        .flat().label("Rapid Trigger").hide_label()
        .on_toggle(move |st: &mut AppState| {
            st.keyboard.rt_enabled = !st.keyboard.rt_enabled;
            let v = st.keyboard.rt_enabled;
            st.send_write(&d2, "rapid_trigger", json!(v), false);
        }).build(kit).key("om/kb/rt_el");

    let press = Slider::new("om/kb/press", s.keyboard.rt_press_mm)
        .label("Rapid Trigger press sensitivity").hide_label().range(0.1..=2.0).step(0.05).width(160.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.keyboard.rt_press_mm = v;
            if fin { st.send_write(&d3, "rt_press_mm", json!(v), false); }
        }).build(kit);

    let release = Slider::new("om/kb/release", s.keyboard.rt_release_mm)
        .label("Rapid Trigger release sensitivity").hide_label().range(0.1..=2.0).step(0.05).width(160.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.keyboard.rt_release_mm = v;
            if fin { st.send_write(&d4, "rt_release_mm", json!(v), false); }
        }).build(kit);

    let dz_t = Slider::new("om/kb/dz_t", s.keyboard.deadzone_top)
        .label("Top Deadzone").hide_label().range(0.0..=1.0).step(0.05).width(160.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.keyboard.deadzone_top = v;
            if fin { st.send_write(&d5, "deadzone_top", json!(v), false); }
        }).build(kit);

    let dz_b = Slider::new("om/kb/dz_b", s.keyboard.deadzone_bot)
        .label("Bottom Deadzone").hide_label().range(0.0..=1.0).step(0.05).width(160.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.keyboard.deadzone_bot = v;
            if fin { st.send_write(&d6, "deadzone_bot", json!(v), false); }
        }).build(kit);

    let act_pct = ((s.keyboard.actuation_mm / 4.0) * 100.0).clamp(5.0, 98.0);
    let rt_pct = (act_pct - s.keyboard.rt_release_mm * 15.0).clamp(5.0, 95.0);
    let chart = LineChart::new("om/kb/he_curve")
        .label("Hall-Effect actuation response curve")
        .labels(["0.0mm", "Top DZ", "Actuate", "RT Reset", "4.0mm"])
        .series_colored("Response", vec![0.0, s.keyboard.deadzone_top * 25.0, act_pct, rt_pct, 100.0], kit.c.bg_accent)
        .range(0.0, 100.0)
        .height(124.0)
        .format(|v| format!("{v:.0}%"))
        .hovered(s.keyboard.travel_hovered)
        .on_hover(|st: &mut AppState, idx| st.keyboard.travel_hovered = idx)
        .build(kit);

    crate::view::surface_card(kit).key("om/kb/he_card").w_full().child(
        col().w_full().gap(10.0)
            .child(crate::view::micro(kit, "Hall-Effect Actuation & Rapid Trigger"))
            .child(row().w_full().items_center().justify_between().child(text(format!("Actuation Depth: {:.2} mm", s.keyboard.actuation_mm)).font(META).color(kit.c.text_base)).child(act))
            .child(row().w_full().items_center().justify_between().child(text("Rapid Trigger (Continuous Reset)").font(META).color(kit.c.text_base)).child(rt))
            .child(row().w_full().gap(16.0)
                .child(row().gap(8.0).items_center().child(text(format!("Press {:.2}mm", s.keyboard.rt_press_mm)).font(MONO_META).color(kit.c.text_muted)).child(press))
                .child(row().gap(8.0).items_center().child(text(format!("Release {:.2}mm", s.keyboard.rt_release_mm)).font(MONO_META).color(kit.c.text_muted)).child(release)))
            .child(row().w_full().gap(16.0)
                .child(row().gap(8.0).items_center().child(text(format!("Top DZ {:.2}mm", s.keyboard.deadzone_top)).font(MONO_META).color(kit.c.text_muted)).child(dz_t))
                .child(row().gap(8.0).items_center().child(text(format!("Bot DZ {:.2}mm", s.keyboard.deadzone_bot)).font(MONO_META).color(kit.c.text_muted)).child(dz_b)))
            .child(crate::view::hairline(kit))
            .child(chart),
    )
}

pub fn advanced_keys_panel(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let dk = ro.key.as_str().to_string();
    let mode_seg = SegmentedControl::new(
        &["DKS (4-Point)", "SOCD / Snap Tap", "Mod-Tap", "Toggle Key"],
        Some(s.keyboard.adv_mode),
    )
    .fit()
    .on_pick(|st: &mut AppState, idx: usize, _| st.keyboard.adv_mode = idx)
    .build(kit)
    .key("om/kb/adv_seg")
    .label("Advanced Key Mode");

    let desc = match s.keyboard.adv_mode {
        0 => "Dynamic Keystroke (DKS): bind up to 4 actions at 1.0mm↓, 3.2mm↓, 3.2mm↑, and 1.0mm↑.",
        1 => "SOCD / Snap Tap: Last-Input Priority between counter-strafe pairs (A ↔ D, W ↔ S).",
        2 => "Mod-Tap: short tap emits primary key, hold (>180ms) activates modifier layer.",
        _ => "Toggle Key: single press latches key state active until pressed again.",
    };
    let apply_btn = Button::new("Apply Advanced Key")
        .variant(ButtonVariant::Submit)
        .on_press(move |st: &mut AppState| {
            st.send_write(&dk, "advanced_key", json!({ "mode": st.keyboard.adv_mode, "keys": st.keyboard.selected_keys }), false);
            st.push_toast(ToastSeverity::Ok, "Staged advanced Hall-Effect key binding");
        })
        .build(kit)
        .key("om/kb/apply_adv_btn");

    crate::view::surface_card(kit).key("om/kb/adv_card").w_full().child(
        col().w_full().gap(10.0)
            .child(crate::view::micro(kit, "Advanced Keys (DKS / SOCD / Mod-Tap / Toggle)"))
            .child(mode_seg)
            .child(text(desc).font(META).color(kit.c.text_muted))
            .child(row().w_full().justify_end().child(apply_btn)),
    )
}

pub fn rgb_and_tester_panel(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let dk = ro.key.as_str().to_string();
    let (d1, d2, d3) = (dk.clone(), dk.clone(), dk);
    let swatches: Vec<Hsv> = ["#f97316", "#10b981", "#38bdf8", "#8b5cf6", "#ef4444", "#ffffff"]
        .iter().filter_map(|h| Hsv::from_hex(h)).collect();
    let picker = ColorPicker::new(s.keyboard.rgb_color)
        .label("Per-Key RGB Color").size(200.0, 110.0).swatches(swatches)
        .on_change(|st: &mut AppState, hsv, _| { st.keyboard.rgb_color = hsv; st.keyboard.rgb_hex = rune::TextEdit::new(hsv.hex()); })
        .on_commit(|st: &mut AppState, hsv, _| { st.keyboard.rgb_color = hsv; st.keyboard.rgb_hex = rune::TextEdit::new(hsv.hex()); })
        .hex_field(&s.keyboard.rgb_hex, |st: &mut AppState| &mut st.keyboard.rgb_hex)
        .build(kit);

    let paint = Button::new("Paint Selected")
        .variant(ButtonVariant::Submit)
        .on_press(move |st: &mut AppState| {
            let hex = st.keyboard.rgb_color.hex();
            for &k in &st.keyboard.selected_keys { st.keyboard.key_colors.insert(k, hex.clone()); }
            st.send_write(&d1, "key_colors", json!(st.keyboard.key_colors), false);
        }).build(kit).key("om/kb/paint_btn");

    let grad = Button::new("Gradient")
        .variant(ButtonVariant::Ghost)
        .on_press(move |st: &mut AppState| {
            let palette = ["#38bdf8", "#8b5cf6", "#ec4899", "#f97316", "#10b981"];
            for i in 0..61 { st.keyboard.key_colors.insert(i, palette[i % palette.len()].into()); }
            st.send_write(&d2, "key_gradient", json!(true), false);
        }).build(kit).key("om/kb/grad_btn");

    let clear = crate::view::danger_button(kit, "Clear RGB", "om/kb/clear_btn", s.keyboard.key_colors.is_empty(), move |st: &mut AppState| {
        st.keyboard.key_colors.clear();
        st.send_write(&d3, "clear_colors", json!(true), false);
    });

    let mut log = col().w_full().gap(3.0).child(crate::view::micro(kit, "Key Tester Live Log"));
    if s.keyboard.key_tester_log.is_empty() {
        log = log.child(text("Click any keycap on the KeyDeck above to test actuation & log events.").font(META).color(kit.c.text_muted));
    } else {
        for (i, m) in s.keyboard.key_tester_log.iter().rev().take(10).enumerate() {
            log = log.child(text(format!("[{:02}] {m}", i + 1)).font(MONO_META).color(kit.c.text_base).key(format!("om/kb/log_{i}")));
        }
    }
    let clear_log = Button::new("Clear Log").variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.keyboard.key_tester_log.clear())
        .build(kit).key("om/kb/clear_log_btn");

    crate::view::surface_card(kit).key("om/kb/rgb_card").w_full().child(
        row().w_full().gap(16.0)
            .child(col().gap(8.0).child(crate::view::micro(kit, "Per-Key RGB Painter")).child(picker).child(row().gap(6.0).child(paint).child(grad).child(clear)))
            .child(col().grow(1.0).min_w(0.0).gap(8.0).child(log).child(row().justify_end().child(clear_log))),
    )
}
