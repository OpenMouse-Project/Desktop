use crate::state::AppState;
use crate::state_extras::{ActiveModal, DevicesViewMode, ToastSeverity};
use crate::theme::{specular_top, MONO_META};
use rune::{El, col, el, row, text};
use rune_kit::{Accordion, AccordionItem, Badge, BadgeVariant, Button, ButtonVariant, Callout, CalloutVariant, Dialog, Kit};

/// 1. NewsBanner: Shown when news_dismissed_version != current version AND active_nav == Nav::Devices && devices_mode == DevicesViewMode::HomeShelf.
pub fn news_banner(s: &AppState, kit: &Kit) -> Option<El> {
    if s.settings.news_dismissed_version == env!("CARGO_PKG_VERSION") {
        return None;
    }
    if s.active_nav != crate::state::Nav::Devices || !matches!(s.devices_mode, DevicesViewMode::HomeShelf) {
        return None;
    }

    let dismiss_btn = Button::new("Dismiss")
        .variant(ButtonVariant::Ghost)
        .on_press(|st: &mut AppState| {
            st.mutate_settings(|x| x.news_dismissed_version = env!("CARGO_PKG_VERSION").into());
        })
        .build(kit)
        .key("om/news/dismiss");

    let whats_new_btn = Button::new("What's New")
        .variant(ButtonVariant::Submit)
        .on_press(|st: &mut AppState| {
            st.modal = ActiveModal::WhatsNew;
        })
        .build(kit)
        .key("om/news/whats_new");

    let callout = Callout::new()
        .variant(CalloutVariant::Info)
        .title("OpenMouse v2.0 Released")
        .description("Native openmoused single-HID ownership, 13 themes, 12 locales, and advanced USB topology routing.")
        .build(kit);

    let banner = el()
        .key("om/news/banner")
        .w_full()
        .radius(12.0)
        .fill(kit.c.layer_03)
        .border(1.0, kit.c.border_base)
        .px(16.0)
        .py(12.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(col().grow(1.0).min_w(0.0).child(callout))
                .child(whats_new_btn)
                .child(dismiss_btn),
        );

    Some(crate::view::with_specular(kit, banner))
}

