//! USB Routing card widgets (CPU / controller / port cards). Split from
//! `usb_routing.rs` for the 400-line guardrail; behavior unchanged.

use crate::state::AppState;
use crate::theme::{META, MONO_META};
use crate::view::usb_model::*;
use crate::view::{dot, micro};
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

pub fn pill_el(kit: &Kit, label: &str, kind: PortPill) -> El {
    let c = pill_color(kit, kind);
    // Pill ink darkened on light so tinted fills still clear 4.5:1.
    let ink = if kit.dark { c } else { crate::theme::shade(c, -0.16) };
    el()
        .radius(4.0)
        .fill(c.alpha(0.16))
        .border(1.0, c.alpha(0.45))
        .px(6.0)
        .py(2.0)
        .child(text(label.to_string()).font(rune::TextStyle::new(10.0, 600.0).lh(13.0)).color(ink))
}

pub fn cpu_card(s: &AppState, kit: &Kit, groups: &[CtrlGroup]) -> El {
    let ports: u32 = groups.iter().map(|g| g.port_count()).sum();
    el()
        .key("usb/cpu")
        .on_layout(|st: &mut AppState, rect| {
            st.usb_rects.insert("usb/cpu".to_string(), rect);
        })
        .role("group")
        .label(format!("CPU {}", s.usb_cpu_name))
        .w(178.0)
        .radius(8.0)
        .fill(kit.c.layer_02)
        .border(1.0, kit.c.border_weak)
        .px(12.0)
        .py(12.0)
        .radial_gradient(
            [0.5, 0.5],
            [90.0, 90.0],
            [(0.0, kit.c.bg_accent.alpha(0.14)), (1.0, Color::TRANSPARENT)],
        )
        .child(
            col()
                .key("usb/cpu_inner")
                .w_full()
                .gap(4.0)
                .child(micro(kit, "CPU"))
                .child(text(s.usb_cpu_name.clone()).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).wrap())
                .child(
                    text(format!("{} controllers \u{00B7} {ports} ports", groups.len()))
                        .font(MONO_META)
                        .color(kit.c.text_muted),
                ),
        )
}

pub fn ctrl_card(kit: &Kit, g: &CtrlGroup) -> El {
    let dot_color = if g.cpu_direct {
        kit.c.success.fg
    } else if g.has_nested_hub() {
        kit.c.warning.fg
    } else {
        kit.c.bg_accent
    };
    let mut inner = col()
        .key(format!("usb/ctrl-{}_inner", g.key))
        .w_full()
        .gap(3.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(dot(dot_color))
                .child(text(g.label.clone()).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base)),
        )
        .child(
            text(if g.pci.is_empty() { format!("bus {}", g.buses.first().map(|b| b.bus).unwrap_or(0)) } else { g.pci.clone() })
                .font(MONO_META)
                .color(kit.c.text_muted),
        )
        .child(
            text(if g.active_count() == 0 {
                format!("0 active \u{00B7} {} ports", g.port_count())
            } else {
                format!("{} active \u{00B7} {} ports \u{00B7} {} mA \u{00B7} max {} Mb/s", g.active_count(), g.port_count(), g.power_ma(), g.max_speed())
            })
                .font(META)
                .wrap()
                .color(kit.c.text_muted),
        );
    if g.contention() {
        inner = inner.child(text("Contention").font(META).color(kit.c.warning.fg));
    }
    let ctrl_key = format!("usb/ctrl-{}", g.key);
    el()
        .key(ctrl_key.clone())
        .on_layout(move |st: &mut AppState, rect| {
            st.usb_rects.insert(ctrl_key.clone(), rect);
        })
        .role("group")
        .label(format!("{} {}", g.label, g.pci))
        .w(218.0)
        .radius(8.0)
        .fill(kit.c.layer_02)
        .border(1.0, kit.c.border_weak)
        .px(12.0)
        .py(12.0)
        .child(inner)
}

