//! USB Routing page (`USB-ROUTING-RUNE-SPEC.md`): header, Live Port Map
//! (CPU → xHCI controller → port Bézier wires + polling pulses under interactive
//! cards), Mouse Health recommendations, and the Quick Guide strip.

use crate::state::AppState;
use crate::theme::{META, MONO_META, TITLE};
use crate::view::usb_model::*;
use crate::view::{device_list_key, dot, micro, surface_card};
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, Switch};

fn header(s: &AppState, kit: &Kit) -> El {
    let copied = s.usb_copied_at > 0;
    let report = build_report(s);
    let copy_btn = Button::new(if copied { "Copied \u{2713}" } else { "Copy report" })
        .variant(ButtonVariant::Ghost)
        .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
            tx.copy(report.clone());
            st.usb_copied_at = st.sample_tick;
        })
        .build(kit)
        .key("usb/copy_report");
    row()
        .key("usb/header")
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("USB Routing").font(TITLE).color(kit.c.text_base)),
        )
        .child(text("Active ports").font(META).color(kit.c.text_muted))
        .child(
            Switch::new(s.usb_active_only)
                .label("Active ports")
                .hide_label()
                .on_toggle(|st: &mut AppState| st.usb_active_only = !st.usb_active_only)
                .build(kit)
                .key("usb/active_only"),
        )
        .child(
            el()
                .key(format!("usb/copy_wrap_{}", if copied { "done" } else { "idle" }))
                .transition(rune::Transition::blur_replace())
                .child(copy_btn),
        )
        .child(
            Button::new("?")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| st.usb_guide_open = !st.usb_guide_open)
                .build(kit)
                .key("usb/guide_btn"),
        )
        .child(
            Button::new("Rescan")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| st.rescan_usb())
                .build(kit)
                .key("usb/rescan"),
        )
}

fn legend(kit: &Kit) -> El {
    let item = |c: Color, label: &str| {
        row()
            .gap(6.0)
            .items_center()
            .child(dot(c))
            .child(text(label.to_string()).font(META).color(kit.c.text_muted))
    };
    row()
        .key("usb/legend")
        .gap(16.0)
        .items_center()
        .child(item(kit.c.success.fg, "CPU Direct"))
        .child(item(kit.c.bg_accent, "Chipset"))
        .child(item(kit.c.warning.fg, "Hub hop"))
}

fn health_card(s: &AppState, kit: &Kit, groups: &[CtrlGroup], best: Option<&str>) -> El {
    let mut inner = col().key("usb/health_inner").w_full().gap(0.0).child(col().pb(8.0).child(micro(kit, "Mouse Health & Recommendations")));
    let mut any = false;
    for g in groups {
        for p in group_ports(g) {
            let Some(dev) = &p.device else { continue };
            if !dev.is_mouse_like {
                continue;
            }
            any = true;
            let mut path = format!("{} \u{00B7} Root Port {}", g.label, p.port_no);
            if let Some(hz) = polling_for(s, dev) {
                path.push_str(&format!(" \u{00B7} {hz:.0} Hz"));
            }
            path.push_str(&format!(" \u{00B7} {} Mb/s", dev.speed_mbps));
            let rec = if g.cpu_direct {
                "Already on CPU Direct \u{2014} leave it here.".to_string()
            } else if let Some(b) = best {
                let (bg_label, bg_pci, bg_title) = groups
                    .iter()
                    .flat_map(|bg| group_ports(bg).into_iter().map(move |bp| (bg.clone(), bp)))
                    .find(|(_, bp)| bp.key == b)
                    .map(|(bg, bp)| (bg.label.clone(), bg.pci.clone(), bp.title.clone()))
                    .unwrap_or_default();
                format!("Move directly to {bg_title} ({bg_label}, {bg_pci}) to bypass the chipset uplink")
            } else {
                "Move to any free CPU-direct port if one exists.".to_string()
            };
            let dot_c = if g.cpu_direct { kit.c.success.fg } else { kit.c.warning.fg };
            let lbl = p.key.clone();
            let lbl2 = p.key.clone();
            inner = inner.child(
                row()
                    .key(format!("usb/health/{}", device_list_key(&p.key)))
                    .h(52.0)
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .px(8.0)
                    .radius(6.0)
                    .cursor(Cursor::Pointer)
                    .hover(kit.c.hover)
                    .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
                    .role("button")
                    .label(format!("{}: {path}. {rec}", dev.name))
                    .focusable(true)
                    .on_hover_change(move |st: &mut AppState, inside: bool, _tx: &mut rune::Tx| {
                        if inside {
                            st.usb_hover_mouse = Some(lbl.clone());
                        } else if st.usb_hover_mouse.as_deref() == Some(lbl.as_str()) {
                            st.usb_hover_mouse = None;
                        }
                    })
                    .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
                        st.usb_inspect = Some(lbl2.clone());
                    })
                    .child(dot(dot_c))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(dev.name.clone()).font(rune::TextStyle::new(13.0, 500.0).lh(16.0)).color(kit.c.text_base).truncate())
                            .child(text(path).font(MONO_META).color(kit.c.text_muted).truncate()),
                    )
                    .child(text(rec).font(META).color(kit.c.text_base).wrap().w(300.0)),
            );
        }
    }
    if !any {
        inner = inner.child(text("No mouse detected on USB.").font(META).color(kit.c.text_muted));
    }
    surface_card(kit).key("usb/health_card").child(inner)
}

