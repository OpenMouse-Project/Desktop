//! Mixer, Configuration and Routing tabs.

use super::*;

/// Inputs in the order the utility lists them.
const INPUTS: [SubMixChannelName; 8] = [
    SubMixChannelName::Mic,
    SubMixChannelName::Chat,
    SubMixChannelName::Music,
    SubMixChannelName::Game,
    SubMixChannelName::Console,
    SubMixChannelName::LineIn,
    SubMixChannelName::System,
    SubMixChannelName::Sample,
];
const OUTPUT_MIXER: [ChannelName; 3] = [ChannelName::LineOut, ChannelName::Headphones, ChannelName::MicMonitor];
const FADER_SOURCES: [ChannelName; 10] = [
    ChannelName::Mic,
    ChannelName::Chat,
    ChannelName::Music,
    ChannelName::Game,
    ChannelName::Console,
    ChannelName::LineIn,
    ChannelName::System,
    ChannelName::Sample,
    ChannelName::Headphones,
    ChannelName::LineOut,
];
const ROUTE_INPUTS: [InputDevice; 8] = [
    InputDevice::Microphone,
    InputDevice::Chat,
    InputDevice::Music,
    InputDevice::Game,
    InputDevice::Console,
    InputDevice::LineIn,
    InputDevice::System,
    InputDevice::Samples,
];

const VOLUME: (f32, f32, f32) = (0.0, 255.0, 1.0);

fn volume_slider(p: &mut GoxlrPanel, channel: ChannelName, value: u8, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    p.vslider(
        &format!("vol-{channel}"),
        channel_label(channel),
        value as f32,
        VOLUME,
        &volume,
        false,
        move |v| acts![GoXLRCommand::SetVolume(channel, v as u8)],
        window,
        cx,
    )
}

/// The headphone monitor button, the output's name and its A/B pick.
fn output_mix(ctx: &Ctx, output: OutputDevice, cx: &mut Context<GoxlrPanel>) -> Div {
    let levels = &ctx.mixer.levels;
    let monitored = levels.output_monitor == output;
    let mix = levels.submix.as_ref().map_or(Mix::A, |s| s.outputs[output]);
    let fg = cx.theme().foreground;
    let pick = seg(&format!("mix-{output}"), &[(Mix::A, "A".to_string())], mix, 28.0, cx.theme().primary, move |this, value, cx| {
        this.send(acts![GoXLRCommand::SetSubMixOutputMix(output, value)], cx)
    }, cx);
    let pick_b = seg(&format!("mix-b-{output}"), &[(Mix::B, "B".to_string())], mix, 28.0, cx.theme().warning, move |this, value, cx| {
        this.send(acts![GoXLRCommand::SetSubMixOutputMix(output, value)], cx)
    }, cx);
    h_flex()
        .gap(px(5.))
        .items_center()
        .child(
            h_flex()
                .flex_1()
                .min_w(px(170.))
                .h(px(32.))
                .pl_0p5()
                .pr(px(10.))
                .gap_1p5()
                .items_center()
                .rounded_md()
                .bg(surface(cx, 3))
                .border_1()
                .border_color(if monitored { cx.theme().primary } else { transparent_black() })
                .child(
                    div()
                        .id(SharedString::from(format!("monitor-{output}")))
                        .w(px(28.))
                        .h(px(26.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(if monitored { fg } else { Hsla { a: 0.35, ..fg } })
                        .hover(|b| b.bg(Hsla { a: 0.16, ..fg }))
                        .child(Icon::new(IconName::Headphones).size(px(18.)))
                        .on_click(cx.listener(move |this, _, _, cx| this.send(acts![GoXLRCommand::SetMonitorMix(output)], cx))),
                )
                .child(div().flex_1().text_sm().text_center().text_color(fg).child(output_label(output))),
        )
        .child(h_flex().gap(px(2.)).p(px(3.)).rounded_md().bg(surface(cx, 1)).child(pick).child(pick_b))
}

pub(super) fn render_mixer(p: &mut GoxlrPanel, ctx: &Ctx, window: &mut Window, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let levels = &ctx.mixer.levels;
    let mut out = row();
    let mut submix_switch = levels.submix_supported.then(|| {
        p.check("submix-enabled", "Submixes", levels.submix.is_some(), |this, on, cx| {
            this.send(acts![GoXLRCommand::SetSubMixEnabled(on)], cx)
        }, cx)
        .into_any_element()
    });
    if levels.submix.is_some() {
        let mut list = div().flex().flex_col().gap_2().min_w(px(220.));
        for output in routing_outputs(ctx.mixer) {
            list = list.child(output_mix(ctx, output, cx).when(output == OutputDevice::Headphones, |r| r.mb_2()));
        }
        // With submixes on the inputs grow past the window, so the switch moves
        // to the first group where it stays in sight.
        out = out.child(p.group("Submixes", None, submix_switch.take(), cx).child(list));
    }
    let mut inputs = h_flex().gap_1p5().items_stretch();
    for input in INPUTS {
        let channel = submix_channel(input);
        let volume_now = levels.volumes[channel];
        match &levels.submix {
            Some(submix) => {
                let sub = &submix.inputs[input];
                let linked = sub.linked;
                let (slider_a, shown_a) = p.slider_state(&format!("vol-{channel}"), volume_now as f32, VOLUME,
                    move |v| acts![GoXLRCommand::SetVolume(channel, v as u8)], window, cx);
                let (slider_b, shown_b) = p.slider_state(&format!("sub-{channel}"), sub.volume as f32, VOLUME,
                    move |v| acts![GoXLRCommand::SetSubMixVolume(channel, v as u8)], window, cx);
                let fg = cx.theme().foreground;
                inputs = inputs.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .flex_none()
                        .w(px(112.))
                        .pt(px(10.))
                        .gap_2()
                        .rounded_md()
                        .overflow_hidden()
                        .bg(surface(cx, 2))
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(submix_label(input)))
                        .child(
                            h_flex()
                                .w_full()
                                .h(px(100.))
                                .justify_around()
                                .child(Slider::new(&slider_a).vertical().bg(cx.theme().primary).text_color(cx.theme().primary))
                                .child(Slider::new(&slider_b).vertical().bg(cx.theme().warning).text_color(cx.theme().warning)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("link-{channel}")))
                                .w(px(28.))
                                .h(px(24.))
                                .rounded_md()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(if linked { fg } else { Hsla { a: 0.35, ..fg } })
                                .hover(|b| b.bg(Hsla { a: 0.11, ..fg }))
                                .child(Icon::new(if linked { IconName::Link } else { IconName::Unlink }).size(px(16.)))
                                .on_click(cx.listener(move |this, _, _, cx| this.send(acts![GoXLRCommand::SetSubMixLinked(channel, !linked)], cx))),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .gap_0p5()
                                .child(value_bar(volume(shown_a), cx.theme().primary, cx).flex_1().mt_0().text_xs())
                                .child(value_bar(volume(shown_b), cx.theme().warning, cx).flex_1().mt_0().text_xs()),
                        ),
                );
            }
            None => inputs = inputs.child(volume_slider(p, channel, volume_now, window, cx)),
        }
    }
    out = out.child(p.group("Inputs", None, submix_switch, cx).child(inputs));

    let mut outputs = h_flex().gap_1p5().items_stretch();
    for channel in OUTPUT_MIXER {
        outputs = outputs.child(volume_slider(p, channel, levels.volumes[channel], window, cx));
    }
    out.child(p.group("Outputs", None, None, cx).child(outputs)).into_any_element()
}