pub fn port_card(
    s: &AppState,
    kit: &Kit,
    g: &CtrlGroup,
    p: &PortCard,
    is_best: bool,
    best_key: Option<&str>,
) -> El {
    let (pill_label, pill) = port_pill(p.device.as_ref(), g.cpu_direct, is_best);
    let hovered = s.usb_hover_mouse.as_deref() == Some(p.key.as_str());
    let targeted = s.usb_hover_mouse.is_some() && best_key == Some(p.key.as_str());
    let (fill, border_c, bw) = if hovered {
        (kit.c.warning.fg.alpha(0.16), kit.c.warning.fg, 1.5)
    } else if targeted {
        (kit.c.success.fg.alpha(0.16), kit.c.success.fg, 1.5)
    } else {
        (kit.c.layer_02, kit.c.border_weak, 1.0)
    };
    let (name, sub) = match &p.device {
        Some(d) => {
            let poll = polling_for(s, d).map(|hz| format!(" \u{00B7} {hz:.0} Hz")).unwrap_or_default();
            let power = if d.max_power_ma == 0 { String::new() } else { format!(" \u{00B7} {} mA", d.max_power_ma) };
            (d.name.clone(), format!("{} Mb/s{power}{poll}", d.speed_mbps))
        }
        None => ("Empty".to_string(), "No device".to_string()),
    };
    let key = p.key.clone();
    let diagnostics = p.device.as_ref().map(|d| port_diagnostics(d, &g.label));
    let sec_label = p.key.clone();
    let port_key = format!("usb/port/{}", p.key);
    let hub_indent = p.device.as_ref().map(|d| f32::from(openmouse_platform::usb_power::port_hub_depth(&d.port_label)) * 12.0).unwrap_or(0.0);
    let mut title_row = row()
        .gap(6.0)
        .items_center()
        .child(text(p.title.clone()).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base))
        .child(text(name.clone()).font(META).color(kit.c.text_muted).truncate());
    if let Some(dev) = &p.device {
        if let Some(badges) = crate::view::usb_extras::port_badges_row(kit, dev, &format!("usb/pb/{}", crate::view::device_list_key(&p.key))) {
            title_row = title_row.child(badges);
        }
    }
    el()
        .key(port_key.clone())
        .on_layout(move |st: &mut AppState, rect| {
            st.usb_rects.insert(port_key.clone(), rect);
        })
        .role("button")
        .label(format!("Port {} {}, {}", p.title, name, pill_label))
        .focusable(true)
        .focus_selected(s.usb_inspect.as_deref() == Some(p.key.as_str()))
        .cursor(Cursor::Pointer)
        .h(54.0)
        .w_full()
        .ml(hub_indent)
        .radius(8.0)
        .fill(fill)
        .border(bw, border_c)
        .px(10.0)
        .transition(rune::Transition::blur_replace())
        .on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| {
            st.usb_inspect = Some(key.clone());
        })
        .on_secondary_press_local(move |st: &mut AppState, _p, tx: &mut rune::Tx| {
            if let Some(text) = &diagnostics {
                tx.copy(text.clone());
                st.toasts.push(format!("Copied port {sec_label} diagnostics"));
            }
        })
        .child(
            row()
                .h_full()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(title_row)
                        .child(text(sub).font(MONO_META).color(kit.c.text_muted).truncate()),
                )
                .child(pill_el(kit, &pill_label, pill)),
        )
}

