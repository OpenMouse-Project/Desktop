use crate::state::AppState;
use crate::state_extras::{MacroLoopMode, MacroStep, MacroStepKind};
use crate::theme::{META, MONO_META};
use openmouse_protocol::DeviceReadout;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ColorPicker, Hsv, Kit, SegmentedControl, Slider};
use serde_json::json;

pub fn macros_view(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let slots = &s.macro_editor.slots;
    let sel = s.macro_editor.selected_slot.min(slots.len().saturating_sub(1));
    let cur = &slots[sel];
    let mut slot_bar = row().key("om/macros/slots").gap(6.0).items_center();
    for (i, slot) in slots.iter().enumerate() {
        let is_sel = i == sel;
        let pill = el()
            .px(10.0)
            .py(6.0)
            .radius(6.0)
            .fill(if is_sel { kit.c.bg_accent.alpha(0.16) } else { kit.c.layer_02 })
            .border(1.0, if is_sel { kit.c.bg_accent } else { kit.c.border_weak })
            .role("button")
            .label(format!("Macro Slot {}: {}", i + 1, slot.name))
            .focusable(true)
            .key(format!("om/macros/slot_{i}"))
            .child(
                text(format!("Slot {} \u{00B7} {}", i + 1, slot.name))
                    .font(rune::TextStyle::new(12.0, if is_sel { 600.0 } else { 400.0 }).lh(16.0))
                    .color(if is_sel { kit.c.bg_accent } else { kit.c.text_base }),
            )
            .on_press(move |st: &mut AppState| {
                st.macro_editor.selected_slot = i;
            });
        slot_bar = slot_bar.child(pill);
    }

    let rec_btn = if !s.macro_editor.recording {
        Button::new("Record")
            .variant(ButtonVariant::Submit)
            .on_press(|st: &mut AppState| st.macro_editor.recording = true)
            .build(kit)
            .key("om/macros/rec")
    } else {
        crate::view::danger_button(kit, "Stop Recording", "om/macros/rec", false, |st: &mut AppState| {
            st.macro_editor.recording = false;
        })
    };
    let add_key = Button::new("+ Key Step")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
            st.macro_editor.slots[idx].steps.push(MacroStep {
                kind: MacroStepKind::KeyDown,
                label: "Key Press".into(),
                delay_ms: 25,
            });
        })
        .build(kit)
        .key("om/macros/add_key");
    let add_del = Button::new("+ Delay 25ms")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
            st.macro_editor.slots[idx].steps.push(MacroStep {
                kind: MacroStepKind::Delay,
                label: "Wait 25ms".into(),
                delay_ms: 25,
            });
        })
        .build(kit)
        .key("om/macros/add_delay");
    let add_mouse = Button::new("+ Mouse Click")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
            st.macro_editor.slots[idx].steps.push(MacroStep {
                kind: MacroStepKind::MouseClick,
                label: "Left Click".into(),
                delay_ms: 15,
            });
        })
        .build(kit)
        .key("om/macros/add_mouse");
    let clear = crate::view::danger_button(kit, "Clear Slot", "om/macros/clear", cur.steps.is_empty(), |st: &mut AppState| {
        let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
        st.macro_editor.slots[idx].steps.clear();
    });
    let macro_supported = ro.control("macro_slot").is_some();
    let write = Button::new("Write to Device")
        .variant(ButtonVariant::Submit)
        .disabled(!macro_supported)
        .on_press(|st: &mut AppState| {
            let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
            let name = st.macro_editor.slots[idx].name.clone();
            let count = st.macro_editor.slots[idx].steps.len();
            if let Some(dk) = st.selected_key.clone() {
                st.send_write(&dk, "macro_slot", json!({ "slot": idx, "name": name, "steps": count }), false);
            }
        })
        .build(kit)
        .key("om/macros/write");

    let loop_idx = match cur.loop_mode {
        MacroLoopMode::Once => 0,
        MacroLoopMode::Repeat(_) => 1,
        MacroLoopMode::WhileHeld => 2,
        MacroLoopMode::Toggle => 3,
    };
    let loop_ctrl = SegmentedControl::new(&["Once", "Repeat 3x", "While Held", "Toggle"], Some(loop_idx))
        .fit()
        .on_pick(|st: &mut AppState, i: usize, _| {
            let idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
            st.macro_editor.slots[idx].loop_mode = match i {
                1 => MacroLoopMode::Repeat(3),
                2 => MacroLoopMode::WhileHeld,
                3 => MacroLoopMode::Toggle,
                _ => MacroLoopMode::Once,
            };
        })
        .build(kit)
        .key("om/macros/loop_mode")
        .label("Macro loop mode");

    let mut steps_col = col().key("om/macros/steps").gap(4.0).w_full();
    if cur.steps.is_empty() {
        steps_col = steps_col.child(text("No steps recorded yet. Click '+ Key Step' or 'Record'.").font(META).color(kit.c.text_muted));
    } else {
        for (idx, step) in cur.steps.iter().enumerate() {
            let kind_str = match step.kind {
                MacroStepKind::KeyDown => "KeyDn",
                MacroStepKind::KeyUp => "KeyUp",
                MacroStepKind::MouseClick => "Click",
                MacroStepKind::Delay => "Delay",
            };
            let up = Button::new("\u{2191}").variant(ButtonVariant::Ghost).on_press(move |st: &mut AppState| {
                let s_idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
                if idx > 0 && idx < st.macro_editor.slots[s_idx].steps.len() {
                    st.macro_editor.slots[s_idx].steps.swap(idx, idx - 1);
                }
            }).build(kit).key(format!("om/macros/up_{idx}")).label(format!("Move step {} up", idx + 1));
            let del = Button::new("\u{00D7}").variant(ButtonVariant::Ghost).on_press(move |st: &mut AppState| {
                let s_idx = st.macro_editor.selected_slot.min(st.macro_editor.slots.len().saturating_sub(1));
                if idx < st.macro_editor.slots[s_idx].steps.len() {
                    st.macro_editor.slots[s_idx].steps.remove(idx);
                }
            }).build(kit).key(format!("om/macros/del_{idx}")).label(format!("Delete step {}", idx + 1));
            steps_col = steps_col.child(
                row().w_full().items_center().gap(8.0).px(10.0).py(6.0).radius(6.0).fill(kit.c.layer_01).border(1.0, kit.c.border_weak)
                    .child(text(format!("#{:02}", idx + 1)).font(MONO_META).color(kit.c.text_muted))
                    .child(crate::view::widgets::badge_pill(kit, kind_str, rune_kit::BadgeVariant::Accent, true, &format!("om/macros/kind_{idx}")))
                    .child(text(step.label.clone()).font(META).color(kit.c.text_base).grow(1.0))
                    .child(text(format!("{} ms", step.delay_ms)).font(MONO_META).color(kit.c.text_muted))
                    .child(up)
                    .child(del),
            );
        }
    }
    let cap_bar = crate::view::widgets::progress_bar(kit, Some((cur.steps.len() as f32 / 32.0).min(1.0)), "Onboard capacity", "om/macros/cap");
    col().key("om/macros_tab").w_full().gap(12.0)
        .child(slot_bar)
        .child(row().gap(8.0).items_center().child(rec_btn).child(add_key).child(add_del).child(add_mouse).child(clear).child(el().grow(1.0)).child(write))
        .child(row().gap(10.0).items_center().child(text("Playback:").font(META).color(kit.c.text_muted)).child(loop_ctrl))
        .child(crate::view::hairline(kit))
        .child(steps_col)
        .child(cap_bar)
}

