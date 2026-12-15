//! The magnetic buttons as one card: edit both together or each on its own,
//! live travel, and each setting as a row of its values. The data comes from
//! `js/magnetic-controls.ts`.

use super::*;
use crate::hid::{MagneticButton, MagneticPanel, MagneticRange};
use serde_json::{json, Value};

/// A range with more values than this is stepped through, not listed.
const MOST_LISTED: i64 = 16;
const LABEL_W: f32 = 150.0;

/// Whether the two buttons hold the same settings.
fn matching(buttons: &[MagneticButton]) -> bool {
    buttons.windows(2).all(|pair| pair[0] == pair[1])
}

/// The highest rapid trigger the targeted buttons allow. Keychron's shares its
/// 12 levels with the actuation point.
fn rapid_max(panel: &MagneticPanel, targets: &[MagneticButton], range: MagneticRange) -> i64 {
    if panel.brand != "Keychron" {
        return range.max;
    }
    targets.iter().map(|b| 12 - b.trigger_point.unwrap_or(12)).fold(range.max, i64::min)
}

/// Keychron's advice for an actuation level: the first three trigger easily,
/// the next four are recommended, the rest need a firm press.
fn zone(position: i64) -> u32 {
    match position {
        0..=2 => 0xf06a6a,
        3..=6 => 0x4ade80,
        _ => 0xf5a524,
    }
}

