//! Lighting tab: global colours and animation, faders and scribbles, buttons,
//! encoders and sampler banks.

use super::*;

const SAMPLE_PADS: [GxButton; 5] =
    [GxButton::SamplerTopLeft, GxButton::SamplerTopRight, GxButton::SamplerBottomLeft, GxButton::SamplerBottomRight, GxButton::SamplerClear];
const EFFECT_TYPES: [GxButton; 4] = [GxButton::EffectFx, GxButton::EffectMegaphone, GxButton::EffectRobot, GxButton::EffectHardTune];
const PRESET_BUTTONS: [GxButton; 6] =
    [GxButton::EffectSelect1, GxButton::EffectSelect2, GxButton::EffectSelect3, GxButton::EffectSelect4, GxButton::EffectSelect5, GxButton::EffectSelect6];
const FADER_MUTES: [GxButton; 4] = [GxButton::Fader1Mute, GxButton::Fader2Mute, GxButton::Fader3Mute, GxButton::Fader4Mute];
const SCRIBBLES: [SimpleColourTargets; 4] =
    [SimpleColourTargets::Scribble1, SimpleColourTargets::Scribble2, SimpleColourTargets::Scribble3, SimpleColourTargets::Scribble4];

fn off_styles() -> Vec<(ButtonColourOffStyle, String, bool)> {
    ButtonColourOffStyle::iter()
        .map(|s| {
            let label = match s {
                ButtonColourOffStyle::Dimmed => "Dimmed active color",
                ButtonColourOffStyle::Colour2 => "Inactive color",
                ButtonColourOffStyle::DimmedColour2 => "Dimmed inactive color",
            };
            (s, label.to_string(), false)
        })
        .collect()
}

/// Active colour, off style and inactive colour for one of `buttons`.
#[allow(clippy::too_many_arguments)]
fn button_lights(
    p: &mut GoxlrPanel,
    ctx: &Ctx,
    pick_key: &'static str,
    title: &str,
    buttons: &[GxButton],
    label_of: &dyn Fn(GxButton) -> String,
    group: Option<ButtonColourGroups>,
    window: &mut Window,
    cx: &mut Context<GoxlrPanel>,
) -> Div {
    let button = p
        .pick(pick_key)
        .and_then(|picked| buttons.iter().copied().find(|b| b.to_string() == picked))
        .unwrap_or(buttons[0]);
    let lit = ctx.mixer.lighting.buttons.get(&button).cloned();
    let apply = match (group, &lit) {
        (Some(group), Some(lit)) => {
            let (one, two, off) = (lit.colours.colour_one.clone(), lit.colours.colour_two.clone(), lit.off_style);
            Some(
                p.action(&format!("apply-group-{group}"), "Apply to group", false, move || {
                    acts![
                        GoXLRCommand::SetButtonGroupColours(group, one.clone(), Some(two.clone())),
                        GoXLRCommand::SetButtonGroupOffStyle(group, off),
                    ]
                }, cx)
                .into_any_element(),
            )
        }
        _ => None,
    };
    let mut body = row();
    if buttons.len() > 1 {
        body = body.child(p.radio(&format!("lights-{pick_key}"), "Button", buttons.iter().map(|b| (*b, label_of(*b), false)).collect(), Some(button),
            move |this, b, cx| this.set_pick(pick_key, b.to_string(), cx), cx));
    }
    if let Some(lit) = lit {
        let two = lit.colours.colour_two.clone();
        let one = lit.colours.colour_one.clone();
        body = body
            .child(p.colour(&format!("btn-{button}-on"), "Active color", &lit.colours.colour_one,
                move |hex| acts![GoXLRCommand::SetButtonColours(button, hex, Some(two.clone()))], window, cx))
            .child(p.radio(&format!("btn-{button}-off"), "When off", off_styles(), Some(lit.off_style),
                move |this, s, cx| this.send(acts![GoXLRCommand::SetButtonOffStyle(button, s)], cx), cx))
            .child(p.colour(&format!("btn-{button}-inactive"), "Inactive color", &lit.colours.colour_two,
                move |hex| acts![GoXLRCommand::SetButtonColours(button, one.clone(), Some(hex))], window, cx));
    }
    p.group(title, None, apply, cx).child(body)
}