pub(super) fn render_configuration(p: &mut GoxlrPanel, ctx: &Ctx, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let mixer = ctx.mixer;
    let fader = p.fader;
    let status = &mixer.fader_status[fader];
    let mute_states: Vec<(MuteState, String, bool)> = MuteState::iter().map(|s| (s, mute_state_label(s).to_string(), false)).collect();
    let primary = cx.theme().primary;

    // Which fader, as a strip of four.
    let faders: Vec<(FaderName, String)> = FaderName::iter().map(|f| (f, format!("Fader {}", fader_number(f)))).collect();
    let picker = seg("fader", &faders, fader, 80.0, primary, |this, f, cx| {
        this.fader = f;
        cx.notify();
    }, cx);
    // Ten sources in two columns, so the list is half as tall.
    let mut sources = div().grid().grid_cols(2).gap_1p5().p_2();
    for (index, channel) in FADER_SOURCES.iter().copied().enumerate() {
        let on = status.channel == channel;
        sources = sources.child(
            list_item(SharedString::from(format!("fader-source-{index}")), channel_label(channel).to_string(), on, false, cx)
                .when(!on, |item| item.on_click(cx.listener(move |this, _, _, cx| this.send(acts![GoXLRCommand::SetFader(fader, channel)], cx)))),
        );
    }
    // The pickers sit in the card headers, so this tab is no taller than the
    // others and the page keeps its layout when it opens.
    let fader_group = p.group("Faders", None, Some(picker.into_any_element()), cx).child(
        row()
            .child(widget("Source", cx).w(px(260.)).child(sources))
            .child(p.radio("fader-mute", "Mute behaviour",
                mute_functions(mixer, Some(status.channel)).into_iter().map(|(m, off)| (m, mute_label(m), off)).collect(),
                Some(status.mute_type), move |this, m, cx| this.send(acts![GoXLRCommand::SetFaderMuteFunction(fader, m)], cx), cx))
            .child(p.radio("fader-state", "Mute state", mute_states.clone(), Some(status.mute_state),
                move |this, s, cx| this.send(acts![GoXLRCommand::SetFaderMuteState(fader, s)], cx), cx)),
    );

    let cough = &mixer.cough_button;
    let modes = [(false, "Hold".to_string()), (true, "Toggle".to_string())];
    let mode = seg("cough-mode", &modes, cough.is_toggle, 80.0, primary, |this, toggle, cx| {
        this.send(acts![GoXLRCommand::SetCoughIsHold(!toggle)], cx)
    }, cx);
    let cough_group = p.group("Cough button", None, Some(mode.into_any_element()), cx).child(
        row()
            .child(p.radio("cough-mute", "Mute behaviour",
                mute_functions(mixer, Some(ChannelName::Mic)).into_iter().map(|(m, _)| (m, mute_label(m), false)).collect(),
                Some(cough.mute_type), |this, m, cx| this.send(acts![GoXLRCommand::SetCoughMuteFunction(m)], cx), cx))
            .child(p.radio("cough-state", "Mute state", mute_states, Some(cough.state),
                |this, s, cx| this.send(acts![GoXLRCommand::SetCoughMuteState(s)], cx), cx)),
    );
    centred(row().child(fader_group).child(cough_group))
}