impl AppView {
    pub(super) fn render_magnetic(&self, panel: &MagneticPanel, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let pair = panel.buttons.len() == 2;
        let both = pair && self.devices.magnetic_both.unwrap_or_else(|| matching(&panel.buttons));

        let mut header = h_flex()
            .items_center()
            .justify_between()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Magnetic buttons")));
        if pair {
            let mut modes = segmented(cx);
            for (label, value) in [("Both buttons", true), ("Independent", false)] {
                modes = modes.child(self.chip(format!("magnetic-mode-{label}"), label.into(), both == value, cx, move |this, cx| {
                    this.devices.magnetic_both = Some(value);
                    cx.notify();
                }));
            }
            header = header.child(modes);
        }
        let mut card = super::widgets::panel(cx).child(header);
        if let Some(travel) = Travel::from_panel(panel) {
            card = card.child(self.render_travel(&travel, cx));
        }

        let mut groups: Vec<(&str, String, Vec<MagneticButton>)> = Vec::new();
        if both {
            groups.push(("Both primary buttons", "both".into(), panel.buttons.clone()));
        } else {
            for (i, button) in panel.buttons.iter().enumerate() {
                let title = match (pair, i) {
                    (true, 0) => "Left button",
                    (true, _) => "Right button",
                    _ => "Button",
                };
                groups.push((title, i.to_string(), vec![button.clone()]));
            }
        }
        for (title, target, buttons) in groups {
            let mut heading = div()
                .flex()
                .flex_col()
                .pt_2()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t(title)));
            if both {
                // Showing one button's values for two that differ needs saying.
                let note = if matching(&panel.buttons) {
                    "Changes apply to the left and right buttons."
                } else {
                    "The buttons differ; the left one is shown. A change applies to both."
                };
                heading = heading.child(div().text_xs().text_color(muted).child(crate::i18n::t(note)));
            }
            card = card.child(super::device_page::divider(cx)).child(heading);
            card = self.magnetic_rows(card, panel, &target, &buttons, cx);
        }
        if panel.calibration_needed {
            card = card.child(div().text_xs().text_color(cx.theme().danger).child(crate::i18n::t(
                "The magnetic switches need calibrating. Do that in the web app, with the mouse on its cable.",
            )));
        }
        card.into_any_element()
    }

    fn magnetic_rows(
        &self,
        mut card: Div,
        panel: &MagneticPanel,
        target: &str,
        buttons: &[MagneticButton],
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(shown) = buttons.first() else { return card };
        let optical = shown.switch_type.as_deref() == Some("optical");
        let id = |field: &str| format!("mag.{field}.{target}");

        if panel.can_choose_switch && shown.switch_type.is_some() {
            let mut row = segmented(cx);
            for (label, kind) in [("Magnetic", "magnetic"), ("Optical", "optical")] {
                let allowed = !(kind == "magnetic" && panel.calibration_needed);
                let chosen = shown.switch_type.as_deref() == Some(kind);
                row = row.child(self.value_chip(id("switch"), label, chosen, json!(kind), allowed, cx));
            }
            card = card.child(magnetic_row("Switch", None, h_flex().child(row), cx));
        }

        if let (Some(range), Some(point)) = (panel.trigger, shown.trigger_point) {
            let values = self.magnetic_values(id("trigger"), range, Some(point), !optical, None, None, panel.brand == "Keychron", cx);
            let hint = format!("{}-{}", range.min, range.max);
            card = card.child(magnetic_row("Actuation point", Some(hint), values, cx));
        }

        if let Some(range) = panel.release {
            let separate = shown.release_point.is_some();
            // A separate release starts beside the actuation point; the mouse
            // reads 9 as "follow it", so that value is skipped.
            let first = shown.trigger_point.unwrap_or(range.min).clamp(range.min, range.max);
            let first = if first == 9 { 10 } else { first };
            let mut control = div().flex().flex_col().gap_2().child(h_flex().child(
                segmented(cx)
                    .child(self.value_chip(id("release"), "Follows actuation", !separate, Value::Null, !optical, cx))
                    .child(self.value_chip(id("release"), "Separate", separate, json!(first), !optical, cx)),
            ));
            if separate {
                control = control.child(self.magnetic_values(id("release"), range, shown.release_point, !optical, None, Some(9), false, cx));
            }
            card = card.child(magnetic_row("Release point", None, control, cx));
        }

        if let Some(range) = panel.rapid {
            let most = rapid_max(panel, buttons, range);
            let available = !optical && most >= range.min;
            let on = shown.rapid_trigger_enabled;
            let switch = segmented(cx)
                .child(self.value_chip(id("rtOn"), "Off", !on, json!(false), !optical, cx))
                .child(self.value_chip(id("rtOn"), "On", on, json!(true), available, cx));
            let values = self.magnetic_values(id("rt"), range, shown.rapid_trigger, available && on, Some(most), None, false, cx);
            let control = div().flex().flex_col().gap_2().child(h_flex().child(switch)).child(values);
            let hint = if most < range.min {
                "Lower the actuation point to use it".to_string()
            } else {
                let unit = panel.rapid_unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                format!("{}-{most}{unit}", range.min)
            };
            card = card.child(magnetic_row("Rapid trigger", Some(hint), control, cx));
        } else if shown.rapid_trigger.is_some() {
            let state = if shown.rapid_trigger_enabled { "On" } else { "Off" };
            card = card.child(magnetic_row(
                "Rapid trigger",
                Some("Change it with the mouse on its cable".to_string()),
                div().text_sm().child(crate::i18n::t(state)),
                cx,
            ));
        }
        card
    }

    /// A chip that writes `value`; faded and inert when not `allowed`.
    fn value_chip(
        &self,
        id: String,
        label: &str,
        chosen: bool,
        value: Value,
        allowed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let write = id.clone();
        self.chip(format!("{id}-{label}"), label.to_string(), chosen, cx, move |this, cx| {
            if allowed && !chosen {
                this.set_control(write.clone(), value.clone(), cx);
            }
        })
        .when(!allowed, |chip| chip.opacity(0.35))
    }

    /// Every value of a range side by side, with Keychron's advice underneath
    /// the actuation point; a long range gets − and + instead.
    #[allow(clippy::too_many_arguments)]
    fn magnetic_values(
        &self,
        id: String,
        range: MagneticRange,
        current: Option<i64>,
        enabled: bool,
        most: Option<i64>,
        skip: Option<i64>,
        advice: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let most = most.unwrap_or(range.max).min(range.max);
        if range.max - range.min >= MOST_LISTED {
            let now = current.unwrap_or(range.min);
            let less = self.value_chip(id.clone(), "−", false, json!(now - 1), enabled && now > range.min, cx);
            let more = self.value_chip(id, "+", false, json!(now + 1), enabled && now < most, cx);
            return h_flex().child(
                segmented(cx)
                    .items_center()
                    .child(less)
                    .child(div().min_w(px(48.)).text_center().text_sm().child(now.to_string()))
                    .child(more),
            );
        }
        let mut numbers = segmented(cx).w_full().flex_nowrap();
        let mut marks = h_flex().w_full().gap_1().px_0p5().items_center().h(px(6.));
        // Only the values on offer, as the web app lists them.
        for value in range.min..=most.max(range.min) {
            let chosen = current == Some(value);
            numbers = numbers.child(
                self.value_chip(id.clone(), &value.to_string(), chosen, json!(value), enabled && value <= most && skip != Some(value), cx)
                    .flex_1()
                    .flex()
                    .justify_center()
                    .px_0(),
            );
            let colour: Hsla = rgb(zone(value - range.min)).into();
            marks = marks.child(
                div()
                    .flex_1()
                    .h(px(if chosen { 5. } else { 3. }))
                    .rounded_full()
                    .bg(Hsla { a: if chosen { 1.0 } else { 0.55 }, ..colour }),
            );
        }
        let mut out = div().flex().flex_col().gap_1p5().child(numbers);
        if advice {
            let muted = cx.theme().muted_foreground;
            let words = |text: &'static str| div().flex_1().text_xs().text_color(muted).child(crate::i18n::t(text));
            out = out.child(marks).child(
                h_flex()
                    .child(words("Easy to trigger"))
                    .child(words("Recommended").text_center())
                    .child(words("Hard to trigger").text_right()),
            );
        }
        out.when(!enabled, |out| out.opacity(0.6))
    }
}