fn global_lights(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let lighting = &ctx.mixer.lighting;
    let accent = p.pick("light-area") == Some("Accent");
    let area = if accent { SimpleColourTargets::Accent } else { SimpleColourTargets::Global };
    let current = lighting.simple.get(&area).map(|c| c.colour_one.clone()).unwrap_or_default();
    // Which colour is picked in the header, so the card is one colour wide.
    let areas = [(false, "Global".to_string()), (true, "Accent".to_string())];
    let area_pick = seg("light-area", &areas, accent, 64.0, cx.theme().primary, |this, accent, cx| {
        this.set_pick("light-area", if accent { "Accent" } else { "Global" }, cx)
    }, cx);
    let global = p.group("Color", None, Some(area_pick.into_any_element()), cx).child(
        p.colour(&format!("simple-{area}"), if accent { "Accent color" } else { "Global color" }, &current,
            move |hex| if accent { acts![GoXLRCommand::SetSimpleColour(SimpleColourTargets::Accent, hex)] } else { acts![GoXLRCommand::SetGlobalColour(hex)] },
            window, cx),
    );
    let mut out = row().child(global);
    let animation = &lighting.animation;
    if animation.supported {
        let mode = animation.mode;
        let mod1 = mode != AnimationMode::None;
        let mod2 = matches!(mode, AnimationMode::RainbowBright | AnimationMode::RainbowDark);
        let waterfall = !matches!(mode, AnimationMode::None | AnimationMode::RetroRainbow);
        let modes = AnimationMode::iter().filter(|m| !(ctx.mini && *m == AnimationMode::Ripple)).map(|m| (m, words(m), false)).collect();
        let directions: Vec<(WaterfallDirection, String)> =
            [WaterfallDirection::Up, WaterfallDirection::Down, WaterfallDirection::Off].into_iter().map(|d| (d, d.to_string())).collect();
        let falls = seg("waterfall", &directions, animation.waterfall_direction, 56.0, cx.theme().primary, move |this, d, cx| {
            if waterfall {
                this.send(acts![GoXLRCommand::SetAnimationWaterfall(d)], cx)
            }
        }, cx)
        .when(!waterfall, |f| f.opacity(0.4));
        let anim = p.group("Animation", None, None, cx).child(
            row()
                // Two columns, so the modes fit the panel's height.
                .child(widget("Mode", cx).w(px(300.)).child(
                    p.list("anim-mode", modes, Some(mode), |this, m, cx| this.send(acts![GoXLRCommand::SetAnimationMode(m)], cx), cx).grid().grid_cols(2),
                ))
                .child(
                    widget("Animation", cx)
                        .w(px(240.))
                        .child(div().pt_2().text_xs().text_center().text_color(cx.theme().foreground).child("Gradient modifier 1"))
                        .child(div().px_3().child(p.hslider("anim-mod1", animation.mod1 as f32, (0.0, 100.0, 1.0), &pct, !mod1, |v| acts![GoXLRCommand::SetAnimationMod1(v as u8)], window, cx)))
                        .child(div().text_xs().text_center().text_color(cx.theme().foreground).child("Gradient modifier 2"))
                        .child(div().px_3().child(p.hslider("anim-mod2", animation.mod2 as f32, (0.0, 100.0, 1.0), &pct, !mod2, |v| acts![GoXLRCommand::SetAnimationMod2(v as u8)], window, cx)))
                        .child(div().text_xs().text_center().text_color(cx.theme().foreground).child("Waterfall"))
                        .child(div().flex().justify_center().pb_3().child(falls)),
                ),
        );
        out = out.child(anim);
    }
    out
}

