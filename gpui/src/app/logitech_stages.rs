//! The DPI stages stored in a Logitech mouse's running profile, laid out like
//! the website's DPI card: a row per slot with a tick box, the starting-stage
//! button, the value and a slider. Edits are saved a moment after they stop.

use super::*;
use super::widgets::panel;
use crate::hid::OnboardProfile;
use gpui_kit::base::slider::{SliderEvent, SliderScale, SliderState};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};

const MOST: usize = 5;

#[derive(Clone, PartialEq)]
pub(super) struct StageDraft {
    pub(super) key: String,
    sector: u32,
    stages: Vec<Value>,
    default: usize,
}

impl StageDraft {
    fn from_profile(key: &str, p: &OnboardProfile) -> Option<Self> {
        let stages: Vec<Value> =
            p.dpi_stages.iter().filter(|s| s["x"].as_i64().is_some_and(|x| x > 0)).cloned().collect();
        let default = (p.default_dpi_index.unwrap_or(0) as usize).min(stages.len().saturating_sub(1));
        (!stages.is_empty()).then_some(Self { key: key.to_string(), sector: p.sector, stages, default })
    }

    fn set_dpi(&mut self, index: usize, value: i64) {
        let Some(stage) = self.stages.get_mut(index) else { return };
        let (Some(x), Some(y)) = (stage["x"].as_i64(), stage["y"].as_i64()) else { return };
        let next = value.max(1);
        stage["x"] = json!(next);
        if y == x {
            stage["y"] = json!(next);
        }
    }

    pub(super) fn set_lod(&mut self, lod: i64) {
        for stage in &mut self.stages {
            stage["lod"] = json!(lod);
        }
    }

    pub(super) fn default_index(&self) -> usize {
        self.default
    }

    pub(super) fn set_stage_dpi(&mut self, index: usize, x: i64, y: i64) {
        if let Some(stage) = self.stages.get_mut(index) {
            stage["x"] = json!(x.max(1));
            stage["y"] = json!(y.max(1));
        }
    }

    pub(super) fn set_default_y(&mut self, value: i64) {
        if let Some(stage) = self.stages.get_mut(self.default) {
            stage["y"] = json!(value.max(1));
        }
    }

    fn x(&self, index: usize) -> Option<i64> {
        self.stages.get(index).and_then(|s| s["x"].as_i64())
    }

    fn y(&self, index: usize) -> Option<i64> {
        self.stages.get(index).and_then(|s| s["y"].as_i64())
    }

    fn set_axis(&mut self, index: usize, value: i64, y_axis: bool, linked: bool) {
        let Some(stage) = self.stages.get_mut(index) else { return };
        if linked || !y_axis {
            stage["x"] = json!(value);
        }
        if linked || y_axis {
            stage["y"] = json!(value);
        }
    }

    fn add(&mut self) {
        if let Some(mut last) = self.stages.last().cloned().filter(|_| self.stages.len() < MOST) {
            if let Some(x) = last["x"].as_i64() {
                let next = (x + 400).clamp(100, 32_000);
                if last["y"].as_i64() == Some(x) {
                    last["y"] = json!(next);
                }
                last["x"] = json!(next);
            }
            self.stages.push(last);
        }
    }

    fn remove(&mut self, index: usize) {
        if self.stages.len() > 1 && index < self.stages.len() {
            self.stages.remove(index);
            if self.default >= self.stages.len() {
                self.default = self.stages.len() - 1;
            } else if index < self.default {
                self.default = self.default.saturating_sub(1);
            }
        }
    }
}

impl AppView {
    fn stage_linked(&self, draft: &StageDraft, index: usize) -> bool {
        !self.stage_unlinked.contains(&index) && draft.x(index) == draft.y(index)
    }

    fn running_profile(&self) -> Option<&OnboardProfile> {
        let tile = self.devices.tiles.get(self.devices.selected)?;
        let TileStatus::Connected(r) = &tile.status else { return None };
        if !r.onboard_profiles_writable || r.mode.as_deref() != Some("Onboard") || self.editing_profile().is_some() {
            return None;
        }
        self.onboard()?.profiles.iter().find(|p| p.is_current && p.crc_valid)
    }