pub fn view(s: &AppState, kit: &Kit) -> El {
    let groups = group_controllers(&s.usb_controllers);
    let best = best_open(&groups);
    let wire_shape = crate::view::usb_wires::build_wire_shape(s, kit, &groups, best.as_deref());

    let mut ctrls_col = col().key("usb/ctrls_col").w(218.0).h_full().justify_center().gap(12.0);
    for g in &groups {
        ctrls_col = ctrls_col.child(crate::view::usb_cards::ctrl_card(kit, g));
    }
    if groups.is_empty() {
        ctrls_col = ctrls_col.child(text("No controllers detected.").font(META).color(kit.c.text_muted));
    }

    let mut ports_inner = col().key("usb/ports_inner").w_full().gap(6.0);
    for g in &groups {
        ports_inner = ports_inner.child(
            text(format!("{} \u{00B7} {}", g.label, if g.pci.is_empty() { "PCI unknown".to_string() } else { g.pci.clone() }))
                .font(MONO_META)
                .color(kit.c.text_muted)
                .truncate()
                .pt(6.0),
        );
        for p in group_ports(g) {
            let is_best = best.as_deref() == Some(p.key.as_str());
            if s.usb_active_only && p.device.is_none() && !is_best {
                continue;
            }
            ports_inner = ports_inner.child(crate::view::usb_cards::port_card(s, kit, g, &p, is_best, best.as_deref()));
        }
    }
    let ports_scroll = col()
        .child(ports_inner)
        .key("usb/ports_scroll")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .scroll(crate::view::device::scroll_spec())
        .scroll_bar(kit)
        .clip_fade(0.0, 12.0, 0.0, 12.0);

    let map_area = el()
        .key("usb/map_area")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            rune::canvas_with(move |_size, _scale| wire_shape.clone())
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .inert()
                .on_layout(|st: &mut AppState, rect| {
                    st.usb_rects.insert("usb/wires".to_string(), rect);
                })
                .key("usb/wires"),
        )
        .child(
            row()
                .key("usb/map_row")
                .w_full()
                .h_full()
                .gap(40.0)
                .px(8.0)
                .child(col().key("usb/cpu_col").w(178.0).h_full().justify_center().child(crate::view::usb_cards::cpu_card(s, kit, &groups)))
                .child(ctrls_col)
                .child(ports_scroll),
        );

    let hero = surface_card(kit)
        .key("usb/map_card")
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("usb/map_card_inner")
                .w_full()
                .h_full()
                .min_h(0.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .child(text("Live Port Map").font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base))
                        .child(el().grow(1.0))
                        .child(legend(kit)),
                )
                .child(map_area),
        );

    let mut root = col()
        .key("usb_routing")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(header(s, kit));
    if let Some(pwr) = crate::view::usb_extras::power_saving_banner(s, kit) {
        root = root.child(pwr);
    }
    root = root.child(hero);
    if let Some(insp) = crate::view::usb_extras::inline_inspector_bar(s, kit, &groups) {
        root = root.child(insp);
    }
    if let Some(swap) = crate::view::usb_extras::swap_plan_card(kit, &groups) {
        root = root.child(swap);
    }
    root.child(health_card(s, kit, &groups, best.as_deref()))
}