fn style_has(style: FaderDisplayStyle, gradient: bool) -> bool {
    match style {
        FaderDisplayStyle::TwoColour => false,
        FaderDisplayStyle::Gradient => gradient,
        FaderDisplayStyle::Meter => !gradient,
        FaderDisplayStyle::GradientMeter => true,
    }
}

fn style_of(gradient: bool, meter: bool) -> FaderDisplayStyle {
    match (gradient, meter) {
        (true, true) => FaderDisplayStyle::GradientMeter,
        (true, false) => FaderDisplayStyle::Gradient,
        (false, true) => FaderDisplayStyle::Meter,
        (false, false) => FaderDisplayStyle::TwoColour,
    }
}

fn mixer_lights(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let mixer = ctx.mixer;
    let fader = p.fader;
    let n = fader_number(fader);
    let mut out = row();
    // The fader is picked in the card's header, beside "Apply to all".
    let faders: Vec<(FaderName, String)> = FaderName::iter().map(|f| (f, format!("Fader {}", fader_number(f)))).collect();
    let mut header = h_flex().gap_3().child(seg("light-fader", &faders, fader, 64.0, cx.theme().primary, |this, f, cx| {
        this.fader = f;
        cx.notify();
    }, cx));

    if let Some(light) = mixer.lighting.faders.get(&fader).cloned() {
        let style = light.style;
        let (top, bottom) = (light.colours.colour_one.clone(), light.colours.colour_two.clone());
        let (all_top, all_bottom) = (top.clone(), bottom.clone());
        header = header.child(p.action("faders-apply-all", "Apply to all", false, move || {
            acts![GoXLRCommand::SetAllFaderDisplayStyle(style), GoXLRCommand::SetAllFaderColours(all_top.clone(), all_bottom.clone())]
        }, cx));
        let (keep_top, keep_bottom) = (top.clone(), bottom.clone());
        out = out.child(
            p.group("Fader", None, Some(header.into_any_element()), cx).child(
                row()
                    .child(
                        widget("Display style", cx)
                            .gap_2()
                            .child(p.check("fader-gradient", "Gradient", style_has(style, true), move |this, on, cx| {
                                this.send(acts![GoXLRCommand::SetFaderDisplayStyle(fader, style_of(on, style_has(style, false)))], cx)
                            }, cx))
                            .child(p.check("fader-meter", "Meter", style_has(style, false), move |this, on, cx| {
                                this.send(acts![GoXLRCommand::SetFaderDisplayStyle(fader, style_of(style_has(style, true), on))], cx)
                            }, cx)),
                    )
                    .child(p.colour(&format!("fader-{fader}-bottom"), "Bottom color", &bottom,
                        move |hex| acts![GoXLRCommand::SetFaderColours(fader, keep_top.clone(), hex)], window, cx))
                    .child(p.colour(&format!("fader-{fader}-top"), "Top color", &top,
                        move |hex| acts![GoXLRCommand::SetFaderColours(fader, hex, keep_bottom.clone())], window, cx)),
            ),
        );
    }

    if !ctx.mini {
        let target = SCRIBBLES[n - 1];
        let scribble = mixer.fader_status[fader].scribble.clone();
        let icon = scribble.as_ref().and_then(|s| s.file_name.clone());
        let mut icons: Vec<(usize, String, bool)> = vec![(0, "No icon".to_string(), false)];
        icons.extend(ctx.status.files.icons.iter().enumerate().map(|(i, name)| (i + 1, name.clone(), false)));
        let names: Vec<String> = ctx.status.files.icons.clone();
        let current = match &icon {
            None => Some(0),
            Some(name) => names.iter().position(|n| n == name).map(|i| i + 1),
        };
        let colour = mixer.lighting.simple.get(&target).map(|c| c.colour_one.clone()).unwrap_or_default();
        let mut screen = widget("Screen", cx).gap_2();
        if let Some(path) = icon.as_deref().and_then(openmouse_goxlr::files::icon_path) {
            screen = screen.child(img(path).w(px(128.)).h(px(64.)).object_fit(ObjectFit::Contain));
        }
        screen = screen
            .child(p.check("scribble-invert", "Invert", scribble.as_ref().is_some_and(|s| s.inverted),
                move |this, on, cx| this.send(acts![GoXLRCommand::SetScribbleInvert(fader, on)], cx), cx))
            .child(p.text_action(&format!("scribble-text-{fader}"), "Text", scribble.as_ref().and_then(|s| s.bottom_text.as_deref()).unwrap_or(""), "Apply", true,
                move |text| acts![GoXLRCommand::SetScribbleText(fader, text.chars().take(32).collect())], window, cx))
            .child(p.text_action(&format!("scribble-number-{fader}"), "Number", scribble.as_ref().and_then(|s| s.left_text.as_deref()).unwrap_or(""), "Apply", true,
                move |text| acts![GoXLRCommand::SetScribbleNumber(fader, text.chars().take(3).collect())], window, cx));
        out = out.child(
            p.group("Scribble strip", None, None, cx).child(
                row()
                    .child(p.colour(&format!("scribble-{fader}"), "Color", &colour, move |hex| acts![GoXLRCommand::SetSimpleColour(target, hex)], window, cx))
                    .child(
                        widget("Icon", cx)
                            .child(p.list("scribble-icon", icons, current, move |this, i, cx| {
                                let file = if i == 0 { None } else { names.get(i - 1).cloned() };
                                this.send(acts![GoXLRCommand::SetScribbleIcon(fader, file)], cx)
                            }, cx))
                            .child(gx_button("icon-upload", "Upload an icon", false, cx).on_click(cx.listener(|this, _, _, cx| {
                                this.upload(openmouse_goxlr::files::Kind::Icons, cx)
                            }))),
                    )
                    .child(screen),
            ),
        );
    }
    out
}