fn usb_kv(kit: &Kit, label: &str, value: &str) -> El {
    row()
        .key(format!("usb/inspect/{label}"))
        .h(28.0)
        .w_full()
        .items_center()
        .gap(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(text(label.to_string()).font(crate::theme::META).color(kit.c.text_muted).w(104.0))
        .child(text(value.to_string()).font(crate::theme::MONO_META).color(kit.c.text_base).truncate())
}

/// Elevated port-inspector popover (USB Routing click-to-inspect), docked top-right of the main canvas.
pub fn usb_inspector(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    use crate::state::Nav;
    if s.active_nav != Nav::UsbRouting {
        return;
    }
    let Some(label) = &s.usb_inspect else { return };
    let groups = crate::view::usb_model::group_controllers(&s.usb_controllers);
    let best = crate::view::usb_model::best_open(&groups);
    let mut found: Option<(String, Option<openmouse_platform::usb_topology::UsbDeviceInfo>, String, bool)> = None;
    for g in &groups {
        for p in crate::view::usb_model::group_ports(g) {
            if &p.key == label {
                found = Some((g.label.clone(), p.device.clone(), g.pci.clone(), g.cpu_direct));
            }
        }
    }
    let (ctrl_label, device, pci, cpu_direct) = match found {
        Some(f) => f,
        None => return,
    };
    let is_best = best.as_deref() == Some(label.as_str());
    let (status_label, _) = crate::view::usb_model::port_pill(device.as_ref(), cpu_direct, is_best);
    let title = device.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| format!("Port {label}"));
    let close = Button::new("Close")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.usb_inspect = None)
        .build(kit)
        .key("usb/inspect/close");
    let mut body = col()
        .key("usb/inspect/body")
        .w_full()
        .gap(0.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(text(title).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).truncate().grow(1.0))
                .child(close),
        )
        .child(text(format!("{ctrl_label} \u{00B7} {pci}")).font(crate::theme::MONO_META).color(kit.c.text_muted).pb(6.0));
    match &device {
        Some(d) => {
            body = body
                .child(usb_kv(kit, "VID:PID", &format!("{:04x}:{:04x}", d.vid, d.pid)))
                .child(usb_kv(kit, "Sysfs path", &format!("/sys/bus/usb/devices/{label}")))
                .child(usb_kv(kit, "USB version", if d.usb_version.is_empty() { "-" } else { &d.usb_version }))
                .child(usb_kv(kit, "Speed", &format!("{} Mb/s", d.speed_mbps)))
                .child(usb_kv(kit, "bInterval", &d.b_interval.map(|b| b.to_string()).unwrap_or_else(|| "-".into())))
                .child(usb_kv(kit, "Endpoint", if d.endpoint_type.is_empty() { "-" } else { &d.endpoint_type }))
                .child(usb_kv(kit, "Power draw", &format!("{} mA", d.max_power_ma)))
                .child(usb_kv(kit, "Status", &status_label));
            let diag = crate::view::usb_model::port_diagnostics(d, &ctrl_label);
            body = body.child(
                row()
                    .w_full()
                    .justify_end()
                    .pt(8.0)
                    .child(
                        Button::new("Copy diagnostics")
                            .variant(ButtonVariant::Ghost)
                            .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                                tx.copy(diag.clone());
                                st.toasts.push("Copied port diagnostics".into());
                            })
                            .build(kit)
                            .key("usb/inspect/copy"),
                    ),
            );
        }
        None => {
            body = body
                .child(usb_kv(kit, "Device", "Empty"))
                .child(usb_kv(kit, "Sysfs path", &format!("/sys/bus/usb/devices/{label}")))
                .child(usb_kv(kit, "Status", &status_label));
        }
    }
    let panel = el()
        .key("usb/inspect/panel")
        .role("group")
        .label(format!("Port inspector for {label}"))
        .w(300.0)
        .radius(8.0)
        .fill(kit.c.layer_03)
        .border(1.0, kit.c.border_base)
        .box_shadow(rune::Shadow { x: 0.0, y: 8.0, blur: 24.0, spread: 0.0, color: rune::Color::BLACK.alpha(0.35), inset: false })
        .px(16.0)
        .py(12.0)
        .child(body);
    layer.push(
        el()
            .key("usb/inspect_anchor")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pl(crate::view::RAIL_W)
            .child(
                col()
                    .key("usb/inspect/col")
                    .w_full()
                    .h_full()
                    .items_end()
                    .px(16.0)
                    .pt(64.0)
                    .child(panel),
            ),
    );
}

/// Quick Guide popover (S-Class §1.2): hidden by default, toggled by the header `?` button.
pub fn usb_guide_popover(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    use crate::state::Nav;
    if s.active_nav != Nav::UsbRouting || !s.usb_guide_open {
        return;
    }
    let entry = |title: &str, tag: &str, tag_c: rune::Color, desc: &str| {
        col()
            .w_full()
            .gap(2.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .child(text(title.to_string()).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
                    .child(text(tag.to_string()).font(META).color(if kit.dark { tag_c } else { crate::theme::shade(tag_c, -0.14) })),
            )
            .child(text(desc.to_string()).font(META).color(kit.c.text_muted).wrap())
            .child(el().h(1.0).w_full().fill(kit.c.border_weak).mt(6.0))
    };
    let close = Button::new("Close")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| st.usb_guide_open = false)
        .build(kit)
        .key("usb/guide_close");
    let panel = el()
        .key("usb/guide_popover")
        .role("group")
        .label("Quick Guide")
        .w(340.0)
        .radius(8.0)
        .fill(kit.c.layer_03)
        .border(1.0, kit.c.border_base)
        .box_shadow(rune::Shadow { x: 0.0, y: 8.0, blur: 24.0, spread: 0.0, color: rune::Color::BLACK.alpha(0.35), inset: false })
        .px(16.0)
        .py(12.0)
        .child(
            col()
                .key("usb/guide_popover_body")
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .child(text("Quick Guide").font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
                        .child(close),
                )
                .child(entry("1. CPU Direct", "Best Port", kit.c.success.fg, "Lowest latency. Plug the dongle here for the cleanest 4K/8K polling."))
                .child(entry("2. Chipset (PCIe xHCI)", "Shared", kit.c.bg_accent, "Works fine, but shares the chipset uplink with every other device."))
                .child(entry("3. External Hub", "Extra Hop", kit.c.warning.fg, "Each hub hop adds latency and jitter. Avoid for high polling rates."))
                .child(entry("4. Audio & Webcam Contention", "May lag", kit.c.warning.fg, "Isochronous audio/video streams can starve polling. Keep the dongle separate.")),
        );
    layer.push(
        el()
            .key("usb/guide_anchor")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pl(crate::view::RAIL_W)
            .child(
                col()
                    .key("usb/guide_col")
                    .w_full()
                    .h_full()
                    .items_end()
                    .px(16.0)
                    .pt(64.0)
                    .child(panel),
            ),
    );
}
