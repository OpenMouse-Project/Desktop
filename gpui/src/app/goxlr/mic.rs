//! Microphone tab: gate, equaliser, compressor and extras, plus the meter.

use super::*;

const METER_FLOOR_DB: f64 = -72.0;
/// Above this the level shows yellow (loud), above `CLIP_DB` red.
const LOUD_DB: f64 = -18.0;
const CLIP_DB: f64 = -6.0;

/// Live input level as a vertical bar, with the gate threshold marked.
pub(super) fn meter(level: Option<f64>, threshold: Option<f32>, cx: &App) -> AnyElement {
    let fg = cx.theme().foreground;
    let primary = cx.theme().primary;
    let shown = level.map(|l| l.clamp(METER_FLOOR_DB, 0.0));
    let at = |value: f64| ((value - METER_FLOOR_DB) / -METER_FLOOR_DB) as f32;
    let height = 110.0;
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .w(px(76.))
        .flex_none()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Input level"))
        .child(
            div()
                .relative()
                .w(px(10.))
                .h(px(height))
                .rounded_full()
                .bg(Hsla { a: 0.1, ..fg })
                .rounded_full()
                .overflow_hidden()
                // Normal in the accent, loud in yellow, near clipping in red.
                .children(
                    [(METER_FLOOR_DB, LOUD_DB, primary), (LOUD_DB, CLIP_DB, cx.theme().warning), (CLIP_DB, 0.0, cx.theme().danger)]
                        .into_iter()
                        .filter_map(|(from, to, colour)| {
                            let level = shown?;
                            (level > from).then(|| {
                                div()
                                    .absolute()
                                    .left_0()
                                    .w_full()
                                    .bg(colour)
                                    .bottom(px(height * at(from)))
                                    .h(px(height * (at(level.min(to)) - at(from))))
                            })
                        }),
                )
                .children(threshold.map(|t| {
                    div().absolute().left(px(-4.)).w(px(18.)).h(px(2.)).bg(cx.theme().danger).bottom(px(height * at(t as f64)))
                })),
        )
        .child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .bg(Hsla { a: 0.06, ..fg })
                .text_xs()
                .child(shown.map_or("-".to_string(), |l| db(l as f32))),
        )
        .into_any_element()
}

fn display_toggle(id: &'static str, component: DisplayModeComponents, advanced: bool, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    gx_button(id, if advanced { "Less" } else { "Advanced" }, false, cx)
        .on_click(cx.listener(move |this, _, _, cx| {
            let next = if advanced { DisplayMode::Simple } else { DisplayMode::Advanced };
            this.send(acts![GoXLRCommand::SetElementDisplayMode(component, next)], cx)
        }))
        .into_any_element()
}

fn index_format(table: &'static [u16], unit: fn(f32) -> String) -> impl Fn(f32) -> String {
    move |index| table.get(index.round() as usize).map_or("-".to_string(), |v| unit(*v as f32))
}