fn effect_lights(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let names: Vec<String> = match &ctx.mixer.effects {
        Some(effects) => EffectBankPresets::iter().map(|preset| super::effects::preset_name(effects, preset)).collect(),
        None => (1..=6).map(|n| format!("Preset {n}")).collect(),
    };
    let label_of = move |b: GxButton| {
        let index = PRESET_BUTTONS.iter().position(|p| *p == b).unwrap_or(0);
        names[index].clone()
    };
    let presets = button_lights(p, ctx, "light-preset", "Presets", &PRESET_BUTTONS, &label_of, Some(ButtonColourGroups::EffectSelector), window, cx);

    let encoder = p
        .pick("light-encoder")
        .and_then(|picked| EncoderColourTargets::iter().find(|e| e.to_string() == picked))
        .unwrap_or(EncoderColourTargets::Reverb);
    let mut encoders = row().child(p.radio("light-encoder", "Encoder", EncoderColourTargets::iter().map(|e| (e, e.to_string(), false)).collect(),
        Some(encoder), |this, e, cx| this.set_pick("light-encoder", e.to_string(), cx), cx));
    if let Some(light) = ctx.mixer.lighting.encoders.get(&encoder).cloned() {
        for (slot, title) in [(1, "Left color"), (0, "Right color"), (2, "Knob color")] {
            let current = [light.colour_one.clone(), light.colour_two.clone(), light.colour_three.clone()];
            let shown = current[slot].clone();
            encoders = encoders.child(p.colour(&format!("enc-{encoder}-{slot}"), title, &shown, move |hex| {
                let mut next = current.clone();
                next[slot] = hex;
                let [one, two, three] = next;
                acts![GoXLRCommand::SetEncoderColour(encoder, one, two, three)]
            }, window, cx));
        }
    }
    let encoders = p.group("Encoders", None, None, cx).child(encoders);
    let types = button_lights(p, ctx, "light-fx", "Effects", &EFFECT_TYPES, &|b| button_label(b), Some(ButtonColourGroups::EffectTypes), window, cx);
    row().child(presets).child(encoders).child(types)
}