    fn stage_draft_for(&self, profile: &OnboardProfile) -> Option<StageDraft> {
        let key = &self.devices.tiles.get(self.devices.selected)?.key;
        let saved = StageDraft::from_profile(key, profile)?;
        Some(self.devices.stage_draft.clone().filter(|d| d.sector == profile.sector && &d.key == key).unwrap_or(saved))
    }

    fn stages_locked(&self, draft: &StageDraft) -> bool {
        self.profile_overrides.iter().any(|o| o.device == draft.key)
    }

    pub(super) fn flush_stages(&mut self, cx: &mut Context<Self>) {
        if self.stage_seq == self.stage_sent {
            return;
        }
        let Some(draft) = self.devices.stage_draft.clone() else { return };
        if self.stages_locked(&draft) {
            self.show_toast("A game profile took over the mouse, so the DPI stage change wasn't saved.", true, cx);
            return;
        }
        if self.devices.writing.is_some() {
            self.show_toast("The mouse was busy, so your last DPI stage change wasn't saved.", true, cx);
            return;
        }
        self.stage_sent = self.stage_seq;
        self.onboard_action_for(draft.key, "stages", json!({ "stages": draft.stages, "defaultIndex": draft.default, "sector": draft.sector }), cx);
    }

    fn edit_stages(&mut self, draft: StageDraft, cx: &mut Context<Self>) {
        if self.blocked_by_profile(cx) {
            return;
        }
        self.devices.stage_draft = Some(draft);
        self.stage_seq += 1;
        let seq = self.stage_seq;
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                if this.stage_seq != seq {
                    return;
                }
                let Some(draft) = this.devices.stage_draft.clone() else { return };
                if this.stages_locked(&draft) {
                    this.devices.stage_draft = None;
                    this.stage_sent = seq;
                    this.show_toast("A game profile took over the mouse, so the DPI stage change wasn't saved.", true, cx);
                    return;
                }
                if this.devices.writing.is_some() {
                    this.edit_stages(draft, cx);
                } else {
                    this.stage_sent = seq;
                    this.onboard_action_for(draft.key, "stages", json!({ "stages": draft.stages, "defaultIndex": draft.default, "sector": draft.sector }), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn ensure_stage_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.running_profile() else { return };
        let Some(draft) = self.stage_draft_for(profile) else { return };
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let TileStatus::Connected(r) = &tile.status else { return };
        let Some(c) = r.controls.as_ref() else { return };
        let (min, max, step) = (c.dpi.min.max(1.0), c.dpi.max, c.dpi.step.max(1.0));
        if max <= min {
            return;
        }
        let axes: &[bool] = if r.separate_axes { &[false, true] } else { &[false] };
        for i in 0..MOST {
            for &y_axis in axes {
                let read = |d: &StageDraft, n: usize| if y_axis { d.y(n) } else { d.x(n) };
                let wanted = read(&draft, i).or(read(&draft, draft.stages.len() - 1)).unwrap_or(min as i64) as f64;
                let wanted = wanted.clamp(min, max) as f32;
                let text = (wanted as i64).to_string();
            match self.stage_inputs.get(&(i, y_axis)) {
                Some(input) => {
                    let focused = input.read(cx).focus_handle(cx).is_focused(window);
                    if !focused && input.read(cx).value().as_ref() != text {
                        input.update(cx, |s, cx| s.set_value(text, window, cx));
                    }
                }
                None => {
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    let sub = cx.subscribe(&input, move |this: &mut Self, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            this.commit_stage_input(i, y_axis, cx);
                        }
                    });
                    self._subscriptions.push(sub);
                    self.stage_inputs.insert((i, y_axis), input);
                }
            }
            if let Some(slider) = self.stage_sliders.get(&(i, y_axis)) {
                    if (slider.read(cx).value().end() - wanted).abs() > 0.5 {
                        slider.update(cx, |s, cx| s.set_value(wanted, window, cx));
                    }
                    continue;
                }
                let slider = cx.new(|_| {
                    SliderState::new()
                        .max(max as f32)
                        .min(min as f32)
                        .step(step as f32)
                        .scale(SliderScale::Logarithmic)
                        .default_value(wanted)
                });
                let sub = cx.subscribe_in(&slider, window, move |this: &mut Self, _s, event, _w, cx| {
                    let SliderEvent::Change(value) = event else { return };
                    let Some(profile) = this.running_profile() else { return };
                    let Some(mut draft) = this.stage_draft_for(profile) else { return };
                    let v = ((value.end() as f64 / step).round() * step).clamp(min, max) as i64;
                    let now = if y_axis { draft.y(i) } else { draft.x(i) };
                    if i >= draft.stages.len() || now == Some(v) {
                        return;
                    }
                    let linked = this.stage_linked(&draft, i);
                    draft.set_axis(i, v, y_axis, linked);
                    this.edit_stages(draft, cx);
                });
                self._subscriptions.push(sub);
                self.stage_sliders.insert((i, y_axis), slider);
            }
        }
    }

