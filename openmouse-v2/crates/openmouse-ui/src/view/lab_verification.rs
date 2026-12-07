use crate::state::AppState;
use crate::state_extras::ToastSeverity;
use crate::theme::{META, TITLE};
use crate::view::widgets;
use openmouse_core::{HardwareTestPhase, StageOutcome, Verdict};
use rune::{El, col, row, text};
use rune_kit::{BadgeVariant, Button, ButtonVariant, Kit};

pub fn view(s: &AppState, kit: &Kit) -> El {
    let ht = &s.hardware_test;
    let mut root = col()
        .key("om/lab/verification")
        .w_full()
        .min_w(0.0)
        .gap(12.0);

    match &ht.phase {
        HardwareTestPhase::Idle => {
            let desc = "Connect a supported mouse or keyboard to run automated read-back, brand checks, 5s polling stability, and safe write-verify-restore verification.";
            let callout = widgets::callout_box(
                kit,
                rune_kit::CalloutVariant::Info,
                "Driver Verification Suite",
                desc,
                "om/lab/verify_idle_callout",
            );
            let disabled_btn = Button::new("Start Verification Test")
                .variant(ButtonVariant::Submit)
                .disabled(true)
                .build(kit)
                .key("om/lab/verify_start_disabled");

            root = root
                .child(callout)
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .child(disabled_btn),
                );
        }
        HardwareTestPhase::Ready { device_key, device_name } => {
            let dk = device_key.clone();
            let dn = device_name.clone();
            let start_btn = Button::new("Start Verification Test")
                .variant(ButtonVariant::Submit)
                .on_press(move |st: &mut AppState| {
                    st.start_hardware_test();
                })
                .build(kit)
                .key("om/lab/verify_start");

            let mut stages_col = col().w_full().gap(6.0);
            for (i, &stage) in openmouse_core::TestStageId::ALL.iter().enumerate() {
                let badge = widgets::badge_pill(kit, "Pending", BadgeVariant::Neutral, true, &format!("om/lab/verify_ready_badge_{i}"));
                let row_el = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(text(stage.title()).font(META).color(kit.c.text_muted))
                    .child(badge);
                stages_col = stages_col.child(row_el);
            }

            let info_card = crate::view::surface_card(kit)
                .key("om/lab/verify_ready_info")
                .child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(text(format!("Connected Device: {dn} ({dk})")).font(TITLE).color(kit.c.text_base))
                        .child(text("5-Stage verification preview ready.").font(META).color(kit.c.text_muted))
                        .child(stages_col),
                );

            root = root
                .child(info_card)
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .child(start_btn),
                );
        }
        HardwareTestPhase::Running { device_name, progress, results, .. } => {
            let dn = device_name.clone();
            let prog = *progress;
            let sample_tick = s.sample_tick;
            let abort_btn = crate::view::danger_button(
                kit,
                "Abort Test",
                "om/lab/verify_abort",
                false,
                move |st: &mut AppState| {
                    st.hardware_test.abort("Aborted by user", env!("CARGO_PKG_VERSION"), sample_tick);
                },
            );

            let prog_bar = widgets::progress_bar(kit, Some(prog), "Verification progress", "om/lab/verify_progress");

            let mut stages_col = col().w_full().gap(6.0);
            for (i, rec) in results.iter().enumerate() {
                let (badge_label, badge_variant) = match rec.outcome {
                    StageOutcome::Pending => ("Pending", BadgeVariant::Neutral),
                    StageOutcome::Running => ("Running", BadgeVariant::Accent),
                    StageOutcome::Pass => ("Pass", BadgeVariant::Success),
                    StageOutcome::Fail => ("Fail", BadgeVariant::Danger),
                    StageOutcome::Skipped => ("Skipped", BadgeVariant::Warning),
                };
                let badge = widgets::badge_pill(kit, badge_label, badge_variant, true, &format!("om/lab/verify_run_badge_{i}"));
                let detail_txt = if rec.detail.is_empty() { rec.stage.title().to_string() } else { rec.detail.clone() };

                let row_el = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        col()
                            .gap(2.0)
                            .child(text(rec.stage.title()).font(META).color(kit.c.text_base))
                            .child(text(detail_txt).font(META).color(kit.c.text_muted)),
                    )
                    .child(badge);
                stages_col = stages_col.child(row_el);
            }

            let running_card = crate::view::surface_card(kit)
                .key("om/lab/verify_running_card")
                .child(
                    col()
                        .w_full()
                        .gap(10.0)
                        .child(text(format!("Running Test on {dn}")).font(TITLE).color(kit.c.text_base))
                        .child(prog_bar)
                        .child(stages_col),
                );

            root = root
                .child(running_card)
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .child(abort_btn),
                );
        }
        HardwareTestPhase::Completed(rep) => {
            let r = rep.clone();
            let (verdict_label, verdict_var) = match r.verdict {
                Verdict::Pass => ("PASS", BadgeVariant::Success),
                Verdict::Fail => ("FAIL", BadgeVariant::Danger),
                Verdict::Incomplete => ("INCOMPLETE", BadgeVariant::Warning),
            };
            let verdict_badge = widgets::badge_pill(kit, verdict_label, verdict_var, true, "om/lab/verify_verdict_badge");
            let cross_label = if r.supported_listed { "Supported" } else { "Generic" };
            let cross_var = if r.supported_listed { BadgeVariant::Success } else { BadgeVariant::Neutral };
            let cross_badge = widgets::badge_pill(kit, cross_label, cross_var, true, "om/lab/verify_cross_badge");

            let metrics_strip = row()
                .w_full()
                .gap(16.0)
                .items_center()
                .child(text(format!("Avg: {:.1} Hz", r.polling.avg_hz)).font(META).color(kit.c.text_muted))
                .child(text(format!("Stability: {:.1}%", r.polling.stability_pct)).font(META).color(kit.c.text_muted))
                .child(text(format!("Jitter: {:.2} ms", r.polling.jitter_ms)).font(META).color(kit.c.text_muted))
                .child(text(format!("Dropouts: {}", r.polling.dropouts)).font(META).color(kit.c.text_muted));

            let mut stages_col = col().w_full().gap(6.0);
            for (i, rec) in r.results.iter().enumerate() {
                let (badge_label, badge_variant) = match rec.outcome {
                    StageOutcome::Pending => ("Pending", BadgeVariant::Neutral),
                    StageOutcome::Running => ("Running", BadgeVariant::Accent),
                    StageOutcome::Pass => ("Pass", BadgeVariant::Success),
                    StageOutcome::Fail => ("Fail", BadgeVariant::Danger),
                    StageOutcome::Skipped => ("Skipped", BadgeVariant::Warning),
                };
                let badge = widgets::badge_pill(kit, badge_label, badge_variant, true, &format!("om/lab/verify_comp_badge_{i}"));
                let row_el = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        col()
                            .gap(2.0)
                            .child(text(rec.stage.title()).font(META).color(kit.c.text_base))
                            .child(text(format!("{} ({} ms)", rec.detail, rec.elapsed_ms)).font(META).color(kit.c.text_muted)),
                    )
                    .child(badge);
                stages_col = stages_col.child(row_el);
            }

            let copy_btn = Button::new("Copy Report JSON")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(move |st: &mut AppState, tx: &mut rune::Tx| {
                    if let Some(json) = st.hardware_test.export_json() {
                        tx.copy(json);
                        st.push_toast(ToastSeverity::Ok, "Verification report JSON copied");
                    }
                })
                .build(kit)
                .key("om/lab/verify_copy");

            let save_btn = Button::new("Save Report (.json)")
                .variant(ButtonVariant::Ghost)
                .on_press(move |st: &mut AppState| {
                    if let Some(json) = st.hardware_test.export_json() {
                        let path = openmouse_core::settings::config_base_dir().join("openmouse/verification-report.json");
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if std::fs::write(&path, json).is_ok() {
                            st.push_toast(ToastSeverity::Ok, format!("Saved {}", path.display()));
                        } else {
                            st.push_toast(ToastSeverity::Bad, "Failed to save verification report");
                        }
                    }
                })
                .build(kit)
                .key("om/lab/verify_save");

            let reset_btn = Button::new("Run Again")
                .variant(ButtonVariant::Submit)
                .on_press(move |st: &mut AppState| {
                    let dev = st.selected_display_readout().map(|(ro, _)| (ro.key.as_str().to_string(), ro.name.clone()));
                    if let Some((k, n)) = dev {
                        st.hardware_test.reset(Some((&k, &n)));
                    } else {
                        st.hardware_test.reset(None);
                    }
                })
                .build(kit)
                .key("om/lab/verify_reset");

            let completed_card = crate::view::surface_card(kit)
                .key("om/lab/verify_completed_card")
                .child(
                    col()
                        .w_full()
                        .gap(12.0)
                        .child(
                            row()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(text(format!("Verification Report: {} ({})", r.device_name, r.device_key)).font(TITLE).color(kit.c.text_base))
                                .child(
                                    row()
                                        .gap(8.0)
                                        .items_center()
                                        .child(verdict_badge)
                                        .child(cross_badge),
                                ),
                        )
                        .child(text(format!("Duration: {} ms | Build: {}", r.duration_ms, r.build_version)).font(META).color(kit.c.text_muted))
                        .child(metrics_strip)
                        .child(stages_col),
                );

            root = root
                .child(completed_card)
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(8.0)
                        .child(copy_btn)
                        .child(save_btn)
                        .child(reset_btn),
                );
        }
    }

    root
}
