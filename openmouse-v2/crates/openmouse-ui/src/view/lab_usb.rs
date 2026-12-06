use crate::state::AppState;
use crate::theme::{META, MONO_META};
use crate::view::dot;
use rune::{El, col, el, row, text};
use rune_kit::Kit;

pub fn view(s: &AppState, kit: &Kit) -> El {
    let mut list = col().key("om/lab/usb_list").gap(18.0).w_full();
    if s.usb_controllers.is_empty() {
        list = list.child(
            text("No USB topology data (Linux sysfs scan empty or unavailable).")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w_full(),
        );
    }
    for ctrl in &s.usb_controllers {
        let mut group = col().key(format!("om/lab/usb_card_{}", ctrl.bus)).gap(6.0).w_full();
        let mut header = row()
            .h(24.0)
            .w_full()
            .items_center()
            .gap(8.0)
            .child(dot(if ctrl.contention { kit.c.warning.fg } else { kit.c.success.fg }))
            .child(
                text(format!("{} \u{00B7} bus {}", ctrl.name, ctrl.bus))
                    .font(rune::TextStyle::new(13.0, 500.0).lh(16.0))
                    .color(kit.c.text_base),
            )
            .child(el().grow(1.0));
        if ctrl.contention {
            header = header.child(text("Contention").font(META).color(kit.c.warning.fg));
        }
        group = group.child(header);
        for d in &ctrl.devices {
            let mut tags = String::new();
            if d.is_mouse_like {
                tags.push_str("mouse");
            }
            if d.is_high_bandwidth {
                if !tags.is_empty() {
                    tags.push_str(" \u{00B7} ");
                }
                tags.push_str("high-bandwidth");
            }
            group = group.child(
                row()
                    .key(format!("om/lab/usb_dev_{}_{}", ctrl.bus, d.port_label.replace('/', "_")))
                    .h(36.0)
                    .w_full()
                    .items_center()
                    .gap(12.0)
                    .px(2.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
                    .child(text(d.port_label.clone()).font(MONO_META).color(kit.c.text_muted).w(56.0))
                    .child(text(d.name.clone()).font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base).key(format!("om/lab/usb_name_{}", ctrl.bus)))
                    .child(el().grow(1.0))
                    .child(text(tags).font(META).color(kit.c.text_muted))
                    .child(text(format!("{:04x}:{:04x}", d.vid, d.pid)).font(MONO_META).color(kit.c.text_muted))
                    .child(text(format!("{} Mb/s", d.speed_mbps)).font(MONO_META).color(kit.c.text_muted).w(84.0)),
            );
        }
        list = list.child(group);
    }
    col()
        .key("om/lab/usb")
        .gap(10.0)
        .child(
            text("USB Root-Hub Contention Radar")
                .font(rune::TextStyle::new(16.0, 600.0).lh(20.0))
                .color(kit.c.text_base),
        )
        .child(
            text("A mouse dongle sharing a root hub with a webcam, capture card, or audio interface can add jitter at 4K/8K polling.")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w_full()
                .max_w(640.0),
        )
        .child(list)
}