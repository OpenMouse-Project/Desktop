//! Effects tab (full-size GoXLR only).

use super::*;

fn styles<T: IntoEnumIterator + Copy + PartialEq + std::fmt::Display>() -> Vec<(T, String, bool)> {
    T::iter().map(|s| (s, words(s), false)).collect()
}

pub(super) fn preset_name(effects: &openmouse_goxlr::ipc::Effects, preset: EffectBankPresets) -> String {
    effects
        .preset_names
        .get(&preset)
        .filter(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Preset {}", index_of(preset) + 1))
}

pub(super) fn render_effects(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let Some(effects) = ctx.mixer.effects.as_ref() else { return div().into_any_element() };
    let fx = &effects.current;
    let (reverb, echo, pitch, gender, megaphone, robot, hard_tune) =
        (&fx.reverb, &fx.echo, &fx.pitch, &fx.gender, &fx.megaphone, &fx.robot, &fx.hard_tune);

    let presets = p
        .group("Presets", None, None, cx)
        .child(
            row()
                .child(p.radio("preset", "Active preset",
                    EffectBankPresets::iter().map(|preset| (preset, preset_name(effects, preset), false)).collect(),
                    Some(effects.active_preset), |this, preset, cx| this.send(acts![GoXLRCommand::SetActiveEffectPreset(preset)], cx), cx))
                .child(
                    widget("Enabled", cx)
                        .gap_2()
                        .child(p.check("fx-on", "Effects", effects.is_enabled, |this, on, cx| this.send(acts![GoXLRCommand::SetFXEnabled(on)], cx), cx))
                        .child(p.check("mg-on", "Megaphone", megaphone.is_enabled, |this, on, cx| this.send(acts![GoXLRCommand::SetMegaphoneEnabled(on)], cx), cx))
                        .child(p.check("rb-on", "Robot", robot.is_enabled, |this, on, cx| this.send(acts![GoXLRCommand::SetRobotEnabled(on)], cx), cx))
                        .child(p.check("ht-on", "Hard tune", hard_tune.is_enabled, |this, on, cx| this.send(acts![GoXLRCommand::SetHardTuneEnabled(on)], cx), cx)),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .child(gx_button("preset-load", "Load from library", false, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.sheet = Some(Sheet::PresetLibrary);
                    cx.notify();
                })))
                .child(gx_button("preset-rename", "Rename", false, cx).on_click(cx.listener(|this, _, _, cx| {
                    this.sheet = Some(Sheet::PresetRename);
                    cx.notify();
                })))
                .child(p.action("preset-save", "Save", false, || acts![GoXLRCommand::SaveActivePreset()], cx)),
        );

    let open = |p: &GoxlrPanel, name| p.is_open(name);

    // Reverb.
    let mut reverb_row = h_flex().gap_1().items_start()
        .child(p.radio("rv-style", "Style", styles::<ReverbStyle>(), Some(reverb.style), |this, s, cx| this.send(acts![GoXLRCommand::SetReverbStyle(s)], cx), cx))
        .child(p.vslider("rv-amount", "Amount", reverb.amount as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetReverbAmount(v as u8)], window, cx));
    if open(p, "reverb") {
        reverb_row = reverb_row
            .child(p.vslider("rv-decay", "Decay", reverb.decay as f32, (10.0, 20000.0, 10.0), &ms, false, |v| acts![GoXLRCommand::SetReverbDecay(v as u16)], window, cx))
            .child(p.vslider("rv-early", "Early level", reverb.early_level as f32, (-25.0, 0.0, 1.0), &db, false, |v| acts![GoXLRCommand::SetReverbEarlyLevel(v as i8)], window, cx))
            .child(p.vslider("rv-tail", "Tail level", reverb.tail_level as f32, (-25.0, 0.0, 1.0), &db, false, |v| acts![GoXLRCommand::SetReverbTailLevel(v as i8)], window, cx))
            .child(p.vslider("rv-predelay", "Pre-delay", reverb.pre_delay as f32, (0.0, 100.0, 1.0), &ms, false, |v| acts![GoXLRCommand::SetReverbPreDelay(v as u8)], window, cx))
            .child(p.vslider("rv-lo", "Low color", reverb.lo_colour as f32, (-50.0, 50.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbLowColour(v as i8)], window, cx))
            .child(p.vslider("rv-hi", "High color", reverb.hi_colour as f32, (-50.0, 50.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbHighColour(v as i8)], window, cx))
            .child(p.vslider("rv-hif", "High factor", reverb.hi_factor as f32, (-25.0, 25.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbHighFactor(v as i8)], window, cx))
            .child(p.vslider("rv-diffuse", "Diffusion", reverb.diffuse as f32, (-50.0, 50.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbDiffuse(v as i8)], window, cx))
            .child(p.vslider("rv-modspeed", "Mod speed", reverb.mod_speed as f32, (-25.0, 25.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbModSpeed(v as i8)], window, cx))
            .child(p.vslider("rv-moddepth", "Mod depth", reverb.mod_depth as f32, (-25.0, 25.0, 1.0), &signed, false, |v| acts![GoXLRCommand::SetReverbModDepth(v as i8)], window, cx));
    }
    let reverb_group = p.group("Reverb", Some("reverb"), None, cx).child(reverb_row);

    // Echo.
    let slap = echo.style == EchoStyle::ClassicSlap;
    let mut echo_row = h_flex().gap_1().items_start()
        .child(p.radio("ec-style", "Style", styles::<EchoStyle>(), Some(echo.style), |this, s, cx| this.send(acts![GoXLRCommand::SetEchoStyle(s)], cx), cx))
        .child(p.vslider("ec-amount", "Amount", echo.amount as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoAmount(v as u8)], window, cx));
    if open(p, "echo") {
        echo_row = echo_row
            .child(p.vslider("ec-feedback", "Feedback", echo.feedback as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoFeedback(v as u8)], window, cx))
            .child(p.vslider("ec-tempo", "Tempo", echo.tempo as f32, (45.0, 300.0, 1.0), &|v| format!("{} BPM", v.round()), slap, |v| acts![GoXLRCommand::SetEchoTempo(v as u16)], window, cx))
            .child(p.vslider("ec-dl", "Delay left", echo.delay_left as f32, (0.0, 2500.0, 1.0), &ms, !slap, |v| acts![GoXLRCommand::SetEchoDelayLeft(v as u16)], window, cx))
            .child(p.vslider("ec-dr", "Delay right", echo.delay_right as f32, (0.0, 2500.0, 1.0), &ms, !slap, |v| acts![GoXLRCommand::SetEchoDelayRight(v as u16)], window, cx))
            .child(p.vslider("ec-fl", "Feedback left", echo.feedback_left as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoFeedbackLeft(v as u8)], window, cx))
            .child(p.vslider("ec-lr", "Cross L to R", echo.feedback_xfb_l_to_r as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoFeedbackXFBLtoR(v as u8)], window, cx))
            .child(p.vslider("ec-fr", "Feedback right", echo.feedback_right as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoFeedbackRight(v as u8)], window, cx))
            .child(p.vslider("ec-rl", "Cross R to L", echo.feedback_xfb_r_to_l as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetEchoFeedbackXFBRtoL(v as u8)], window, cx));
    }
    let echo_group = p.group("Echo", Some("echo"), None, cx).child(echo_row);

    // Pitch.
    let (pitch_knob, semitone) = pitch_range(pitch.style, hard_tune.is_enabled);
    let mut pitch_row = h_flex().gap_1().items_start()
        .child(p.radio("pitch-style", "Style", styles::<PitchStyle>(), Some(pitch.style), |this, s, cx| this.send(acts![GoXLRCommand::SetPitchStyle(s)], cx), cx))
        .child(p.vslider("pitch-amount", "Semitones", pitch.amount as f32, pitch_knob, &move |v| signed(v * semitone), false,
            |v| acts![GoXLRCommand::SetPitchAmount(v as i8)], window, cx));
    if open(p, "pitch") {
        pitch_row = pitch_row.child(p.vslider("pitch-character", "Character", pitch.character as f32, (0.0, 100.0, 1.0), &pct, false,
            |v| acts![GoXLRCommand::SetPitchCharacter(v as u8)], window, cx));
    }
    let pitch_group = p.group("Pitch", Some("pitch"), None, cx).child(pitch_row);

    // Gender.
    let gender_max = gender_range(gender.style);
    let gender_group = p.group("Gender", None, None, cx).child(
        h_flex().gap_1().items_start()
            .child(p.radio("gender-style", "Style", styles::<GenderStyle>(), Some(gender.style), |this, s, cx| this.send(acts![GoXLRCommand::SetGenderStyle(s)], cx), cx))
            .child(p.vslider("gender-amount", "Amount", gender.amount as f32, (-gender_max, gender_max, 1.0), &signed, false,
                |v| acts![GoXLRCommand::SetGenderAmount(v as i8)], window, cx)),
    );

    // Megaphone.
    let mut mega_row = h_flex().gap_1().items_start()
        .child(p.radio("mg-style", "Style", styles::<MegaphoneStyle>(), Some(megaphone.style), |this, s, cx| this.send(acts![GoXLRCommand::SetMegaphoneStyle(s)], cx), cx));
    if open(p, "megaphone") {
        mega_row = mega_row
            .child(p.vslider("mg-amount", "Amount", megaphone.amount as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetMegaphoneAmount(v as u8)], window, cx))
            .child(p.vslider("mg-gain", "Post gain", megaphone.post_gain as f32, (-20.0, 20.0, 1.0), &db, false, |v| acts![GoXLRCommand::SetMegaphonePostGain(v as i8)], window, cx));
    }
    let mega_group = p.group("Megaphone", Some("megaphone"), None, cx).child(mega_row);

    // Robot.
    let robot_styles = RobotStyle::iter().enumerate().map(|(i, s)| (s, format!("Robot {}", i + 1), false)).collect();
    let mut robot_row = h_flex().gap_1().items_start()
        .child(p.radio("rb-style", "Style", robot_styles, Some(robot.style), |this, s, cx| this.send(acts![GoXLRCommand::SetRobotStyle(s)], cx), cx));
    if open(p, "robot") {
        let bands = [
            (RobotRange::Low, "Low", robot.low_gain, robot.low_freq, robot.low_width),
            (RobotRange::Medium, "Mid", robot.mid_gain, robot.mid_freq, robot.mid_width),
            (RobotRange::High, "High", robot.high_gain, robot.high_freq, robot.high_width),
        ];
        for (range, name, gain, freq, width) in bands {
            let (fmin, fmax) = robot_freq(range);
            let band = widget(name, cx).child(
                h_flex()
                    .child(p.vslider(&format!("rb-{name}-gain"), "Gain", gain as f32, (-12.0, 12.0, 1.0), &db, false,
                        move |v| acts![GoXLRCommand::SetRobotGain(range, v as i8)], window, cx))
                    .child(p.vslider(&format!("rb-{name}-freq"), "Frequency", freq as f32, (fmin, fmax, 1.0), &move |v| robot_hz(range, v), false,
                        move |v| acts![GoXLRCommand::SetRobotFreq(range, v as u8)], window, cx))
                    .child(p.vslider(&format!("rb-{name}-width"), "Width", width as f32, (0.0, (ROBOT_WIDTHS.len() - 1) as f32, 1.0),
                        &|v| ROBOT_WIDTHS.get(v.round() as usize).map_or("-".into(), |w| w.to_string()), false,
                        move |v| acts![GoXLRCommand::SetRobotWidth(range, v as u8)], window, cx)),
            );
            robot_row = robot_row.child(band);
        }
        robot_row = robot_row
            .child(p.vslider("rb-wave", "Waveform", robot.waveform as f32, (0.0, 2.0, 1.0), &|v| (v.round() + 1.0).to_string(), false, |v| acts![GoXLRCommand::SetRobotWaveform(v as u8)], window, cx))
            .child(p.vslider("rb-pulse", "Pulse width", robot.pulse_width as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetRobotPulseWidth(v as u8)], window, cx))
            .child(p.vslider("rb-threshold", "Threshold", robot.threshold as f32, (-36.0, 0.0, 1.0), &db, false, |v| acts![GoXLRCommand::SetRobotThreshold(v as i8)], window, cx))
            .child(p.vslider("rb-dry", "Dry mix", robot.dry_mix as f32, (-36.0, 0.0, 1.0), &db, false, |v| acts![GoXLRCommand::SetRobotDryMix(v as i8)], window, cx));
    }
    let robot_group = p.group("Robot", Some("robot"), None, cx).child(robot_row);

    // Hard tune.
    let sources = HardTuneSource::iter()
        .map(|s| (s, if s == HardTuneSource::All { "All".to_string() } else { words(s) }, false))
        .collect();
    let mut ht_row = h_flex().gap_1().items_start()
        .child(p.radio("ht-style", "Style", styles::<HardTuneStyle>(), Some(hard_tune.style), |this, s, cx| this.send(acts![GoXLRCommand::SetHardTuneStyle(s)], cx), cx));
    if open(p, "hardtune") {
        ht_row = ht_row
            .child(p.vslider("ht-amount", "Amount", hard_tune.amount as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetHardTuneAmount(v as u8)], window, cx))
            .child(p.vslider("ht-rate", "Rate", hard_tune.rate as f32, (0.0, 100.0, 1.0), &pct, false, |v| acts![GoXLRCommand::SetHardTuneRate(v as u8)], window, cx))
            .child(p.vslider("ht-window", "Window", hard_tune.window as f32, (0.0, 600.0, 1.0), &ms, false, |v| acts![GoXLRCommand::SetHardTuneWindow(v as u16)], window, cx));
    }
    ht_row = ht_row.child(p.radio("ht-source", "Source", sources, Some(hard_tune.source), |this, s, cx| this.send(acts![GoXLRCommand::SetHardTuneSource(s)], cx), cx));
    let ht_group = p.group("Hard tune", Some("hardtune"), None, cx).child(ht_row);

    row()
        .child(presets)
        .child(reverb_group)
        .child(echo_group)
        .child(pitch_group)
        .child(gender_group)
        .child(mega_group)
        .child(robot_group)
        .child(ht_group)
        .into_any_element()
}
