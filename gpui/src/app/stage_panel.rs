//! Compact layouts for the controls that would otherwise be long lists: the DPI
//! stages (a tile each, and one editor for the picked stage) and settings that
//! come in a left and right pair (side by side). The controls themselves come
//! from `js/dpi-stages.ts` and `js/controls.ts`.

use super::controls::hex_color;
use super::*;
use crate::hid::{ControlSpec, Section};

/// Diameter of a colour swatch in the stage editor.
const SWATCH: f32 = 24.0;

impl AppView {
    pub(super) fn live_key(&self, id: &str) -> Option<String> {
        self.devices.tiles.get(self.devices.selected).map(|t| format!("{}/{id}", t.key))
    }

    pub(super) fn dpi_bounds(&self) -> Option<&crate::hid::DpiBounds> {
        match &self.devices.tiles.get(self.devices.selected)?.status {
            TileStatus::Connected(r) => r.controls.as_ref().map(|c| &c.dpi),
            _ => None,
        }
    }

    /// A slider control's value as shown: where the thumb is, if it has moved.
    fn live_value(&self, c: &ControlSpec) -> f64 {
        self.live_key(&c.id)
            .and_then(|k| self.slider_live.get(&k).copied())
            .or(c.current.as_f64())
            .unwrap_or(c.min.unwrap_or(0.0))
    }

    /// The control's slider, filling the width it is given.
    fn wide_slider(&self, c: &ControlSpec, cx: &App) -> Div {
        let slider = self.live_key(&c.id).and_then(|k| self.control_sliders.get(&k).cloned());
        div().flex_1().min_w_0().children(
            slider.map(|s| Slider::new(&s).bg(cx.theme().primary).text_color(cx.theme().foreground)),
        )
    }

