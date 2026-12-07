//! Device Hero Actions & Overview Tab Bento (Doc 02)
//! Includes interactive `rune_kit::LineChart` Battery History Chart & `FirmwareCard`.

use crate::state::AppState;
use crate::state_extras::{ActiveModal, DevicesViewMode};
use crate::theme::{META, MONO_META, TITLE};
use crate::view::widgets::{self, badge_pill};
use crate::view::micro;
use openmouse_core::battery_history::BatteryWindow;
use openmouse_protocol::DeviceReadout;
use rune::{El, col, el, row, text};
use rune_kit::{BadgeVariant, Button, ButtonVariant, Kit, LineChart, SegmentedControl};

pub fn hero_actions(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let transport_label = if ro.is_wireless || ro.battery_pct.is_some() { "Wireless" } else { "Wired" };
    let mut actions = row()
        .key("om/hero/actions")
        .items_center()
        .gap(10.0)
        .child(badge_pill(kit, transport_label, BadgeVariant::Neutral, true, "om/hero/transport"));

    if let Some(pct) = ro.battery_pct {
        let charging = ro.is_charging.unwrap_or(false);
        actions = actions.child(
            row()
                .items_center()
                .gap(6.0)
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .fill(kit.c.layer_02)
                .child(widgets::battery_icon(kit, pct, charging, s.settings.low_battery_threshold))
                .child(widgets::rolling_metric(kit, "om/hero/batt_pct", format!("{pct}%"), MONO_META, kit.c.text_base)),
        );
    }

    let device_key = ro.key.as_str().to_string();
    actions
        .child(
            Button::new("All Devices")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.devices_mode = DevicesViewMode::HomeShelf;
                })
                .build(kit)
                .key("om/hero/all_devices")
                .label("All Devices"),
        )
        .child(
            Button::new("Share")
                .variant(ButtonVariant::Ghost)
                .on_press({
                    let rkey = ro.key.as_str().to_string();
                    let rname = ro.name.clone();
                    move |st: &mut AppState| {
                        st.open_share_profile(rkey.as_str(), &rname, None);
                    }
                })
                .build(kit)
                .key("om/hero/share")
                .label("Share Device Profile"),
        )
        .child(
            Button::new("Reset")
                .variant(ButtonVariant::Ghost)
                .on_press(move |st: &mut AppState| {
                    st.modal = ActiveModal::PageReset {
                        device_key: device_key.clone(),
                        scope: st.active_tab.clone(),
                    };
                })
                .build(kit)
                .key("om/hero/reset")
                .label("Reset Device Page"),
        )
}

