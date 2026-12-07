use crate::state::AppState;
use crate::state_extras::ToastSeverity;
use crate::theme::{META, MONO_META};
use crate::view::{micro, surface_card};
use openmouse_protocol::DeviceReadout;
use rune::{El, Shape, col, el, row, text};
use rune_kit::{Accordion, AccordionItem, Button, ButtonVariant, Kit};

pub fn view(s: &AppState, kit: &Kit, ro: &DeviceReadout) -> El {
    let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
    // is_wireless is authoritative when a driver sets it (compx does); battery
    // presence is the fallback for drivers that do not populate the flag yet.
    let transport = if ro.is_wireless || ro.battery_pct.is_some() { "Wireless" } else { "Wired" };
    let tab_states = crate::view::device_tabs(ro);
    let enabled_names: Vec<String> = tab_states.iter().filter(|(_, e)| *e).map(|(t, _)| t.clone()).collect();
    let disabled_names: Vec<String> = tab_states.iter().filter(|(_, e)| !*e).map(|(t, _)| t.clone()).collect();
    let active_tabs_str = if disabled_names.is_empty() {
        enabled_names.join(", ")
    } else {
        format!("{} (disabled: {})", enabled_names.join(", "), disabled_names.join(", "))
    };
    let verification = if ro.values_verified { "Verified" } else { "Write-only" };
    let battery_str = ro.battery_pct.map(|b| format!("{b}%")).unwrap_or_else(|| "Wired".into());
    let polling_hz = ro.value("polling_rate").and_then(|v| v.as_f64()).map(|h| format!("{h:.0} Hz")).unwrap_or_else(|| "—".into());
    let active_dpi = ro.value("dpi").and_then(|v| v.as_u64()).map(|d| format!("{d} DPI")).unwrap_or_else(|| "—".into());

    // 1. Device Details & Protocol Matrix Card (om/diag/details)
    let details_card = surface_card(kit)
        .key("om/diag/details")
        .w_full()
        .child(
            col()
                .key("om/diag/details/inner")
                .w_full()
                .gap(12.0)
                .child(micro(kit, "Device Details & Protocol Matrix"))
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(detail_row(kit, "Device Name", &ro.name, "om/diag/row/name"))
                        .child(detail_row(kit, "Brand", &ro.brand, "om/diag/row/brand"))
                        .child(detail_row(kit, "VID : PID", &format!("{vid:04x}:{pid:04x}"), "om/diag/row/vid_pid"))
                        .child(detail_row(kit, "Driver / Protocol", &ro.driver, "om/diag/row/driver"))
                        .child(detail_row(kit, "Transport", transport, "om/diag/row/transport"))
                        .child(detail_row(kit, "Verification", verification, "om/diag/row/verification"))
                        .child(detail_row(kit, "Controls Exposed", &ro.controls.len().to_string(), "om/diag/row/controls"))
                        .child(detail_row(kit, "Active Tabs", &active_tabs_str, "om/diag/row/tabs"))
                        .child(detail_row(kit, "Battery Level", &battery_str, "om/diag/row/battery"))
                        .child(detail_row(kit, "Polling Rate", &polling_hz, "om/diag/row/polling"))
                        .child(detail_row(kit, "Active DPI", &active_dpi, "om/diag/row/active_dpi")),
                )
                .child(
                    row()
                        .key("om/diag/actions")
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            Button::new("Copy Diagnostics JSON")
                                .variant(ButtonVariant::Ghost)
                                .on_press_tx(|st: &mut AppState, tx: &mut rune::Tx| {
                                    if let Some(ro) = st.selected_readout() {
                                        if let Ok(json) = serde_json::to_string_pretty(&ro.values) {
                                            tx.copy(json);
                                            st.push_toast(ToastSeverity::Ok, "Copied diagnostics JSON");
                                        }
                                    }
                                })
                                .build(kit)
                                .key("om/diag/copy_json"),
                        )
                        .child(
                            Button::new("Open Packet Inspector (Ctrl+I)")
                                .variant(ButtonVariant::Ghost)
                                .on_press(|st: &mut AppState| {
                                    st.inspector_open = true;
                                })
                                .build(kit)
                                .key("om/diag/open_inspector"),
                        )
                        .child(if ro.driver == "logitech" {
                            Button::new("HID++ Capture Sector Diff")
                                .variant(ButtonVariant::Submit)
                                .on_press(|st: &mut AppState| {
                                    if let Some(ro) = st.selected_readout() {
                                        let baseline = serde_json::to_string_pretty(&ro.values).unwrap_or_default();
                                        let current = baseline.clone();
                                        st.modal = crate::state_extras::ActiveModal::CaptureDiff {
                                            baseline_hex: baseline,
                                            current_hex: current,
                                            diff_count: 0,
                                        };
                                    }
                                })
                                .build(kit)
                                .key("om/diag/capture_diff")
                        } else {
                            el()
                        }),
                ),
        );

    // 2. ASUS Surface Calibration Guide Card (om/diag/surface_cal)
    let step = s.advanced.surface_cal_step;
    let step_label = match step {
        0 => "Ready (Click Start)",
        1 => "Move in Figure-8 (∞)",
        _ => "Calibrated & Verified",
    };
    let cal_button_label = match step {
        0 => "Start Calibration",
        1 => "Complete",
        _ => "Reset",
    };
    let surface_card_el = surface_card(kit)
        .key("om/diag/surface_cal")
        .w_full()
        .child(
            col()
                .key("om/diag/surface_cal/inner")
                .w_full()
                .gap(12.0)
                .child(micro(kit, "ASUS Surface Calibration Guide"))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(16.0)
                        .child(
                            col()
                                .grow(1.0)
                                .gap(4.0)
                                .child(text(format!("Calibration Step: {step_label}")).font(rune::TextStyle::new(13.0, 600.0).lh(16.0)).color(kit.c.text_base))
                                .child(text("Trace an infinity (∞) pattern across your mousepad until status indicates completion.").font(META).color(kit.c.text_muted)),
                        )
                        .child(
                            Button::new(cal_button_label)
                                .variant(ButtonVariant::Submit)
                                .on_press(move |st: &mut AppState| {
                                    st.advanced.surface_cal_step = match st.advanced.surface_cal_step {
                                        0 => 1,
                                        1 => 2,
                                        _ => 0,
                                    };
                                })
                                .build(kit)
                                .key("om/diag/surface_cal_btn"),
                        ),
                )
                .child({
                    let accent = kit.c.bg_accent;
                    rune::canvas_with(move |size, _scale| {
                        let (w, h) = (size[0].max(160.0), size[1].max(80.0));
                        let cx_center = w / 2.0;
                        let cy_center = h / 2.0;
                        let a = w * 0.36;
                        let mut pts = Vec::new();
                        let mut t = 0.0_f32;
                        while t <= std::f32::consts::TAU * 1.02 {
                            let denom = 1.0 + t.sin() * t.sin();
                            pts.push([cx_center + (a * t.cos()) / denom, cy_center + (a * t.sin() * t.cos()) / denom]);
                            t += 0.08;
                        }
                        Shape::new().stroke(pts, 2.5, accent)
                    })
                    .key("om/diag/surface_cal/canvas")
                    .w_full()
                    .h(100.0)
                }),
        );

    // 3. Expandable Telemetry & Raw Snapshot Accordion (om/diag/accordion)
    let sniff_content = if s.sniff_lines.is_empty() {
        text("No HID packet traces captured yet. Live capture runs via omctl sniff in a terminal; the in-app inspector does not stream yet.")
            .font(MONO_META)
            .color(kit.c.text_muted)
    } else {
        let lines: Vec<String> = s.sniff_lines.iter().rev().take(12).cloned().collect();
        text(lines.join("\n"))
            .font(MONO_META)
            .color(kit.c.text_base)
    };

    let raw_json = serde_json::to_string_pretty(&ro.values).unwrap_or_else(|_| "{}".into());
    let truncated_json: String = raw_json.lines().take(40).collect::<Vec<_>>().join("\n");

    let accordion = Accordion::new()
        .item(
            AccordionItem::new("HID Reads & Packet Trace (via omctl sniff)")
                .expanded(s.advanced.diag_reads_open)
                .on_toggle(|st: &mut AppState| {
                    st.advanced.diag_reads_open = !st.advanced.diag_reads_open;
                })
                .child(
                    col()
                        .key("om/diag/reads_body")
                        .w_full()
                        .px(8.0)
                        .py(8.0)
                        .child(sniff_content),
                ),
        )
        .item(
            AccordionItem::new("Raw Device Snapshot (JSON)")
                .expanded(s.advanced.diag_raw_open)
                .on_toggle(|st: &mut AppState| {
                    st.advanced.diag_raw_open = !st.advanced.diag_raw_open;
                })
                .child(
                    col()
                        .key("om/diag/raw_body")
                        .w_full()
                        .gap(8.0)
                        .px(8.0)
                        .py(8.0)
                        .child(text(truncated_json).font(MONO_META).color(kit.c.text_base))
                        .child(
                            Button::new("Copy Raw JSON")
                                .variant(ButtonVariant::Ghost)
                                .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                                    if let Some(ro) = st.selected_readout() {
                                        if let Ok(json) = serde_json::to_string_pretty(&ro.values) {
                                            tx.copy(json);
                                            st.push_toast(ToastSeverity::Ok, "Copied raw device JSON");
                                        }
                                    }
                                })
                                .build(kit)
                                .key("om/diag/copy_raw_json"),
                        ),
                ),
        )
        .build(kit)
        .key("om/diag/accordion");

    // Surface calibration only renders when a driver exposes a real calibration
    // control (none in v2 today); kept here so a future ASUS/PixArt driver gets
    // it automatically instead of every mouse showing a fake guide.
    let has_surface_cal = ro.controls.iter().any(|c| c.id.contains("calibrat"));
    let mut root = col()
        .key("om/diag_tab")
        .w_full()
        .gap(14.0)
        .child(details_card);
    if has_surface_cal {
        root = root.child(surface_card_el);
    }
    root.child(accordion)
}

fn detail_row(kit: &Kit, label: &str, val: &str, key: &str) -> El {
    row()
        .key(key)
        .w_full()
        .h(24.0)
        .items_center()
        .child(text(label.to_string()).font(META).color(kit.c.text_muted).w(140.0))
        .child(text(val.to_string()).font(MONO_META).color(kit.c.text_base))
}
