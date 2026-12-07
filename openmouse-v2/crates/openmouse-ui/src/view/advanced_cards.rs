use crate::state::AppState;
use crate::theme::{META, MICRO, MONO_META};
use openmouse_protocol::DeviceReadout;
use rune::{El, col, row, text};
use rune_kit::{Accordion, AccordionItem, Badge, BadgeVariant, Button, ButtonVariant, Callout, CalloutVariant, Kit, SegmentedControl, Slider, Switch};
use serde_json::json;

pub fn is_open(s: &AppState, id: &str) -> bool {
    s.settings.expand_advanced_editors || s.advanced.expanded_sections.contains(id)
}

fn toggle_sec(st: &mut AppState, id: &str) {
    if st.advanced.expanded_sections.contains(id) {
        st.advanced.expanded_sections.remove(id);
    } else {
        st.advanced.expanded_sections.insert(id.to_string());
    }
}

fn sw_row(
    kit: &Kit,
    key: &str,
    label: &str,
    checked: bool,
    on_toggle: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .w_full()
        .h(38.0)
        .items_center()
        .justify_between()
        .px(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(text(label.to_string()).font(META).color(kit.c.text_base))
        .child(
            Switch::new(checked)
                .flat()
                .label(label.to_string())
                .hide_label()
                .on_toggle(on_toggle)
                .build(kit)
                .key(key.to_string()),
        )
}

#[allow(clippy::too_many_arguments)]
fn sl_row(
    kit: &Kit,
    key: &str,
    label: &str,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    val_text: String,
    on_change: impl Fn(&mut AppState, f32, bool) + 'static,
) -> El {
    row()
        .w_full()
        .h(40.0)
        .items_center()
        .gap(12.0)
        .px(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(text(label.to_string()).font(META).color(kit.c.text_base).grow(1.0))
        .child(
            Slider::new(key.to_string(), value)
                .label(label.to_string())
                .hide_label()
                .range(range)
                .step(step)
                .width(180.0)
                .on_change(on_change)
                .build(kit),
        )
        .child(text(val_text).font(MONO_META).color(kit.c.text_muted).w(56.0))
}

pub fn view(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let dk = ro.key.as_str().to_string();
    let exp = s.settings.expand_advanced_editors;

    let strip = row()
        .key("om/adv/strip")
        .w_full()
        .items_center()
        .gap(12.0)
        .py(4.0)
        .child(Badge::new("RF Signal: 4/4").variant(BadgeVariant::Success).mono().build(kit).key("om/adv/rf"))
        .child(text(format!("Driver: {} \u{00B7} {}", ro.driver, ro.brand)).font(MICRO).color(kit.c.text_muted))
        .child(rune::el().grow(1.0))
        .child(
            Button::new(if exp { "Collapse All" } else { "Expand All" })
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.mutate_settings(|x| x.expand_advanced_editors = !x.expand_advanced_editors);
                })
                .build(kit)
                .key("om/adv/toggle_expand"),
        );

    let d1 = dk.clone();
    let d2 = dk.clone();
    let d3 = dk.clone();
    let s1 = AccordionItem::new("RF, Receiver & Power")
        .expanded(is_open(s, "rf"))
        .on_toggle(|st: &mut AppState| toggle_sec(st, "rf"))
        .child(
            col()
                .w_full()
                .py(6.0)
                .child(sw_row(kit, "om/adv/dongle_led", "Wireless receiver LED", s.advanced.dongle_led, move |st| {
                    st.advanced.dongle_led = !st.advanced.dongle_led;
                    let v = st.advanced.dongle_led;
                    st.send_write(&d1, "dongle_led", json!(v), false);
                }))
                .child(sl_row(kit, "om/adv/sleep", "Auto-sleep timeout", s.advanced.sleep_mins as f32, 1.0..=60.0, 1.0, format!("{} min", s.advanced.sleep_mins), move |st, v, fin| {
                    st.advanced.sleep_mins = v.round() as u32;
                    if fin { st.send_write(&d2, "sleep_timeout", json!(st.advanced.sleep_mins), false); }
                }))
                .child(sl_row(kit, "om/adv/deep_sleep", "Deep sleep delay", s.advanced.deep_sleep_mins as f32, 5.0..=60.0, 5.0, format!("{} min", s.advanced.deep_sleep_mins), move |st, v, fin| {
                    st.advanced.deep_sleep_mins = v.round() as u32;
                    if fin { st.send_write(&d3, "deep_sleep", json!(st.advanced.deep_sleep_mins), false); }
                })),
        );

    let d4 = dk.clone();
    let d5 = dk.clone();
    let d6 = dk.clone();
    let d7 = dk.clone();
    let d8 = dk.clone();
    let s2 = AccordionItem::new("Sensor Processing & Optics")
        .expanded(is_open(s, "sensor"))
        .on_toggle(|st: &mut AppState| toggle_sec(st, "sensor"))
        .child(
            col()
                .w_full()
                .py(6.0)
                .child(sw_row(kit, "om/adv/msync", "Motion Sync", s.advanced.motion_sync, move |st| {
                    st.advanced.motion_sync = !st.advanced.motion_sync;
                    let v = st.advanced.motion_sync;
                    st.send_write(&d4, "motion_sync", json!(v), false);
                }))
                .child(sw_row(kit, "om/adv/asnap", "Angle Snapping", s.advanced.angle_snap, move |st| {
                    st.advanced.angle_snap = !st.advanced.angle_snap;
                    let v = st.advanced.angle_snap;
                    st.send_write(&d5, "angle_snapping", json!(v), false);
                }))
                .child(sw_row(kit, "om/adv/ripple", "Ripple Control", s.advanced.ripple, move |st| {
                    st.advanced.ripple = !st.advanced.ripple;
                    let v = st.advanced.ripple;
                    st.send_write(&d6, "ripple_control", json!(v), false);
                }))
                .child(sw_row(kit, "om/adv/comp", "Competitive / Hyper Sensor Mode", s.advanced.competitive, move |st| {
                    st.advanced.competitive = !st.advanced.competitive;
                    let v = st.advanced.competitive;
                    st.send_write(&d7, "competitive_mode", json!(v), false);
                }))
                .child(sw_row(kit, "om/adv/lr", "Long-Range RF Boost", s.advanced.long_range, move |st| {
                    st.advanced.long_range = !st.advanced.long_range;
                    let v = st.advanced.long_range;
                    st.send_write(&d8, "long_range", json!(v), false);
                })),
        );

    let d9 = dk.clone();
    let d10 = dk.clone();
    let d11 = dk.clone();
    let d12 = dk.clone();
    let d13 = dk.clone();
    let s3 = AccordionItem::new("Switches, Debounce & Scroll")
        .expanded(is_open(s, "switches"))
        .on_toggle(|st: &mut AppState| toggle_sec(st, "switches"))
        .child(
            col()
                .w_full()
                .py(6.0)
                .child(sl_row(kit, "om/adv/debounce", "Click Debounce", s.advanced.debounce_ms as f32, 0.0..=20.0, 1.0, format!("{} ms", s.advanced.debounce_ms), move |st, v, fin| {
                    st.advanced.debounce_ms = v.round() as u8;
                    if fin { st.send_write(&d9, "debounce", json!(st.advanced.debounce_ms), false); }
                }))
                .child(sl_row(kit, "om/adv/multi", "Multiclick Filter (EGG)", s.advanced.multiclick_ms as f32, 0.0..=25.0, 1.0, format!("{} ms", s.advanced.multiclick_ms), move |st, v, fin| {
                    st.advanced.multiclick_ms = v.round() as u8;
                    if fin { st.send_write(&d10, "multiclick_filter", json!(st.advanced.multiclick_ms), false); }
                }))
                .child(
                    row()
                        .w_full()
                        .h(42.0)
                        .items_center()
                        .justify_between()
                        .px(10.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
                        .child(text("GX Switch SPDT Mode").font(META).color(kit.c.text_base))
                        .child(
                            SegmentedControl::new(&["Off", "GX Safe", "GX Speed"], Some(s.advanced.spdt_mode))
                                .fit()
                                .on_pick(move |st: &mut AppState, i: usize, _| {
                                    st.advanced.spdt_mode = i;
                                    st.send_write(&d11, "egg_spdt", json!(i), false);
                                })
                                .build(kit)
                                .key("om/adv/spdt")
                                .label("GX Switch SPDT Mode"),
                        ),
                )
                .child(sw_row(kit, "om/adv/lh", "Left-Handed Button Swap", s.advanced.left_handed, move |st| {
                    st.advanced.left_handed = !st.advanced.left_handed;
                    let v = st.advanced.left_handed;
                    st.send_write(&d12, "left_handed", json!(v), false);
                }))
                .child(sw_row(kit, "om/adv/rev_scroll", "Reverse Wheel Scroll Direction", s.advanced.reverse_scroll, move |st| {
                    st.advanced.reverse_scroll = !st.advanced.reverse_scroll;
                    let v = st.advanced.reverse_scroll;
                    st.send_write(&d13, "reverse_scroll", json!(v), false);
                })),
        );

    let d14 = dk.clone();
    let s4 = AccordionItem::new("Analog TMR & Brand Extensions (Finalmouse / ATK / Incott / Pulsar)")
        .expanded(is_open(s, "analog"))
        .on_toggle(|st: &mut AppState| toggle_sec(st, "analog"))
        .child(
            col()
                .w_full()
                .py(6.0)
                .child(sl_row(kit, "om/adv/tmr", "TMR Analog Click Actuation", s.advanced.tmr_actuation_mm, 0.01..=0.40, 0.01, format!("{:.2} mm", s.advanced.tmr_actuation_mm), move |st, v, fin| {
                    st.advanced.tmr_actuation_mm = v;
                    if fin { st.send_write(&d14, "tmr_actuation", json!(v), false); }
                }))
                .child(
                    row()
                        .w_full()
                        .h(38.0)
                        .items_center()
                        .gap(8.0)
                        .px(10.0)
                        .child(Badge::new("250 µs").variant(BadgeVariant::Success).mono().build(kit).key("om/adv/perfect_poll"))
                        .child(text("SLX Perfect Polling · ATK / Incott / Pulsar Extensions Ready").font(META).color(kit.c.text_muted)),
                ),
        );

    let d15 = dk.clone();
    let s5_content = if s.settings.show_experimental {
        let div = s.advanced.egg_divider.max(1);
        let hz = 8000u32 / u32::from(div);
        col()
            .w_full()
            .py(6.0)
            .child(sl_row(kit, "om/adv/egg_div", "Raw 8K Polling Divider (EGG)", f32::from(div), 1.0..=255.0, 1.0, format!("{hz} Hz"), move |st, v, fin| {
                st.advanced.egg_divider = (v.round() as u8).max(1);
                if fin { st.send_write(&d15, "egg_8k_divider", json!(st.advanced.egg_divider), false); }
            }))
    } else {
        col().w_full().px(10.0).py(8.0).child(
            Callout::new()
                .variant(CalloutVariant::Info)
                .title("Experimental controls hidden")
                .description("Enable 'Experimental controls' in Settings to unlock raw 8K polling dividers and unsigned register tuning.")
                .build(kit)
                .key("om/adv/exp_callout"),
        )
    };
    let s5 = AccordionItem::new("Experimental Controls")
        .expanded(is_open(s, "exp"))
        .on_toggle(|st: &mut AppState| toggle_sec(st, "exp"))
        .child(s5_content);

    let acc = Accordion::new().item(s1).item(s2).item(s3).item(s4).item(s5).build(kit).key("om/adv/accordion");
    col().key("om/adv_tab").w_full().gap(12.0).child(strip).child(acc)
}