fn sampler_lights(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> Div {
    let bank = p
        .pick("light-bank")
        .and_then(|picked| SamplerColourTargets::iter().find(|b| b.to_string() == picked))
        .unwrap_or(SamplerColourTargets::SamplerSelectA);
    let bank_label = |b: SamplerColourTargets| format!("Bank {}", b.to_string().trim_start_matches("SamplerSelect"));
    let mut body = row().child(p.radio("light-bank", "Bank", SamplerColourTargets::iter().map(|b| (b, bank_label(b), false)).collect(), Some(bank),
        |this, b, cx| this.set_pick("light-bank", b.to_string(), cx), cx));
    if let Some(light) = ctx.mixer.lighting.sampler.get(&bank).cloned() {
        let current = [light.colours.colour_one.clone(), light.colours.colour_two.clone(), light.colours.colour_three.clone()];
        let setter = move |slot: usize| {
            let current = current.clone();
            move |hex: String| {
                let mut next = current.clone();
                next[slot] = hex;
                let [one, two, three] = next;
                acts![GoXLRCommand::SetSampleColour(bank, one, two, three)]
            }
        };
        body = body
            .child(p.colour(&format!("bank-{bank}-on"), "Active color", &light.colours.colour_one, setter(0), window, cx))
            .child(p.colour(&format!("bank-{bank}-empty"), "Empty color", &light.colours.colour_three, setter(2), window, cx))
            .child(p.radio(&format!("bank-{bank}-off"), "When off", off_styles(), Some(light.off_style),
                move |this, s, cx| this.send(acts![GoXLRCommand::SetSampleOffStyle(bank, s)], cx), cx))
            .child(p.colour(&format!("bank-{bank}-inactive"), "Inactive color", &light.colours.colour_two, setter(1), window, cx));
    }
    let banks = p.group("Sampler banks", None, None, cx).child(body);
    let pads = button_lights(p, ctx, "light-pad", "Buttons", &SAMPLE_PADS, &|b| button_label(b), None, window, cx);
    row().child(banks).child(pads)
}

pub(super) fn render_lighting(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let tabs: Vec<(LightTab, &str)> = [
        (LightTab::Global, "Global"),
        (LightTab::Mixer, "Faders"),
        (LightTab::Mutes, "Mute buttons"),
        (LightTab::Effects, "Effects"),
        (LightTab::Sampler, "Sampler"),
        (LightTab::Cough, "Cough button"),
    ]
    .into_iter()
    .filter(|(tab, _)| !ctx.mini || matches!(tab, LightTab::Global | LightTab::Mixer | LightTab::Mutes | LightTab::Cough))
    .collect();
    if !tabs.iter().any(|(tab, _)| *tab == p.light) {
        p.light = LightTab::Global;
    }
    // The sections as a list beside the settings, so they take no height.
    let items: Vec<(LightTab, String, bool)> = tabs.iter().map(|(t, l)| (*t, l.to_string(), false)).collect();
    let sections = widget("Section", cx).w(px(150.)).child(p.list("light-tab", items, Some(p.light), |this, tab, cx| {
        this.light = tab;
        cx.notify();
    }, cx));
    let body = match p.light {
        LightTab::Global => global_lights(p, ctx, window, cx),
        LightTab::Mixer => mixer_lights(p, ctx, window, cx),
        LightTab::Mutes => row().child(button_lights(p, ctx, "light-mute", "Mute buttons", &FADER_MUTES, &|b| button_label(b), Some(ButtonColourGroups::FaderMute), window, cx)),
        LightTab::Effects => effect_lights(p, ctx, window, cx),
        LightTab::Sampler => sampler_lights(p, ctx, window, cx),
        LightTab::Cough => row().child(button_lights(p, ctx, "light-cough", "Cough button", &[GxButton::Bleep, GxButton::Cough], &|b| button_label(b), None, window, cx)),
    };
    super::mixer::centred(row().child(sections).child(body))
}