pub fn lighting_view(s: &AppState, kit: &Kit, layer: &mut Vec<El>, ro: &DeviceReadout) -> El {
    // Devices with only simple LED controls (e.g. Razer's single `led` toggle)
    // get the generic spec renderer; the full editor below only sends IDs the
    // driver actually exposed.
    let has_editor_controls = ["led_effect", "led_brightness", "led_speed", "led_idle_dim", "led_color"]
        .iter()
        .any(|id| ro.control(id).is_some());
    if !has_editor_controls {
        let mut list = col().key("om/lighting_tab").w_full().gap(12.0);
        for spec in ro.controls.iter().filter(|c| c.id == "led" || c.id.starts_with("led_")) {
            list = list.child(crate::view::control::render_control(s, kit, layer, ro, spec));
        }
        return list;
    }
    let send_effect = ro.control("led_effect").is_some();
    let send_brightness = ro.control("led_brightness").is_some();
    let send_speed = ro.control("led_speed").is_some();
    let send_idle_dim = ro.control("led_idle_dim").is_some();
    let send_color = ro.control("led_color").is_some();
    let zone_ctrl = SegmentedControl::new(&["Logo", "Scroll Wheel", "Underglow", "DPI LED"], Some(s.lighting_editor.zone))
        .fit().on_pick(|st: &mut AppState, i: usize, _| st.lighting_editor.zone = i)
        .build(kit).key("om/light/zone").label("Lighting zone");
    let effect_ctrl = SegmentedControl::new(&["Static", "Breathing", "Cycle", "Wave", "Reactive", "Off"], Some(s.lighting_editor.effect))
        .fit().on_pick(move |st: &mut AppState, i: usize, _| {
            st.lighting_editor.effect = i;
            if send_effect { if let Some(dk) = st.selected_key.clone() { st.send_write(&dk, "led_effect", json!(i), false); } }
        }).build(kit).key("om/light/effect").label("Lighting effect");
    let brightness = Slider::new("om/light/bright", f32::from(s.lighting_editor.brightness))
        .label("Brightness").hide_label().range(0.0..=100.0).step(1.0).width(220.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.lighting_editor.brightness = v.round() as u8;
            if fin && send_brightness { if let Some(dk) = st.selected_key.clone() { st.send_write(&dk, "led_brightness", json!(st.lighting_editor.brightness), false); } }
        }).build(kit);
    let speed = Slider::new("om/light/speed", f32::from(s.lighting_editor.speed))
        .label("Effect speed").hide_label().range(0.0..=100.0).step(1.0).width(220.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.lighting_editor.speed = v.round() as u8;
            if fin && send_speed { if let Some(dk) = st.selected_key.clone() { st.send_write(&dk, "led_speed", json!(st.lighting_editor.speed), false); } }
        }).build(kit);
    let idle_dim = Slider::new("om/light/dim", f32::from(s.lighting_editor.idle_dim_mins))
        .label("Idle dim timeout").hide_label().range(0.0..=30.0).step(1.0).width(220.0)
        .on_change(move |st: &mut AppState, v: f32, fin| {
            st.lighting_editor.idle_dim_mins = v.round() as u8;
            if fin && send_idle_dim { if let Some(dk) = st.selected_key.clone() { st.send_write(&dk, "led_idle_dim", json!(st.lighting_editor.idle_dim_mins), false); } }
        }).build(kit);

    let swatches: Vec<Hsv> = ["#f97316", "#10b981", "#38bdf8", "#8b5cf6", "#ffffff", "#000000"]
        .iter().filter_map(|h| Hsv::from_hex(h)).collect();
    let picker = ColorPicker::new(s.lighting_editor.color)
        .label("Lighting RGB color").size(220.0, 128.0).swatches(swatches)
        .on_change(|st: &mut AppState, hsv, _| {
            st.lighting_editor.color = hsv;
            st.lighting_editor.color_hex = rune::TextEdit::new(hsv.hex());
        })
        .on_commit(move |st: &mut AppState, hsv, _| {
            st.lighting_editor.color = hsv;
            st.lighting_editor.color_hex = rune::TextEdit::new(hsv.hex());
            if send_color { if let Some(dk) = st.selected_key.clone() { st.send_write(&dk, "led_color", json!(hsv.hex()), false); } }
        })
        .hex_field(&s.lighting_editor.color_hex, |st: &mut AppState| &mut st.lighting_editor.color_hex)
        .build(kit);

    let left = crate::view::surface_card(kit).key("om/light/left").grow(1.0).min_w(0.0).child(
        col().w_full().gap(10.0)
            .child(crate::view::micro(kit, "Zone")).child(zone_ctrl)
            .child(crate::view::micro(kit, "Effect")).child(effect_ctrl)
            .child(row().items_center().justify_between().child(text(format!("Brightness ({}%)", s.lighting_editor.brightness)).font(META).color(kit.c.text_base)).child(brightness))
            .child(row().items_center().justify_between().child(text(format!("Speed ({}%)", s.lighting_editor.speed)).font(META).color(kit.c.text_base)).child(speed))
            .child(row().items_center().justify_between().child(text(format!("Idle Dim ({} min)", s.lighting_editor.idle_dim_mins)).font(META).color(kit.c.text_base)).child(idle_dim)),
    );
    let right = crate::view::surface_card(kit).key("om/light/right").child(
        col().gap(10.0).items_center()
            .child(crate::view::micro(kit, "RGB Color Picker"))
            .child(picker)
            .child(row().gap(8.0).items_center()
                .child(el().size(24.0, 24.0).radius(12.0).fill(s.lighting_editor.color.to_color()).border(1.0, kit.c.border_strong))
                .child(text(s.lighting_editor.color.hex()).font(MONO_META).color(kit.c.text_base))),
    );
    row().key("om/lighting_tab").w_full().gap(14.0).child(left).child(right)
}