pub fn overview_view(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let setup_card = {
        let dpi_str = ro.value("dpi").and_then(|v| v.as_u64()).map(|d| format!("{d} DPI")).unwrap_or_else(|| "\u{2014}".into());
        let polling_str = ro.value("polling_rate").and_then(|v| v.as_u64()).map(|h| format!("{h} Hz")).unwrap_or_else(|| "\u{2014}".into());
        let lod_str = ro.value("lift_off").or_else(|| ro.value("lod")).and_then(|v| v.as_f64()).map(|l| format!("{l:.1} mm"));
        let conn_str = if let Some(pct) = ro.battery_pct {
            format!("{pct}% Battery")
        } else {
            "Wired Connection".to_string()
        };

        let mut telemetry = col()
            .grow(1.0)
            .gap(8.0)
            .child(
                row().w_full().items_center().justify_between().child(text("Active DPI").font(META).color(kit.c.text_muted)).child(widgets::rolling_metric(kit, "om/overview/dpi", dpi_str, MONO_META, kit.c.text_base)),
            )
            .child(
                row().w_full().items_center().justify_between().child(text("Polling Rate").font(META).color(kit.c.text_muted)).child(widgets::rolling_metric(kit, "om/overview/poll", polling_str, MONO_META, kit.c.text_base)),
            );
        if let Some(lod) = &lod_str {
            telemetry = telemetry.child(
                row().w_full().items_center().justify_between().child(text("Lift-Off / Actuation").font(META).color(kit.c.text_muted)).child(widgets::rolling_metric(kit, "om/overview/lod", lod.clone(), MONO_META, kit.c.text_base)),
            );
        }
        telemetry = telemetry.child(
            row().w_full().items_center().justify_between().child(text("Power State").font(META).color(kit.c.text_muted)).child(widgets::rolling_metric(kit, "om/overview/power", conn_str.clone(), MONO_META, kit.c.text_base)),
        );

        let make_jump_row = |items: &[&str]| {
            let mut r = row().w_full().gap(6.0);
            for tab_name in items {
                let t = tab_name.to_string();
                let is_active = s.active_tab == t;
                let enabled = crate::view::tab_enabled(ro, tab_name);
                r = r.child(
                    Button::new(*tab_name)
                        .variant(if is_active { ButtonVariant::Submit } else { ButtonVariant::Ghost })
                        .disabled(!enabled)
                        .on_press(move |st: &mut AppState| {
                            st.active_tab = t.clone();
                        })
                        .build(kit)
                        .key(format!("om/overview/quick_jump/{tab_name}"))
                        .label(format!("Jump to {tab_name} tab")),
                );
            }
            r
        };
        let quick_tabs = col()
            .w_full()
            .gap(6.0)
            .child(make_jump_row(&["Sensor", "Buttons", "Macros"]))
            .child(make_jump_row(&["Lighting", "Advanced", "Diagnostics"]));

        col()
            .key("om/overview/setup_card")
            .grow(1.0)
            .min_w(0.0)
            .px(16.0)
            .py(16.0)
            .radius(8.0)
            .fill(kit.c.layer_01)
            .border(1.0, kit.c.border_weak)
            .gap(14.0)
            .child(micro(kit, "Device Setup & Telemetry"))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(16.0)
                    .child(widgets::device_artwork(kit, ro.is_keyboard, kit.c.bg_accent, true))
                    .child(telemetry),
            )
            .child(el().h(1.0).w_full().fill(kit.c.border_weak))
            .child(quick_tabs)
    };

    let firmware_card = {
        let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
        let write_label = if ro.values_verified { "Verified" } else { "Write-only" };
        let has_onboard_profile = ro.controls.iter().any(|c| c.id == "onboard_profile" || c.id == "profile");
        let profile_badge = if has_onboard_profile {
            badge_pill(kit, "Onboard Profile #1", BadgeVariant::Success, false, "om/overview/onboard_badge")
        } else {
            el()
        };

        col()
            .key("om/overview/firmware_card")
            .grow(1.0)
            .min_w(0.0)
            .px(16.0)
            .py(16.0)
            .radius(8.0)
            .fill(kit.c.layer_01)
            .border(1.0, kit.c.border_weak)
            .gap(14.0)
            .child(micro(kit, "Firmware & Protocol"))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        col()
                            .gap(4.0)
                            .child(text(ro.name.clone()).font(TITLE).color(kit.c.text_base))
                            .child(text(format!("Protocol Driver: {} \u{00B7} VID:PID {vid:04x}:{pid:04x}", ro.driver)).font(MONO_META).color(kit.c.text_muted)),
                    )
                    .child(profile_badge),
            )
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .child(badge_pill(kit, write_label, if ro.values_verified { BadgeVariant::Success } else { BadgeVariant::Neutral }, true, "om/overview/verify_badge")),
            )
            .child(el().h(1.0).w_full().fill(kit.c.border_weak))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .child(
                        Button::new("Check Firmware")
                            .variant(ButtonVariant::Submit)
                            // No real firmware-feed check exists yet; the modal is
                            // mock preview only (same gate as the Flash button).
                            .disabled(!crate::state::mock_active())
                            .on_press(|st: &mut AppState| {
                                st.modal = ActiveModal::FirmwareUpdate {
                                    stage: crate::state_extras::FirmwareStage::Checking,
                                    progress: 0.0,
                                    target_version: "2.4.1".into(),
                                };
                            })
                            .build(kit)
                            .key("om/overview/check_fw")
                            .label("Check Firmware Updates"),
                    )
                    .child(
                        Button::new("Share Setup Code (OMK1)")
                            .variant(ButtonVariant::Ghost)
                            .on_press({
                                let rkey = ro.key.as_str().to_string();
                                let rname = ro.name.clone();
                                move |st: &mut AppState| {
                                    st.open_share_profile(rkey.as_str(), &rname, None);
                                }
                            })
                            .build(kit)
                            .key("om/overview/share_omk1")
                            .label("Share Setup Code OMK1"),
                    ),
            )
    };

    let top_bento = row().w_full().gap(16.0).child(setup_card).child(firmware_card);

    let battery_card = {
        let now = crate::state::now_unix_secs();
        let win = s.battery_window;
        let win_idx = match win {
            BatteryWindow::H24 => 0,
            BatteryWindow::D7 => 1,
            BatteryWindow::D30 => 2,
            BatteryWindow::All => 3,
        };

        let seg = SegmentedControl::new(&["24H", "7D", "30D", "All"], Some(win_idx))
            .fit()
            .on_pick(|st: &mut AppState, idx: usize, _| {
                st.battery_window = BatteryWindow::ALL[idx.min(3)];
                st.battery_hovered = None;
            })
            .build(kit)
            .key("om/overview/battery_win")
            .label("Battery history time range");

        let mut card = col()
            .key("om/overview/battery_card")
            .w_full()
            .px(16.0)
            .py(16.0)
            .radius(8.0)
            .fill(kit.c.layer_01)
            .border(1.0, kit.c.border_weak)
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(micro(kit, "Battery History"))
                    .child(seg),
            );

        if ro.battery_pct.is_none() {
            card = card.child(
                row()
                    .w_full()
                    .py(24.0)
                    .items_center()
                    .justify_center()
                    .child(text("Wired device \u{2014} no battery telemetry").font(META).color(kit.c.text_muted)),
            );
        } else {
            let points = s.battery_history.series(ro.key.as_str(), win, now, 24);
            if points.len() >= 2 {
                let values: Vec<f32> = points.iter().map(|p| p.pct as f32).collect();
                let x_labels: Vec<String> = points
                    .iter()
                    .enumerate()
                    .map(|(i, _p)| {
                        if i == 0 {
                            "-24h".into()
                        } else if i + 1 == points.len() {
                            "Now".into()
                        } else {
                            format!("-{}h", (points.len() - i))
                        }
                    })
                    .collect();

                let chart = LineChart::new("om/overview/battery_chart")
                    .label("Battery history")
                    .labels(x_labels)
                    .series_colored("Battery %", values.clone(), kit.c.success.fg)
                    .range(0.0, 100.0)
                    .height(148.0)
                    .format(|v| format!("{v:.0}%"))
                    .hovered(s.battery_hovered)
                    .on_hover(|st: &mut AppState, i| st.battery_hovered = i)
                    .build(kit);

                let min_v = values.iter().copied().fold(100.0_f32, f32::min);
                let max_v = values.iter().copied().fold(0.0_f32, f32::max);
                let cur_v = values.last().copied().unwrap_or(0.0);

                let summary = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(text(format!("Current: {cur_v:.0}%")).font(MONO_META).color(kit.c.text_base))
                    .child(text(format!("Min: {min_v:.0}% \u{00B7} Peak: {max_v:.0}%")).font(MONO_META).color(kit.c.text_muted));

                card = card.child(chart).child(summary);
            } else {
                let rkey = ro.key.as_str().to_string();
                let cur_pct = ro.battery_pct.unwrap_or(100);
                let charging = ro.is_charging.unwrap_or(false);
                card = card
                    .child(
                        row()
                            .w_full()
                            .py(16.0)
                            .items_center()
                            .justify_center()
                            .child(text("Collecting 5-minute battery checkpoints\u{2026}").font(META).color(kit.c.text_muted)),
                    )
                    .child(
                        row()
                            .justify_center()
                            .child(
                                Button::new("Seed Sample")
                                    .variant(ButtonVariant::Ghost)
                                    .on_press(move |st: &mut AppState| {
                                        st.battery_history.seed_demo_if_empty(&rkey, cur_pct, charging, now);
                                    })
                                    .build(kit)
                                    .key("om/overview/seed_sample")
                                    .label("Seed sample battery history points"),
                            ),
                    );
            }
        }

        card
    };

    col()
        .key("om/overview/bento")
        .w_full()
        .gap(16.0)
        .child(top_bento)
        .child(battery_card)
}
