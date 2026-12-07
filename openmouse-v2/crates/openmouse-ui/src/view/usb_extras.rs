//! USB Routing v1.2.0 extra components (Doc 09): green Swap Plan card, amber Power Saving
//! warning banner, bottom inline node inspector bar, and Audio/Stream + Hub H1..H3 badges.

use crate::state::{AppState, Nav};
use crate::theme::MONO_META;
use crate::view::usb_model::{CtrlGroup, group_ports, polling_for};
use crate::view::widgets::{badge_pill, callout_box};
use openmouse_platform::usb_power::{device_media_badge, port_hub_depth};
use openmouse_platform::usb_topology::UsbDeviceInfo;
use rune::{El, row, text};
use rune_kit::{BadgeVariant, Button, ButtonVariant, CalloutVariant, Kit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapPlan {
    pub mouse_name: String,
    pub mouse_port: String,
    pub move_away_name: String,
    pub move_away_port: String,
    pub target_chipset_port: String,
}

pub fn compute_swap_plan(groups: &[CtrlGroup]) -> Option<SwapPlan> {
    let mut mouse_info: Option<(String, String)> = None;
    for g in groups {
        for p in group_ports(g) {
            if let Some(d) = &p.device {
                if d.is_mouse_like && (!g.cpu_direct || port_hub_depth(&d.port_label) > 0) {
                    mouse_info = Some((d.name.clone(), p.key.clone()));
                    break;
                }
            }
        }
        if mouse_info.is_some() { break; }
    }
    let (mouse_name, mouse_port) = mouse_info?;

    let mut move_away_info: Option<(String, String)> = None;
    for g in groups.iter().filter(|g| g.cpu_direct) {
        for p in group_ports(g) {
            if let Some(d) = &p.device {
                if d.is_high_bandwidth {
                    move_away_info = Some((d.name.clone(), p.key.clone()));
                    break;
                }
            }
        }
        if move_away_info.is_some() { break; }
    }
    let (move_away_name, move_away_port) = move_away_info?;

    let mut target_port: Option<String> = None;
    for g in groups.iter().filter(|g| !g.cpu_direct) {
        for p in group_ports(g) {
            if p.device.is_none() {
                target_port = Some(p.key.clone());
                break;
            }
        }
        if target_port.is_some() { break; }
    }
    let target_chipset_port = target_port?;

    Some(SwapPlan { mouse_name, mouse_port, move_away_name, move_away_port, target_chipset_port })
}

pub fn swap_plan_card(kit: &Kit, groups: &[CtrlGroup]) -> Option<El> {
    let plan = compute_swap_plan(groups)?;
    let msg = format!(
        "Move {} ({}) to chipset {}, then plug {} ({}) into {} (CPU Direct) for lowest polling jitter.",
        plan.move_away_name, plan.move_away_port, plan.target_chipset_port,
        plan.mouse_name, plan.mouse_port, plan.move_away_port
    );
    Some(callout_box(kit, CalloutVariant::Success, "Swap Plan Available", &msg, "usb/swap_plan"))
}

pub fn power_saving_banner(s: &AppState, kit: &Kit) -> Option<El> {
    if s.usb_power_saving.is_empty() {
        return None;
    }
    let count = s.usb_power_saving.len();
    let sample: Vec<String> = s
        .usb_power_saving
        .iter()
        .take(3)
        .map(|p| format!("{} ({})", p.port_label, p.product))
        .collect();
    let suffix = if count > 3 { format!(" (+{} more)", count - 3) } else { String::new() };
    let msg = format!(
        "USB autosuspend (power/control = auto) active on {}{suffix}. Disable USB power saving for gaming receivers to prevent wake stutter.",
        sample.join(", ")
    );
    Some(callout_box(kit, CalloutVariant::Warning, "USB Power Saving Active", &msg, "usb/power_saving_banner"))
}

pub fn inline_inspector_bar(s: &AppState, kit: &Kit, groups: &[CtrlGroup]) -> Option<El> {
    let inspected = s.usb_inspect.as_ref()?;
    let mut matched: Option<UsbDeviceInfo> = None;
    for g in groups {
        for p in group_ports(g) {
            if let Some(d) = &p.device {
                if &d.port_label == inspected || &p.key == inspected {
                    matched = Some(d.clone());
                    break;
                }
            }
        }
        if matched.is_some() { break; }
    }
    let dev = matched?;
    let depth = port_hub_depth(&dev.port_label);
    let media = device_media_badge(&dev.name, dev.device_class);
    let poll_hz = polling_for(s, &dev);
    let vid_pid = format!("{:04x}:{:04x}", dev.vid, dev.pid);

    let mut bar = row()
        .key("usb/inline_inspector")
        .w_full()
        .items_center()
        .gap(10.0)
        .px(14.0)
        .py(8.0)
        .radius(8.0)
        .fill(kit.c.layer_02)
        .border(1.0, kit.c.border_base)
        .child(text(dev.name.clone()).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base))
        .child(text(vid_pid.clone()).font(MONO_META).color(kit.c.text_muted))
        .child(text(format!("{} Mb/s \u{00B7} {} mA", dev.speed_mbps, dev.max_power_ma)).font(MONO_META).color(kit.c.text_muted));
    if let Some(bi) = dev.b_interval {
        bar = bar.child(text(format!("bInt {bi}")).font(MONO_META).color(kit.c.text_muted));
    }
    if let Some(hz) = poll_hz {
        bar = bar.child(badge_pill(kit, &format!("{hz:.0} Hz"), BadgeVariant::Success, true, "usb/inline/hz"));
    }
    if depth > 0 {
        bar = bar.child(badge_pill(kit, &format!("H{depth}"), BadgeVariant::Warning, true, "usb/inline/hub"));
    }
    if let Some(m) = media {
        bar = bar.child(badge_pill(kit, m, BadgeVariant::Warning, false, "usb/inline/media"));
    }
    bar = bar
        .child(rune::el().grow(1.0))
        .child(
            Button::new("Open device")
                .variant(ButtonVariant::Submit)
                .on_press(move |st: &mut AppState| {
                    if let Some((dk, _)) = st.tiles.iter().find(|(k, _)| k.eq_ignore_ascii_case(&vid_pid)) {
                        st.selected_key = Some(dk.clone());
                    }
                    st.active_nav = Nav::Devices;
                    st.usb_inspect = None;
                })
                .build(kit)
                .key("usb/inline/open_device"),
        )
        .child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| st.usb_inspect = None)
                .build(kit)
                .key("usb/inline/clear"),
        );
    Some(bar)
}

pub fn port_badges_row(kit: &Kit, dev: &UsbDeviceInfo, key_prefix: &str) -> Option<El> {
    let depth = port_hub_depth(&dev.port_label);
    let media = device_media_badge(&dev.name, dev.device_class);
    if depth == 0 && media.is_none() {
        return None;
    }
    let mut r = row().gap(4.0).items_center();
    if depth > 0 {
        r = r.child(badge_pill(kit, &format!("H{depth}"), BadgeVariant::Warning, true, &format!("{key_prefix}_hub")));
    }
    if let Some(m) = media {
        r = r.child(badge_pill(kit, m, BadgeVariant::Warning, false, &format!("{key_prefix}_media")));
    }
    Some(r)
}