    pub(super) fn render_dpi_stages(&self, section: &Section, presets: &[f64], cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let find = |id: String| section.controls.iter().find(|c| c.id == id);
        let active_control = find("perf.dpiStage".into());
        let active = active_control.and_then(|c| c.current.as_u64()).map(|n| n as usize);
        // Every stage has a value, editable or only shown.
        let count = (0..)
            .take_while(|i| {
                find(format!("perf.stage.x.{i}")).or_else(|| find(format!("perf.info.stage{i}"))).is_some()
            })
            .count();
        let picked = self.devices.stage_picked.filter(|i| *i < count).or(active).unwrap_or(0).min(count.saturating_sub(1));

        let mut header = h_flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Sensitivity (DPI)")));
        if let Some(c) = find("perf.stageCount".into()) {
            let (now, most) = (c.current.as_u64().unwrap_or(count as u64), c.options.len() as u64);
            let step = |label: &'static str, to: u64, enabled: bool, cx: &mut Context<Self>| {
                let id = c.id.clone();
                Button::new(SharedString::from(format!("stages{label}")))
                    .compact()
                    .label(label)
                    .disabled(!enabled)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_control(id.clone(), serde_json::json!(to), cx)))
            };
            let fewer = step("−", now.saturating_sub(1), now > 1, cx);
            let more = step("+", now + 1, now < most, cx);
            let words = if now == 1 { crate::i18n::t("1 stage").to_string() } else { crate::i18n::tf("{now} stages", &[("now", &now.to_string())]) };
            header = header.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(fewer)
                    .child(div().min_w(px(64.)).text_center().text_sm().text_color(muted).child(words))
                    .child(more),
            );
        }

        let mut tiles = h_flex().gap_2().flex_wrap();
        for i in 0..count {
            let value = match find(format!("perf.stage.x.{i}")) {
                Some(x) => {
                    let x = self.live_value(x);
                    match find(format!("perf.stage.y.{i}")).map(|y| self.live_value(y)) {
                        Some(y) if y != x => format!("{x:.0} / {y:.0}"),
                        _ => format!("{x:.0}"),
                    }
                }
                None => find(format!("perf.info.stage{i}"))
                    .and_then(|c| c.current.as_str())
                    .unwrap_or_default()
                    .trim_end_matches(" DPI")
                    .to_string(),
            };
            let dot = find(format!("perf.stageColor.{i}")).and_then(|c| c.current.as_str()).map(hex_color);
            let selected = i == picked;
            tiles = tiles.child(
                div()
                    .id(("dpi-stage", i))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(104.))
                    .gap_0p5()
                    .p_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected { Hsla { a: 0.7, ..accent } } else { Hsla { a: 0.0, ..accent } })
                    .bg(if selected { Hsla { a: 0.14, ..accent } } else { Hsla { a: 0.05, ..fg } })
                    .when(!selected, |tile| tile.hover(move |tile| tile.bg(Hsla { a: 0.09, ..fg })))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.devices.stage_picked = Some(i);
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .children(dot.map(|colour| div().size(px(8.)).rounded_full().bg(colour)))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::tf("Stage {n}", &[("n", &(i + 1).to_string())]))),
                    )
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(value))
                    .child(
                        div()
                            .h(px(16.))
                            .text_xs()
                            .text_color(accent)
                            .children((active == Some(i)).then_some(crate::i18n::t("Active"))),
                    ),
            );
        }

        let mut editor = div().flex().flex_col().gap_3();
        let x = find(format!("perf.stage.x.{picked}"));
        let y = find(format!("perf.stage.y.{picked}"));
        let differing = match (x, y) {
            (Some(xc), Some(yc)) => xc
                .current
                .as_f64()
                .zip(yc.current.as_f64())
                .is_some_and(|(xv, yv)| (xv - yv).abs() >= 0.5),
            _ => false,
        };
        let unlinked = self.devices.unlinked_axes || differing;
        if let (Some(xc), Some(yc)) = (x, y) {
            let x_val = self.live_value(xc);
            let y_id = yc.id.clone();
            let y_live_key = self.live_key(&yc.id);
            let linked_now = !unlinked;
            editor = editor.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().text_color(muted).child(crate::i18n::t("Link X / Y")))
                    .child(
                        Switch::new("stage-dpi-link")
                            .checked(linked_now)
                            .on_change(cx.listener(move |this, linked: &bool, _, cx| {
                                this.devices.unlinked_axes = !*linked;
                                if *linked {
                                    let y_pending = y_live_key
                                        .as_ref()
                                        .and_then(|yk| this.slider_live.remove(yk))
                                        .is_some();
                                    if differing || y_pending {
                                        if let Some(yk) = &y_live_key {
                                            *this.slider_seqs.entry(yk.clone()).or_insert(0) += 1;
                                        }
                                        this.set_control(y_id.clone(), serde_json::json!(x_val), cx);
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(xc) = x {
            editor = editor.child(self.stage_slider(if unlinked && y.is_some() { "X" } else { "DPI" }, xc, cx));
        }
        if unlinked {
            if let Some(yc) = y {
                editor = editor.child(self.stage_slider("Y", yc, cx));
            }
        }
        // Presets set one value, so only when axes are linked or there is only one axis.
        if let Some(xc) = x.filter(|_| !unlinked || y.is_none()) {
            let (least, most) = (xc.min.unwrap_or(0.0), xc.max.unwrap_or(f64::MAX));
            let now = self.live_value(xc);
            let mut row = segmented(cx);
            for preset in presets.iter().copied().filter(|p| *p >= least && *p <= most) {
                let id = xc.id.clone();
                row = row.child(self.chip(
                    format!("stage-preset-{preset}"),
                    format!("{preset:.0}"),
                    (now - preset).abs() < 0.5,
                    cx,
                    move |this, cx| {
                        if let Some(key) = this.live_key(&id) {
                            this.reset_slider(&key);
                        }
                        this.set_control(id.clone(), serde_json::json!(preset), cx)
                    },
                ));
            }
            editor = editor.child(h_flex().pl(px(60.)).child(row));
        }
        if let Some(c) = find(format!("perf.stageColor.{picked}")) {
            let mut swatches = h_flex().gap_2().flex_wrap();
            for option in &c.options {
                let Some(hex) = option.value.as_str() else { continue };
                let (id, value) = (c.id.clone(), option.value.clone());
                let chosen = c.current == option.value;
                swatches = swatches.child(
                    div()
                        .id(SharedString::from(format!("stage-colour-{hex}")))
                        .cursor_pointer()
                        .size(px(SWATCH))
                        .rounded_full()
                        .border_2()
                        .border_color(if chosen { fg } else { Hsla { a: 0.0, ..fg } })
                        .bg(hex_color(hex))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_control(id.clone(), value.clone(), cx))),
                );
            }
            editor = editor.child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(div().w(px(48.)).text_sm().text_color(muted).child(crate::i18n::t("Colour")))
                    .child(swatches),
            );
        }
        if let Some(c) = active_control.filter(|_| active != Some(picked)) {
            let id = c.id.clone();
            editor = editor.child(
                h_flex().justify_end().child(
                    Button::new("use-stage")
                        .compact()
                        .label(crate::i18n::tf("Use stage {n}", &[("n", &(picked + 1).to_string())]))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_control(id.clone(), serde_json::json!(picked), cx)
                        })),
                ),
            );
        }

        panel(cx).child(header).child(tiles).child(editor).into_any_element()
    }

    /// Label, −, slider, +, value: one axis of the picked stage.
    fn stage_slider(&self, label: &'static str, c: &ControlSpec, cx: &mut Context<Self>) -> Div {
        let now = self.live_value(c);
        let step = c.step.unwrap_or(1.0);
        let (least, most) = (c.min.unwrap_or(0.0), c.max.unwrap_or(f64::MAX));
        let nudge = |sign: f64, text: &'static str, cx: &mut Context<Self>| {
            let (id, key) = (c.id.clone(), self.live_key(&c.id).unwrap_or_default());
            let next = self.dpi_bounds().map_or(now + sign * step, |d| d.nudge(now, sign * step)).clamp(least, most);
            Button::new(SharedString::from(format!("nudge{text}-{id}")))
                .compact()
                .label(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.schedule_control(id.clone(), key.clone(), next, serde_json::json!(next), cx)
                }))
        };
        let less = nudge(-1.0, "−", cx);
        let more = nudge(1.0, "+", cx);
        let value_widget: AnyElement = match self.live_key(&c.id).and_then(|k| self.text_controls.dpi_inputs.get(&k)) {
            Some((_, state, _)) => div().w(px(76.)).child(gpui_kit::component::input::Input::new(state)).into_any_element(),
            None => div()
                .w(px(72.))
                .text_right()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(format!("{now:.0}"))
                .into_any_element(),
        };
        h_flex()
            .gap_3()
            .items_center()
            .child(div().w(px(48.)).text_sm().text_color(cx.theme().muted_foreground).child(label))
            .child(less)
            .child(self.wide_slider(c, cx))
            .child(more)
            .child(value_widget)
    }

    /// Two sections that mirror each other, as columns.
    pub(super) fn render_section_pair(&self, left: &Section, right: &Section, cx: &mut Context<Self>) -> AnyElement {
        let column = |section: &Section, cx: &mut Context<Self>| {
            let mut card = panel(cx).flex_1().min_w_0().child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(crate::i18n::lookup(&section.title).map(str::to_string).unwrap_or_else(|| section.title.clone())),
            );
            for control in &section.controls {
                card = card.child(self.render_narrow_control(control, cx));
            }
            card
        };
        let left = column(left, cx);
        let right = column(right, cx);
        h_flex().gap_3().items_start().child(left).child(right).into_any_element()
    }

    /// A control for half the width: sliders and choices go under their label,
    /// and descriptions are left out.
    fn render_narrow_control(&self, c: &ControlSpec, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let label = div().flex_1().min_w_0().text_sm().text_color(fg).child(crate::i18n::lookup(&c.label).map(str::to_string).unwrap_or_else(|| c.label.clone()));
        let stacked = |head: Div, body: AnyElement| div().flex().flex_col().gap_2().child(head).child(body);
        match c.kind.as_str() {
            "number" | "stepped" => {
                let shown = if c.kind == "stepped" {
                    let index = self
                        .live_key(&c.id)
                        .and_then(|k| self.slider_live.get(&k).map(|v| *v as usize))
                        .or_else(|| c.options.iter().position(|o| o.value == c.current))
                        .unwrap_or(0);
                    c.options.get(index).map(|o| o.label.clone()).unwrap_or_default()
                } else {
                    let now = self.live_value(c);
                    let places = c.decimals.unwrap_or(0);
                    let unit = c.unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                    match &c.zero_label {
                        Some(zero) if now <= c.min.unwrap_or(0.0) => zero.clone(),
                        _ => format!("{now:.places$}{unit}"),
                    }
                };
                let head = h_flex().gap_2().child(label).child(div().text_sm().text_color(muted).child(crate::i18n::lookup(&shown).map(str::to_string).unwrap_or(shown)));
                stacked(head, self.wide_slider(c, cx).into_any_element()).into_any_element()
            }
            "choice" if c.options.len() <= 4 => {
                let mut row = segmented(cx);
                for option in &c.options {
                    let (id, value) = (c.id.clone(), option.value.clone());
                    row = row.child(self.chip(
                        format!("{id}-{}", option.label),
                        option.label.clone(),
                        c.current == option.value,
                        cx,
                        move |this, cx| this.set_control(id.clone(), value.clone(), cx),
                    ));
                }
                stacked(h_flex().child(label), h_flex().child(row).into_any_element()).into_any_element()
            }
            // Switches, long lists and plain facts already fit.
            _ => {
                let mut bare = c.clone();
                bare.description = None;
                self.render_control(&bare, cx)
            }
        }
    }
}
