use crate::state::AppState;
use crate::state_extras::{ActiveModal, DevicesViewMode, ToastSeverity};
use crate::theme::{META, TITLE};
use crate::view::widgets::{badge_pill, battery_icon, device_artwork};
use crate::view::device::scroll_spec;
use openmouse_core::engine::{EngineCmd, TileState};
use rune::{El, col, el, row, text};
use rune_kit::{BadgeVariant, Button, ButtonVariant, Kit, ScrollBar};

pub fn view(s: &AppState, kit: &Kit) -> El {
    let locale = &s.settings.locale;
    let title_text = crate::i18n::tr(locale, "header.devices_home");
    let count = s.tiles.iter().filter(|(k, _)| !s.hidden_devices.contains(k)).count();
    let subtitle = if count == 0 { "Connect a mouse or keyboard".into() } else { format!("{count} devices available") };

    let mut header = row()
        .key("om/devices_home/header")
        .w_full()
        .items_center()
        .gap(16.0)
        .child(
            col()
                .key("om/devices_home/titles")
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(title_text).font(TITLE).color(kit.c.text_base).truncate())
                .child(text(subtitle).font(META).color(kit.c.text_muted).truncate()),
        )
        .child(
            Button::new("Rescan")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| { st.send(EngineCmd::Rescan); })
                .build(kit)
                .label("Rescan USB & HID")
                .key("om/devices_home/rescan"),
        );

    if s.selected_display_readout().is_some() {
        header = header.child(
            Button::new("Back to Workspace")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| { st.devices_mode = DevicesViewMode::Workspace; })
                .build(kit)
                .label("Back to Workspace")
                .key("om/devices_home/back_to_workspace"),
        );
    }

    let mut grid = row().key("om/devices_home/grid").w_full().wrap().gap(16.0);

    for (key, tile) in &s.tiles {
        if s.hidden_devices.contains(key) { continue; }
        let (name, brand, kb, conn, bat, chg, dpi, hz, status, var, asleep) = match tile {
            TileState::Connected(ro) => {
                let hz = ro.value("polling_rate").and_then(|v| v.as_u64()).unwrap_or(1000);
                let dpi = ro.value("dpi").and_then(|v| v.as_u64()).unwrap_or(1600);
                let conn = if ro.battery_pct.is_some() { "2.4 GHz" } else { "Wired" };
                (ro.name.clone(), ro.brand.clone(), ro.is_keyboard, conn.to_string(), ro.battery_pct, ro.is_charging.unwrap_or(false), dpi, hz, "Connected", BadgeVariant::Success, false)
            }
            TileState::Asleep { last, .. } => {
                let name = last.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| "Sleeping".into());
                let brand = last.as_ref().map(|r| r.brand.clone()).unwrap_or_else(|| "Wireless".into());
                let kb = last.as_ref().map(|r| r.is_keyboard).unwrap_or(false);
                let dpi = last.as_ref().and_then(|r| r.value("dpi")).and_then(|v| v.as_u64()).unwrap_or(1600);
                let hz = last.as_ref().and_then(|r| r.value("polling_rate")).and_then(|v| v.as_u64()).unwrap_or(1000);
                (name, brand, kb, "2.4 GHz".into(), last.as_ref().and_then(|r| r.battery_pct), false, dpi, hz, "Asleep", BadgeVariant::Warning, true)
            }
            TileState::PermissionDenied(_) => (key.clone(), "HID".into(), false, "Blocked".into(), None, false, 0, 0, "No Permission", BadgeVariant::Danger, false),
            _ => (key.clone(), "Device".into(), false, "Offline".into(), None, false, 0, 0, "Disconnected", BadgeVariant::Neutral, false),
        };

        let type_str = if kb { "Keyboard" } else { "Mouse" };
        let sub = format!("{brand} \u{00B7} {type_str} \u{00B7} {conn}");
        let sel_color = if s.selected_key.as_deref() == Some(key.as_str()) { kit.c.bg_accent } else { kit.c.border_weak };

        let k1 = key.clone(); let k2 = key.clone(); let k3 = key.clone(); let k4 = key.clone();
        let k5 = key.clone(); let k6 = key.clone(); let k7 = key.clone(); let k8 = key.clone();
        let name_cp = name.clone();
        let name_share = name.clone();
        let name_rem = name.clone();

        let badge = badge_pill(kit, status, var, false, &format!("om/home/badge_{key}"));
        let opt_btn = Button::new("\u{22EF}").variant(ButtonVariant::Ghost)
            .on_press(move |st: &mut AppState| {
                if matches!(&st.modal, ActiveModal::DeviceMenu { device_key } if device_key == &k1) {
                    st.modal = ActiveModal::None;
                } else {
                    st.modal = ActiveModal::DeviceMenu { device_key: k1.clone() };
                }
            })
            .build(kit).label(format!("Options for {name_cp}")).key(format!("om/home/menu_{key}"));

        let top = row().key(format!("om/home/top_{key}")).w_full().items_center().child(badge).child(el().grow(1.0)).child(opt_btn);
        let mut card = col().key(format!("om/home/card_{key}")).w(268.0).min_h(340.0).radius(12.0)
            .fill(kit.c.layer_01).border(1.0, sel_color).px(16.0).py(16.0).gap(12.0).child(top);

        if matches!(&s.modal, ActiveModal::DeviceMenu { device_key } if device_key == &k2) {
            let strip = row().key(format!("om/home/strip_{key}")).w_full().items_center().gap(6.0).px(8.0).py(6.0)
                .radius(6.0).fill(kit.c.layer_02).border(1.0, kit.c.border_weak)
                .child(Button::new("Configure").variant(ButtonVariant::Ghost).on_press(move |st: &mut AppState| {
                    st.selected_key = Some(k3.clone()); st.devices_mode = DevicesViewMode::Workspace; st.modal = ActiveModal::None;
                }).build(kit).label("Configure").key(format!("om/home/cfg_{key}")))
                .child(Button::new("Share").variant(ButtonVariant::Ghost).on_press(move |st: &mut AppState| {
                    st.open_share_profile(&k4, &name_share, None);
                }).build(kit).label("Share OMK1").key(format!("om/home/shr_{key}")))
                .child(Button::new("Copy").variant(ButtonVariant::Ghost).on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                    tx.copy(k5.clone()); st.push_toast(ToastSeverity::Ok, format!("Copied {k5}")); st.modal = ActiveModal::None;
                }).build(kit).label("Copy VID:PID").key(format!("om/home/cpy_{key}")))
                .child(Button::new("Remove").variant(ButtonVariant::Ghost).on_press(move |st: &mut AppState| {
                    st.modal = ActiveModal::DeviceRemoveConfirm { device_key: k6.clone(), name: name_rem.clone() };
                }).build(kit).label("Remove").key(format!("om/home/rem_{key}")));
            card = card.child(strip);
        }

        let titles = col().key(format!("om/home/t_{key}")).w_full().gap(2.0)
            .child(text(name).font(rune::TextStyle::new(15.0, 600.0).lh(18.0)).color(kit.c.text_base).truncate())
            .child(text(sub).font(META).color(kit.c.text_muted).truncate());
        card = card.child(titles);

        let art = row().key(format!("om/home/art_{key}")).w_full().justify_center().py(8.0)
            .child(device_artwork(kit, kb, kit.c.bg_accent, false));
        card = card.child(art);

        let tel = if asleep {
            row().key(format!("om/home/tel_{key}")).w_full().items_center().justify_between()
                .child(text("Move mouse to wake").font(META).color(kit.c.warning.fg))
        } else {
            let b = match bat {
                Some(p) => row().items_center().gap(6.0).child(battery_icon(kit, p, chg, 20)).child(text(format!("{p}%")).font(META).color(kit.c.text_base)),
                None => text("Wired").font(META).color(kit.c.text_muted),
            };
            let mid_stat = if kb { "61-Key ANSI".to_string() } else { format!("{dpi} DPI") };
            row().key(format!("om/home/tel_{key}")).w_full().items_center().justify_between()
                .child(b).child(text(mid_stat).font(META).color(kit.c.text_muted))
                .child(text(format!("{hz} Hz")).font(META).color(kit.c.text_muted))
        };
        card = card.child(tel);

        let btn = Button::new("Configure").variant(ButtonVariant::Submit)
            .on_press(move |st: &mut AppState| { st.selected_key = Some(k7.clone()); st.devices_mode = DevicesViewMode::Workspace; })
            .build(kit).label(format!("Configure {name_cp}")).key(format!("om/home/btn_{k8}"));
        card = card.child(el().grow(1.0)).child(btn);
        grid = grid.child(card);
    }

    let add_card = col().key("om/devices_home/add").w(248.0).min_h(340.0).radius(12.0)
        .fill(kit.c.layer_01).border(1.0, kit.c.border_weak).px(16.0).py(24.0)
        .items_center().justify_center().gap(14.0)
        .child(el().size(48.0, 48.0).radius(24.0).fill(kit.c.layer_02).border(1.0, kit.c.border_base)
            .items_center().justify_center().child(text("+").font(rune::TextStyle::new(24.0, 600.0).lh(24.0)).color(kit.c.text_muted)))
        .child(text("Scan USB & HID").font(rune::TextStyle::new(14.0, 600.0).lh(18.0)).color(kit.c.text_base))
        .child(text("Auto-discovers receivers & wired devices across USB & Bluetooth.").font(META).color(kit.c.text_muted).wrap().w(210.0))
        .child(Button::new("Scan USB & HID").variant(ButtonVariant::Submit)
            .on_press(|st: &mut AppState| { st.send(EngineCmd::Rescan); })
            .build(kit).label("Scan USB & HID").key("om/devices_home/scan"));

    grid = grid.child(add_card);

    let content = col().key("om/devices_home/content").w_full().gap(20.0).child(header).child(grid);

    col().key("om/devices_home").w_full().h_full().grow(1.0).min_h(0.0).px(24.0).py(20.0)
        .child(col().key("om/devices_home/scroll_view").grow(1.0).min_h(0.0).w_full().child(content).scroll(scroll_spec()).scroll_bar(kit))
}