    pub(super) fn start_profile_rename(&mut self, sector: u32, current: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
        input.update(cx, |state, cx| state.focus(window, cx));
        let sub = cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_profile_name(cx);
            }
        });
        self._subscriptions.push(sub);
        self.profile_name = Some((sector, input));
        cx.notify();
    }

    pub(super) fn save_profile_name(&mut self, cx: &mut Context<Self>) {
        let Some((sector, input)) = self.profile_name.clone() else { return };
        cx.notify();
        let name = input.read(cx).value().trim().to_string();
        let old = self
            .devices
            .onboard
            .as_ref()
            .and_then(|list| list.profiles.iter().find(|p| p.sector == sector))
            .and_then(|p| p.name.clone())
            .unwrap_or_default();
        if name.is_empty() || name == old {
            self.profile_name = None;
        } else if self.devices.writing.is_none() {
            self.onboard_action("rename", json!({ "sector": sector, "name": name }), cx);
        }
    }

    fn commit_stage_input(&mut self, i: usize, y_axis: bool, cx: &mut Context<Self>) {
        let Some(input) = self.stage_inputs.get(&(i, y_axis)) else { return };
        let typed: String = input.read(cx).value().chars().filter(char::is_ascii_digit).collect();
        let Ok(typed) = typed.parse::<f64>() else {
            cx.notify();
            return;
        };
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let TileStatus::Connected(r) = &tile.status else { return };
        let Some(c) = r.controls.as_ref() else { return };
        let (min, max, step) = (c.dpi.min.max(1.0), c.dpi.max, c.dpi.step.max(1.0));
        let Some(profile) = self.running_profile() else { return };
        let Some(mut draft) = self.stage_draft_for(profile) else { return };
        let v = ((typed / step).round() * step).clamp(min, max) as i64;
        let now = if y_axis { draft.y(i) } else { draft.x(i) };
        if i >= draft.stages.len() || now == Some(v) {
            cx.notify();
            return;
        }
        let linked = self.stage_linked(&draft, i);
        draft.set_axis(i, v, y_axis, linked);
        self.edit_stages(draft, cx);
    }

    pub(super) fn render_logitech_stages(&self, profile: &OnboardProfile, cx: &mut Context<Self>) -> Option<Div> {
        let draft = self.stage_draft_for(profile)?;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let busy = self.devices.writing.is_some();
        let used = draft.stages.len();
        let separate = matches!(
            self.devices.tiles.get(self.devices.selected).map(|t| &t.status),
            Some(TileStatus::Connected(r)) if r.separate_axes
        );

        let header = h_flex()
            .justify_between()
            .items_center()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Sensitivity (DPI)")))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Slots in use")))
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{used} / {MOST}"))),
            );

        let mut card = panel(cx).child(header).child(super::device_page::divider(cx));
        for i in 0..MOST {
            let on = i < used;
            let starting = on && draft.default == i;
            let tick = {
                let from = draft.clone();
                Checkbox::new(SharedString::from(format!("lg-stage-on-{i}")))
                    .checked(on)
                    .disabled(busy || (on && used == 1) || (!on && i != used))
                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                        let mut next = from.clone();
                        if on {
                            next.remove(i);
                            this.stage_unlinked = this.stage_unlinked.iter().filter(|&&j| j != i).map(|&j| if j > i { j - 1 } else { j }).collect();
                        } else {
                            next.add();
                        }
                        this.edit_stages(next, cx);
                    }))
            };
            let number = {
                let from = draft.clone();
                div()
                    .id(SharedString::from(format!("lg-stage-start-{i}")))
                    .w(px(28.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_1()
                    .border_color(if starting { accent } else { Hsla { a: 0.2, ..fg } })
                    .bg(if starting { Hsla { a: 0.18, ..accent } } else { Hsla { a: 0.0, ..fg } })
                    .text_color(if on { fg } else { muted })
                    .when(on && !starting && !busy, |b| {
                        b.cursor_pointer().hover(move |b| b.bg(Hsla { a: 0.08, ..fg })).on_click(cx.listener(move |this, _, _, cx| {
                            let mut next = from.clone();
                            next.default = i;
                            this.edit_stages(next, cx);
                        }))
                    })
                    .child((i + 1).to_string())
            };
            let linked = !separate || self.stage_linked(&draft, i);
            let value = |y_axis: bool| {
                let cell = div().w(px(76.)).h(px(28.)).flex().items_center();
                match self.stage_inputs.get(&(i, y_axis)).filter(|_| on) {
                    Some(input) => {
                        let handle = input.read(cx).focus_handle(cx);
                        cell.on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                            if handle.is_focused(window) {
                                this.commit_stage_input(i, y_axis, cx);
                                window.blur(cx);
                            }
                        }))
                        .child(Input::new(input).small().disabled(busy))
                    }
                    None => cell.justify_center().text_sm().text_color(muted).child(crate::i18n::t("Off")),
                }
            };
            let slider = |y_axis: bool| {
                div().w_full().min_w_0().h(px(28.)).flex().items_center().when(on, |d| {
                    d.children(self.stage_sliders.get(&(i, y_axis)).map(|s| div().w_full().child(Slider::new(s).bg(accent).text_color(fg))))
                })
            };
            let mut sliders = div().flex().flex_col().gap_2().flex_1().min_w_0().child(slider(false));
            if !linked {
                sliders = sliders.child(slider(true));
            }
            let link = separate.then(|| {
                let from = draft.clone();
                div().w(px(28.)).h(px(28.)).flex().items_center().justify_center().child(Button::new(SharedString::from(format!("lg-stage-link-{i}")))
                    .compact()
                    .ghost()
                    .icon(if linked { IconName::Link2 } else { IconName::Unlink2 })
                    .tooltip(crate::i18n::t(if linked { "X and Y move together" } else { "X and Y are set separately" }))
                    .disabled(!on || busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if linked {
                            this.stage_unlinked.insert(i);
                            cx.notify();
                        } else {
                            this.stage_unlinked.remove(&i);
                            let mut next = from.clone();
                            if let Some(x) = next.x(i) {
                                next.set_axis(i, x, true, false);
                            }
                            this.edit_stages(next, cx);
                        }
                    })))
            });
            card = card.child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .opacity(if on { 1.0 } else { 0.55 })
                    .child(div().h(px(28.)).flex().items_center().child(tick))
                    .child(number)
                    .child(value(false))
                    .children(link)
                    .when(separate, |row| row.child(value(true)))
                    .child(sliders),
            );
        }
        Some(card.child(div().text_xs().text_color(muted).child(crate::i18n::t(
            "Saved to this onboard profile a moment after you stop. The highlighted number is the stage the mouse starts on.",
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::StageDraft;
    use crate::hid::OnboardProfile;
    use serde_json::json;

    #[test]
    fn edits_keep_what_a_stage_already_holds() {
        let profile: OnboardProfile = serde_json::from_value(json!({
            "sector": 1, "enabled": true, "isCurrent": true, "defaultDpiIndex": 1,
            "dpiStages": [{ "x": 400, "y": 400, "lod": 2 }, { "x": 800, "y": 900, "lod": 1 }, { "x": 0, "y": 0, "lod": 0 }],
        }))
        .unwrap();
        let mut draft = StageDraft::from_profile("k", &profile).unwrap();
        assert_eq!((draft.stages.len(), draft.default), (2, 1), "unused slots are left out");
        draft.set_dpi(0, 450);
        draft.set_dpi(1, 850);
        assert_eq!(draft.stages[0], json!({ "x": 450, "y": 450, "lod": 2 }));
        assert_eq!(draft.stages[1], json!({ "x": 850, "y": 900, "lod": 1 }));
        draft.remove(1);
        assert_eq!((draft.stages.len(), draft.default), (1, 0));
        draft.remove(0);
        assert_eq!(draft.stages.len(), 1, "a mouse keeps one stage");
    }
}