/// A tab's row in the middle of the panel; a row wider than the panel still
/// starts at its left edge and slides sideways.
pub(super) fn centred(content: Div) -> AnyElement {
    // Auto margins, not justify_center: those drop to zero when there is no
    // room, so a wide row is not cut off on its left.
    div().min_w_full().flex().child(content.mx_auto()).into_any_element()
}

pub(super) fn render_routing(p: &mut GoxlrPanel, ctx: &Ctx, cx: &mut Context<GoxlrPanel>) -> AnyElement {
    let mixer = ctx.mixer;
    let fg = cx.theme().foreground;
    let submix = mixer.levels.submix.is_some();
    let cell_w = 64.0;
    let name_w = if submix { 260.0 } else { 140.0 };
    let head = |text: &str, w: Option<f32>, strong: bool, cx: &App| {
        div()
            .when_some(w, |d, w| d.w(px(w)).flex_none())
            .when(w.is_none(), |d| d.flex_1())
            .p_1p5()
            .bg(surface(cx, if strong { 3 } else { 2 }))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_center()
            .text_color(fg)
            .child(text.to_string())
    };
    let side = 24.0;
    let inputs_w = cell_w * ROUTE_INPUTS.len() as f32 + 4.0 * (ROUTE_INPUTS.len() as f32 - 1.0);
    let mut table = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(h_flex().gap_1().child(div().w(px(side + name_w + 4.0)).flex_none()).child(head("Inputs", Some(inputs_w), true, cx)));
    let mut columns = h_flex().gap_1().child(div().w(px(side + name_w + 4.0)).flex_none());
    for input in ROUTE_INPUTS {
        columns = columns.child(head(input_label(input), Some(cell_w), false, cx));
    }
    table = table.child(columns);
    let outputs = routing_outputs(mixer);
    let mut rows = div().flex().flex_col().gap_1();
    for output in &outputs {
        let output = *output;
        let mix_b = mixer.levels.submix.as_ref().is_some_and(|s| s.outputs[output] == Mix::B);
        let tint = if mix_b { cx.theme().warning } else { cx.theme().primary };
        let name = if submix {
            div().w(px(name_w)).flex_none().child(output_mix(ctx, output, cx))
        } else {
            head(output_label(output), Some(name_w), false, cx)
        };
        let mut line = h_flex().gap_1().items_center().child(name);
        for input in ROUTE_INPUTS {
            let on = mixer.router[input][output];
            let allowed = can_route(input, output);
            let hover = surface(cx, 4);
            line = line.child(
                div()
                    .id(SharedString::from(format!("route-{input}-{output}")))
                    .w(px(cell_w))
                    .h(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(surface(cx, if allowed { 3 } else { 1 }))
                    .when(on, |cell| cell.child(Icon::new(IconName::CircleCheck).size(px(18.)).text_color(tint)))
                    .when(allowed, |cell| {
                        cell.cursor_pointer().hover(move |c| c.bg(hover)).on_click(cx.listener(move |this, _, _, cx| {
                            this.send(acts![GoXLRCommand::SetRouter(input, output, !on)], cx)
                        }))
                    }),
            );
        }
        rows = rows.child(line);
    }
    let outputs_label = div()
        .w(px(side))
        .flex_none()
        .bg(surface(cx, 3))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child("Out");
    table = table.child(h_flex().gap_1().items_stretch().child(outputs_label).child(rows));
    let _ = p;
    centred(row().child(table))
}