pub(super) fn render_mic(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let mixer = ctx.mixer;
    let mic = &mixer.mic_status;
    let display = &mixer.settings.display;
    let gate = &mic.noise_gate;
    let comp = &mic.compressor;
    let mini = ctx.mini;

    let profiles = p.group("Microphone profile", None, None, cx).child(system::profile_manager(p, ctx, true, window, cx));

    // Noise gate.
    let gate_advanced = display.gate == DisplayMode::Advanced;
    let gate_end = h_flex()
        .gap_2()
        .child(p.check("gate-on", "Enabled", gate.enabled, |this, on, cx| this.send(acts![GoXLRCommand::SetGateActive(on)], cx), cx))
        .child(display_toggle("gate-mode", DisplayModeComponents::NoiseGate, gate_advanced, cx))
        .into_any_element();
    let mut gate_row = h_flex().gap_1().items_start();
    gate_row = gate_row.child(p.vslider("gate-threshold", "Threshold", gate.threshold as f32, (-59.0, 0.0, 1.0), &db, false,
        |v| acts![GoXLRCommand::SetGateThreshold(v as i8)], window, cx));
    gate_row = gate_row.child(meter(p.mic_level, Some(gate.threshold as f32), cx));
    if gate_advanced {
        let last = (GATE_TIMES_MS.len() - 1) as f32;
        gate_row = gate_row
            .child(p.vslider("gate-attenuation", "Attenuation", gate.attenuation as f32, (0.0, 100.0, 1.0), &pct, false,
                |v| acts![GoXLRCommand::SetGateAttenuation(v as u8)], window, cx))
            .child(p.vslider("gate-attack", "Attack", index_of(gate.attack) as f32, (0.0, last, 1.0), &index_format(&GATE_TIMES_MS, ms), false,
                |v| nth::<GateTimes>(v).map(|t| acts![GoXLRCommand::SetGateAttack(t)]).unwrap_or_default(), window, cx))
            .child(p.vslider("gate-release", "Release", index_of(gate.release) as f32, (0.0, last, 1.0), &index_format(&GATE_TIMES_MS, ms), false,
                |v| nth::<GateTimes>(v).map(|t| acts![GoXLRCommand::SetGateRelease(t)]).unwrap_or_default(), window, cx));
    }
    let gate_group = p.group("Noise gate", None, Some(gate_end), cx).child(gate_row);

    // Equaliser.
    let eq_advanced = display.equaliser == DisplayMode::Advanced;
    let fine = display.equaliser_fine == DisplayMode::Advanced;
    let mut eq_end = h_flex().gap_2();
    if eq_advanced {
        eq_end = eq_end.child(p.check("eq-fine", "Fine tune", fine, |this, on, cx| {
            let mode = if on { DisplayMode::Advanced } else { DisplayMode::Simple };
            this.send(acts![GoXLRCommand::SetElementDisplayMode(DisplayModeComponents::EqFineTune, mode)], cx)
        }, cx));
    }
    eq_end = eq_end.child(display_toggle("eq-mode", DisplayModeComponents::Equaliser, eq_advanced, cx));
    let mut eq_row = h_flex().gap_1().items_start();
    let eq_range = (-9.0, 9.0, 1.0);
    if mini {
        let bands: Vec<MiniEqFrequencies> = MiniEqFrequencies::iter().collect();
        let gain = |b: &MiniEqFrequencies| mic.equaliser_mini.gain.get(b).copied().unwrap_or(0) as f32;
        if eq_advanced {
            for band in bands.iter().copied() {
                let mut column = div().flex().flex_col().items_center().gap_1();
                if fine {
                    let freq = mic.equaliser_mini.frequency.get(&band).copied().unwrap_or(0.0);
                    column = column.child(div().w(px(76.)).child(p.hslider(&format!("eqf-{band}"), freq, eq_freq_range_mini(band), &hz, false,
                        move |v| acts![GoXLRCommand::SetEqMiniFreq(band, v)], window, cx)));
                }
                column = column.child(p.vslider(&format!("eq-{band}"), &band_label(band), gain(&band), eq_range, &db, false,
                    move |v| acts![GoXLRCommand::SetEqMiniGain(band, v as i8)], window, cx));
                eq_row = eq_row.child(column);
            }
        } else {
            for (group, name) in [(0..2, "Bass"), (2..4, "Mid"), (4..6, "Treble")] {
                let members: Vec<MiniEqFrequencies> = bands[group].to_vec();
                let average = members.iter().map(gain).sum::<f32>() / members.len() as f32;
                eq_row = eq_row.child(p.vslider(&format!("eq-group-{name}"), name, average.round(), eq_range, &db, false,
                    move |v| members.iter().map(|b| Act::from(GoXLRCommand::SetEqMiniGain(*b, v as i8))).collect(), window, cx));
            }
        }
    } else {
        let bands: Vec<EqFrequencies> = EqFrequencies::iter().collect();
        let gain = |b: &EqFrequencies| mic.equaliser.gain.get(b).copied().unwrap_or(0) as f32;
        if eq_advanced {
            for (index, band) in bands.iter().copied().enumerate() {
                let mut column = div().flex().flex_col().items_center().gap_1();
                if fine {
                    let freq = mic.equaliser.frequency.get(&band).copied().unwrap_or(0.0);
                    column = column.child(div().w(px(76.)).child(p.hslider(&format!("eqf-{band}"), freq, eq_freq_range_full(index), &hz, false,
                        move |v| acts![GoXLRCommand::SetEqFreq(band, v)], window, cx)));
                }
                column = column.child(p.vslider(&format!("eq-{band}"), &band_label(band), gain(&band), eq_range, &db, false,
                    move |v| acts![GoXLRCommand::SetEqGain(band, v as i8)], window, cx));
                eq_row = eq_row.child(column);
            }
        } else {
            for (group, name) in [(0..4, "Bass"), (4..7, "Mid"), (7..10, "Treble")] {
                let members: Vec<EqFrequencies> = bands[group].to_vec();
                let average = members.iter().map(gain).sum::<f32>() / members.len() as f32;
                eq_row = eq_row.child(p.vslider(&format!("eq-group-{name}"), name, average.round(), eq_range, &db, false,
                    move |v| members.iter().map(|b| Act::from(GoXLRCommand::SetEqGain(*b, v as i8))).collect(), window, cx));
            }
        }
    }
    let eq_group = p.group("Equalizer", None, Some(eq_end.into_any_element()), cx).child(eq_row);

    // Compressor.
    let comp_advanced = display.compressor == DisplayMode::Advanced;
    let comp_end = display_toggle("comp-mode", DisplayModeComponents::Compressor, comp_advanced, cx);
    let mut comp_row = h_flex().gap_1().items_start();
    if comp_advanced {
        let ratio = |i: f32| COMPRESSOR_RATIOS.get(i.round() as usize).map_or("-".to_string(), |r| format!("{r}:1"));
        comp_row = comp_row
            .child(p.vslider("comp-threshold", "Threshold", comp.threshold as f32, (-40.0, 0.0, 1.0), &db, false,
                |v| acts![GoXLRCommand::SetCompressorThreshold(v as i8)], window, cx))
            .child(p.vslider("comp-ratio", "Ratio", index_of(comp.ratio) as f32, (0.0, (COMPRESSOR_RATIOS.len() - 1) as f32, 1.0), &ratio, false,
                |v| nth::<CompressorRatio>(v).map(|r| acts![GoXLRCommand::SetCompressorRatio(r)]).unwrap_or_default(), window, cx))
            .child(p.vslider("comp-attack", "Attack", index_of(comp.attack) as f32, (0.0, (COMPRESSOR_ATTACK_MS.len() - 1) as f32, 1.0),
                &index_format(&COMPRESSOR_ATTACK_MS, ms), false,
                |v| nth::<CompressorAttackTime>(v).map(|t| acts![GoXLRCommand::SetCompressorAttack(t)]).unwrap_or_default(), window, cx))
            .child(p.vslider("comp-release", "Release", index_of(comp.release) as f32, (0.0, (COMPRESSOR_RELEASE_MS.len() - 1) as f32, 1.0),
                &index_format(&COMPRESSOR_RELEASE_MS, ms), false,
                |v| nth::<CompressorReleaseTime>(v).map(|t| acts![GoXLRCommand::SetCompressorReleaseTime(t)]).unwrap_or_default(), window, cx))
            .child(p.vslider("comp-makeup", "Makeup gain", comp.makeup_gain as f32, (-6.0, 24.0, 1.0), &db, false,
                |v| acts![GoXLRCommand::SetCompressorMakeupGain(v as i8)], window, cx));
    } else {
        comp_row = comp_row.child(p.vslider("comp-amount", "Amount", compressor_amount(comp.threshold), (0.0, 100.0, 1.0), &pct, false,
            |v| {
                let (threshold, makeup) = compressor_amount_values(v);
                acts![GoXLRCommand::SetCompressorThreshold(threshold), GoXLRCommand::SetCompressorMakeupGain(makeup)]
            }, window, cx));
    }
    let comp_group = p.group("Compressor", None, Some(comp_end), cx).child(comp_row);

    // Extras.
    let mut extras_row = h_flex().gap_1().items_start();
    if !mini {
        extras_row = extras_row.child(p.vslider("deess", "De-esser", mixer.levels.deess as f32, (0.0, 100.0, 1.0), &pct, false,
            |v| acts![GoXLRCommand::SetDeeser(v as u8)], window, cx));
    }
    extras_row = extras_row.child(p.vslider("bleep", "Bleep volume", mixer.levels.bleep as f32, (-36.0, 0.0, 1.0), &db, false,
        |v| acts![GoXLRCommand::SetSwearButtonVolume(v as i8)], window, cx));
    let setup = gx_button("mic-setup", "Microphone setup", false, cx)
        .on_click(cx.listener(|this, _, _, cx| {
            this.sheet = Some(Sheet::MicSetup);
            cx.notify();
        }))
        .into_any_element();
    let extras = p.group("Extras", None, Some(setup), cx).child(extras_row);

    row().child(profiles.w(px(280.))).child(gate_group).child(eq_group).child(comp_group).child(extras).into_any_element()
}

/// Microphone type, gain and live level: the utility's mic setup window.
pub(super) fn render_mic_setup(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let mic = &ctx.mixer.mic_status;
    let phantom = if ctx.mini { 24 } else { 48 };
    let mic_type = mic.mic_type;
    let options = MicrophoneType::iter()
        .map(|t| {
            let label = match t {
                MicrophoneType::Dynamic => "XLR".to_string(),
                MicrophoneType::Condenser => format!("XLR with {phantom} V phantom power"),
                MicrophoneType::Jack => "3.5 mm jack".to_string(),
            };
            (t, label, false)
        })
        .collect();
    row()
        .child(p.radio("mic-type", "Microphone type", options, Some(mic_type), |this, t, cx| this.send(acts![GoXLRCommand::SetMicrophoneType(t)], cx), cx).w(px(250.)))
        .child(p.vslider(&format!("gain-{mic_type}"), "Gain", mic.mic_gains[mic_type] as f32, (0.0, 72.0, 1.0), &db, false,
            move |v| acts![GoXLRCommand::SetMicrophoneGain(mic_type, v as u16)], window, cx))
        .child(meter(p.mic_level, None, cx))
}