/// A setting's name on the left, its values on the right.
fn magnetic_row(label: &'static str, hint: Option<String>, control: Div, cx: &App) -> Div {
    h_flex()
        .gap_3()
        .items_start()
        .child(
            div()
                .w(px(LABEL_W))
                .flex_none()
                .pt_1()
                .flex()
                .flex_col()
                .child(div().text_sm().text_color(cx.theme().foreground).child(crate::i18n::t(label)))
                .children(hint.map(|hint| div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::lookup(&hint).map(str::to_string).unwrap_or(hint)))),
        )
        .child(control.flex_1().min_w_0())
}

#[cfg(test)]
mod tests {
    // Not `super::*`, which brings in GPUI's own `test` attribute.
    use super::{matching, rapid_max, zone};
    use crate::hid::MagneticPanel;
    use serde_json::json;

    fn panel(brand: &str) -> MagneticPanel {
        serde_json::from_value(json!({
            "brand": brand,
            "buttons": [{ "triggerPoint": 4 }, { "triggerPoint": 9 }],
            "trigger": { "min": 1, "max": 12 }, "rapid": { "min": 1, "max": 8 },
        }))
        .unwrap()
    }

    #[test]
    fn keychron_rapid_trigger_shares_the_travel() {
        let keychron = panel("Keychron");
        let rapid = keychron.rapid.unwrap();
        assert_eq!(rapid_max(&keychron, &keychron.buttons[..1], rapid), 8);
        // Both buttons: the deeper actuation point sets the limit.
        assert_eq!(rapid_max(&keychron, &keychron.buttons, rapid), 3);
        let other = panel("Lamzu");
        assert_eq!(rapid_max(&other, &other.buttons, rapid), 8);
        assert!(!matching(&keychron.buttons) && matching(&keychron.buttons[..1]));
    }

    #[test]
    fn the_advice_follows_the_web_app() {
        assert_eq!([zone(2), zone(3), zone(6), zone(7)], [0xf06a6a, 0x4ade80, 0x4ade80, 0xf5a524]);
    }
}