/// 2. Shell Modals
pub fn mount_shell_modals(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    match &s.modal {
        ActiveModal::WhatsNew => {
            let seen = s.settings.whats_new_seen_version == env!("CARGO_PKG_VERSION");
            let badge = Badge::new(if seen { "Seen" } else { "New Release" })
                .variant(if seen { BadgeVariant::Success } else { BadgeVariant::Accent })
                .mono()
                .build(kit);

            let highlights = col()
                .key("om/whats_new/highlights")
                .gap(6.0)
                .w_full()
                .child(text("\u{2022} Native openmoused single-HID ownership").font(crate::theme::META).color(kit.c.text_base))
                .child(text("\u{2022} Powered by Rune GPU accelerated UI kit").font(crate::theme::META).color(kit.c.text_base))
                .child(text("\u{2022} 13 Themes + 12 Locales with Omarchy sync").font(crate::theme::META).color(kit.c.text_base))
                .child(text("\u{2022} USB Routing Topology & Swap Plan").font(crate::theme::META).color(kit.c.text_base))
                .child(text("\u{2022} Battery History & Driver Verification Suite").font(crate::theme::META).color(kit.c.text_base))
                .child(text("\u{2022} Keyboard HE Workspaces").font(crate::theme::META).color(kit.c.text_base));

            let body = col()
                .key("om/whats_new/body")
                .gap(12.0)
                .w_full()
                .px(20.0)
                .child(badge)
                .child(text("OpenMouse v2 Native \u{00b7} Powered by Rune GPU").font(rune::TextStyle::new(14.0, 600.0).lh(18.0)).color(kit.c.text_base))
                .child(highlights);

            let footer_btn = Button::new("Got it")
                .variant(ButtonVariant::Submit)
                .on_press(|st: &mut AppState| {
                    st.mutate_settings(|x| x.whats_new_seen_version = env!("CARGO_PKG_VERSION").into());
                    st.modal = ActiveModal::None;
                })
                .build(kit)
                .key("om/whats_new/got_it");

            let footer = row().key("om/whats_new/footer").w_full().justify_end().child(footer_btn);

            Dialog::new("whats_new", "What's New in OpenMouse")
                .open(true)
                .width(480.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description("Release notes & key architectural upgrades.")
                .child(el().key("om/whats_new/specular").h(1.0).w_full().fill(specular_top(kit)))
                .child(body)
                .footer(footer)
                .build(kit, layer);
        }
        ActiveModal::HelpFaq { expanded } => {
            let topics = [
                ("How does OpenMouse connect without WebHID?", "OpenMouse v2 communicates directly with openmoused daemon over local socket."),
                ("Linux udev permissions & openmoused setup", "Run install script in packaging/linux/install-linux.sh for udev rules."),
                ("Wireless mouse sleeping & instant auto-wake", "OpenMouse monitors sleeping devices and dispatches wake packets instantly."),
                ("Per-game automatic profile switching", "Daemon polls active foreground executables and dynamically swaps profiles."),
                ("4K/8K polling & USB Routing recommendations", "Connect wireless receiver directly to dedicated high-bandwidth USB root port."),
            ];

            let mut acc = Accordion::new();
            for (i, (title, desc)) in topics.iter().enumerate() {
                let is_exp = *expanded == Some(i);
                let d_copy = desc.to_string();
                let item = AccordionItem::new(*title)
                    .expanded(is_exp)
                    .child(text(d_copy).font(crate::theme::META).color(kit.c.text_muted))
                    .on_toggle(move |st: &mut AppState| {
                        let cur = match &st.modal {
                            ActiveModal::HelpFaq { expanded } => *expanded,
                            _ => None,
                        };
                        st.modal = ActiveModal::HelpFaq {
                            expanded: if cur == Some(i) { None } else { Some(i) },
                        };
                    });
                acc = acc.item(item);
            }

            let body = col().key("om/help/body").gap(8.0).w_full().px(20.0).child(acc.build(kit));
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/help/close");
            let footer = row().key("om/help/footer").w_full().justify_end().child(close_btn);

            Dialog::new("help_faq", "Help & FAQ")
                .open(true)
                .width(520.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description("Frequently asked questions and hardware guides.")
                .child(el().key("om/help/specular").h(1.0).w_full().fill(specular_top(kit)))
                .child(body)
                .footer(footer)
                .build(kit, layer);
        }
        ActiveModal::DaemonStatus => {
            let mode = crate::state::lab_mode();
            let c_cnt = s.tiles.iter().filter(|(_, t)| matches!(t, openmouse_core::engine::TileState::Connected(_))).count();
            let s_cnt = s.tiles.iter().filter(|(_, t)| matches!(t, openmouse_core::engine::TileState::Asleep { .. })).count();

            let sock_path = openmouse_platform::single_instance::default_dir().join("openmouse-daemon.sock");
            let details = col()
                .key("om/daemon/details")
                .gap(6.0)
                .w_full()
                .child(text(format!("Daemon Mode: {mode}")).font(MONO_META).color(kit.c.text_base))
                .child(text(format!("Connected Devices: {c_cnt}")).font(MONO_META).color(kit.c.text_base))
                .child(text(format!("Sleeping Devices: {s_cnt}")).font(MONO_META).color(kit.c.text_base))
                .child(text(format!("Auto-Profile Switcher: {}", s.settings.focus_switching)).font(MONO_META).color(kit.c.text_base))
                .child(text(format!("Low Battery Threshold: {}%", s.settings.low_battery_threshold)).font(MONO_META).color(kit.c.text_base))
                .child(text(format!("Socket: {}", sock_path.display())).font(MONO_META).color(kit.c.text_muted).truncate());

            let rescan = Button::new("Rescan Devices").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| { st.send(openmouse_core::engine::EngineCmd::Rescan); st.push_toast(ToastSeverity::Info, "Rescanning hardware bus..."); }).build(kit).key("om/daemon/rescan");
            let close = Button::new("Close").variant(ButtonVariant::Submit).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/daemon/close");
            let footer = row().key("om/daemon/footer").w_full().gap(8.0).justify_end().child(rescan).child(close);

            Dialog::new("daemon_status", "Daemon Status & Diagnostics")
                .open(true)
                .width(480.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description("Native openmoused background service diagnostics.")
                .child(el().key("om/daemon/specular").h(1.0).w_full().fill(specular_top(kit)))
                .child(col().key("om/daemon/body").w_full().px(20.0).child(details))
                .footer(footer)
                .build(kit, layer);
        }
        ActiveModal::ShareProfile { device_key: _, device_name: _, code } => {
            let c_clone = code.clone();
            let copy_btn = Button::new("Copy OMK1 Key").variant(ButtonVariant::Submit).on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| { tx.copy(c_clone.clone()); st.push_toast(ToastSeverity::Ok, "Copied OMK1 profile key"); }).build(kit).key("om/share/copy");
            let close_btn = Button::new("Close").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/share/close");
            let code_box = el().w_full().h(40.0).radius(6.0).fill(kit.c.layer_01).border(1.0, kit.c.border_base).px(12.0).items_center().child(text(code.clone()).font(MONO_META).color(kit.c.text_base).truncate());
            let body = col().key("om/share/body").gap(12.0).w_full().px(20.0).child(text("Shareable OpenMouse Profile Key (OMK1):").font(crate::theme::META).color(kit.c.text_muted)).child(code_box);
            let footer = row().key("om/share/footer").w_full().gap(8.0).justify_end().child(copy_btn).child(close_btn);

            Dialog::new("share_profile", "Share Profile")
                .open(true)
                .width(460.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description("Export profile configuration via secure OMK1 format.")
                .child(el().key("om/share/specular").h(1.0).w_full().fill(specular_top(kit)))
                .child(body)
                .footer(footer)
                .build(kit, layer);
        }
        ActiveModal::PageReset { device_key, scope } => {
            let dk = device_key.clone();
            let sc = scope.clone();
            let reset_btn = crate::view::danger_button(kit, "Reset defaults", "om/reset/confirm", false, move |st: &mut AppState| {
                st.reset_device_page(&dk, &sc);
                st.modal = ActiveModal::None;
            });
            let cancel_btn = Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/reset/cancel");
            let footer = row().key("om/reset/footer").w_full().gap(8.0).justify_end().child(cancel_btn).child(reset_btn);

            Dialog::new("page_reset", "Reset Page Defaults")
                .open(true)
                .width(440.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description(format!("Are you sure you want to restore factory default settings for scope '{scope}'?"))
                .child(el().key("om/reset/specular").h(1.0).w_full().fill(specular_top(kit)))
                .footer(footer)
                .build(kit, layer);
        }
        ActiveModal::DeviceRemoveConfirm { device_key, name } => {
            let dk = device_key.clone();
            let dev_name = name.clone();
            let remove_btn = crate::view::danger_button(kit, "Remove", "om/remove/confirm", false, move |st: &mut AppState| {
                st.hidden_devices.insert(dk.clone());
                if st.selected_key.as_deref() == Some(&dk) { st.selected_key = None; }
                st.modal = ActiveModal::None;
                st.push_toast(ToastSeverity::Info, format!("Removed device {dev_name}"));
            });
            let cancel_btn = Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|st: &mut AppState| st.modal = ActiveModal::None).build(kit).key("om/remove/cancel");
            let footer = row().key("om/remove/footer").w_full().gap(8.0).justify_end().child(cancel_btn).child(remove_btn);

            Dialog::new("remove_device", format!("Remove {name}?"))
                .open(true)
                .width(440.0)
                .fit()
                .on_close(|st: &mut AppState| st.modal = ActiveModal::None)
                .description(format!("This will hide '{name}' from the active dashboard."))
                .child(el().key("om/remove/specular").h(1.0).w_full().fill(specular_top(kit)))
                .footer(footer)
                .build(kit, layer);
        }
        _ => {}
    }
}

/// 3. Severity Toasts
pub fn severity_toasts(s: &AppState, kit: &Kit, layer: &mut Vec<El>) {
    let mut items_to_render: Vec<(ToastSeverity, String, Option<String>)> = s
        .toast_items
        .iter()
        .rev()
        .take(3)
        .map(|t| (t.severity, t.title.clone(), t.detail.clone()))
        .collect();
    for msg in s.toasts.iter().rev() {
        if items_to_render.len() >= 3 {
            break;
        }
        if !items_to_render.iter().any(|(_, t, _)| t == msg) {
            items_to_render.push((ToastSeverity::Info, msg.clone(), None));
        }
    }
    if items_to_render.is_empty() {
        return;
    }

    let mut stack = col().key("om/severity_toasts").gap(6.0);
    for (sev, title, detail) in items_to_render {
        let border_color = match sev {
            ToastSeverity::Ok => kit.c.success.fg,
            ToastSeverity::Warn => kit.c.warning.fg,
            ToastSeverity::Bad => kit.c.danger.fg,
            ToastSeverity::Info => kit.c.bg_accent,
        };
        let mut toast_col = col().gap(2.0).child(text(title).font(crate::theme::META).color(kit.c.text_base));
        if let Some(det) = detail {
            toast_col = toast_col.child(text(det).font(crate::theme::MICRO).color(kit.c.text_muted));
        }
        let card = el().radius(8.0).fill(kit.c.layer_03).border_sides([0.0, 0.0, 0.0, 3.0], border_color).border(1.0, kit.c.border_base).px(14.0).py(10.0).child(toast_col);
        stack = stack.child(crate::view::with_specular(kit, card));
    }

    layer.push(
        el()
            .key("om/severity_toasts_anchor")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .items_end()
            .justify_end()
            .px(20.0)
            .py(20.0)
            .inert()
            .child(stack),
    );
}
