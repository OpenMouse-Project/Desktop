//! Sampler tab (full-size GoXLR only).

use super::*;

pub(super) fn sample_gain(status: &DaemonStatus, name: &str) -> u8 {
    status
        .files
        .samples
        .values()
        .find(|file| file.name == name)
        .or_else(|| status.files.samples.get(name))
        .map_or(100, |file| file.gain_pct)
}

pub(super) fn render_sampler(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let Some(sampler) = ctx.mixer.sampler.as_ref() else { return div().into_any_element() };
    let bank = sampler.active_bank;
    let button = p.sampler_button;
    let slot = sampler.banks.get(&bank).and_then(|b| b.get(&button));
    let samples = slot.map(|s| s.samples.clone()).unwrap_or_default();
    let index = p.sample_index.min(samples.len().saturating_sub(1));
    p.sample_index = index;
    let sample = samples.get(index).cloned();

    let mut page = div().flex().flex_col().gap_3();
    if let Some(progress) = sampler.processing_state.progress {
        page = page.child(div().text_sm().child(trf("Processing sample, {}%", &[&progress.to_string()])));
    }
    if let Some(error) = &sampler.processing_state.last_error {
        page = page.child(
            h_flex()
                .gap_3()
                .items_center()
                .child(div().text_sm().text_color(cx.theme().danger).child(error.clone()))
                .child(p.action("sample-error-dismiss", "Dismiss", false, || acts![GoXLRCommand::ClearSampleProcessError()], cx)),
        );
    }

    let mut controls = row()
        .child(p.radio("bank", "Bank", SampleBank::iter().map(|b| (b, trf("Bank {}", &[&b.to_string()]), false)).collect(), Some(bank),
            |this, b, cx| this.send(acts![GoXLRCommand::SetActiveSamplerBank(b)], cx), cx))
        .child(p.radio("sample-button", "Button", SampleButtons::iter().map(|b| (b, sample_button_label(b).to_string(), false)).collect(), Some(button),
            |this, b, cx| {
                this.sampler_button = b;
                this.sample_index = 0;
                cx.notify();
            }, cx));
    if let Some(slot) = slot {
        let modes = SamplePlaybackMode::iter().map(|m| (m, playback_label(m).to_string(), false)).collect();
        let orders = vec![(SamplePlayOrder::Sequential, tr("In order").to_string(), false), (SamplePlayOrder::Random, tr("Random").to_string(), false)];
        let mut playback = widget("Playback", cx).gap_2();
        if slot.is_playing {
            playback = playback.child(div().text_xs().text_color(cx.theme().primary).child(crate::i18n::t("Playing")));
        }
        if slot.is_recording {
            playback = playback.child(div().text_xs().text_color(cx.theme().danger).child(crate::i18n::t("Recording")));
        }
        playback = playback
            .child(p.action("sample-play-next", "Play next", samples.is_empty(), move || acts![GoXLRCommand::PlayNextSample(bank, button)], cx))
            .child(p.action("sample-stop", "Stop", !slot.is_playing, move || acts![GoXLRCommand::StopSamplePlayback(bank, button)], cx));
        controls = controls
            .child(p.radio("sample-function", "Press behaviour", modes, Some(slot.function),
                move |this, m, cx| this.send(acts![GoXLRCommand::SetSamplerFunction(bank, button, m)], cx), cx))
            .child(p.radio("sample-order", "Order", orders, Some(slot.order),
                move |this, o, cx| this.send(acts![GoXLRCommand::SetSamplerOrder(bank, button, o)], cx), cx))
            .child(playback);
    }
    let sampler_group = p.group("Sampler", None, None, cx).child(controls);

    let mut list = widget("Samples on this button", cx).child(p.list(
        "samples",
        samples.iter().enumerate().map(|(i, s)| (i, s.name.clone(), false)).collect(),
        sample.as_ref().map(|_| index),
        |this, i, cx| {
            this.sample_index = i;
            cx.notify();
        },
        cx,
    ));
    if samples.is_empty() {
        list = list.child(
            div()
                .max_w(px(260.))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::t("No samples on this button. Add one from the library, upload one or record one on the GoXLR.")),
        );
    }
    list = list.child(gx_button("sample-add", "+ Add", false, cx).on_click(cx.listener(|this, _, _, cx| {
        this.sheet = Some(Sheet::AddSample);
        cx.notify();
    })));

    let mut samples_row = row().child(list);
    if let Some(sample) = sample {
        let name = sample.name.clone();
        let gain_name = name.clone();
        let listen = name.clone();
        samples_row = samples_row
            .child(p.vslider(&format!("smp-gain-{name}"), "Gain", sample_gain(ctx.status, &name) as f32, (0.0, 200.0, 1.0), &pct, false,
                move |v| {
                    acts![
                        DaemonRequest::Daemon(openmouse_goxlr::ipc::DaemonCommand::SetSampleGainPct(gain_name.clone(), v as u8)),
                        DaemonRequest::Daemon(openmouse_goxlr::ipc::DaemonCommand::ApplySampleChange),
                    ]
                }, window, cx))
            .child(p.vslider(&format!("smp-{bank}-{button}-{index}-start"), "Start", sample.start_pct.round(), (0.0, 100.0, 1.0), &pct, false,
                move |v| acts![GoXLRCommand::SetSampleStartPercent(bank, button, index, v)], window, cx))
            .child(p.vslider(&format!("smp-{bank}-{button}-{index}-stop"), "End", sample.stop_pct.round(), (0.0, 100.0, 1.0), &pct, false,
                move |v| acts![GoXLRCommand::SetSampleStopPercent(bank, button, index, v)], window, cx))
            .child(
                widget(&name, cx)
                    .gap_2()
                    .child(p.action("sample-play", "Play on the GoXLR", false, move || acts![GoXLRCommand::PlaySampleByIndex(bank, button, index)], cx))
                    .child(gx_button("sample-listen", "Listen here", false, cx).on_click(cx.listener(move |this, _, _, cx| {
                        match openmouse_goxlr::files::sample_path(&listen) {
                            Some(path) => cx.open_with_system(&path),
                            None => this.show_error("That sample is no longer in the library.".into(), cx),
                        }
                    })))
                    .child(p.action("sample-remove", "Remove", false, move || acts![GoXLRCommand::RemoveSampleByIndex(bank, button, index)], cx)),
            );
    }
    page.child(row().child(sampler_group).child(p.group("Samples", None, None, cx).child(samples_row))).into_any_element()
}
