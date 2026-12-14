//! A device's Overview tab: the settings changed most, what the mouse says
//! about itself, and its battery over this session. Only what the mouse reports
//! is shown.

use super::*;
use super::widgets::panel;

impl AppView {
    pub(super) fn render_status_banner(&self, key: &str, r: &DeviceReadout, cx: &mut Context<Self>) -> Option<Div> {
        let note = r.status_banner_text()?;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let key_owned = key.to_string();
        let title = if !r.settings_ready {
            "Device settings unavailable"
        } else {
            "Device notice"
        };
        Some(
            panel(cx)
                .border_color(Hsla { a: 0.35, ..accent })
                .bg(Hsla { a: 0.06, ..accent })
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(crate::i18n::t(title)),
                                )
                                .child(div().text_sm().text_color(muted).child(crate::i18n::lookup(&note).map(str::to_string).unwrap_or(note))),
                        )
                        .child(
                            Button::new("status-banner-reconnect")
                                .compact()
                                .label(crate::i18n::t("Reconnect"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.connect_tile(&key_owned, false, cx);
                                })),
                        ),
                ),
        )
    }

    pub(super) fn render_device_overview(&self, key: &str, r: &DeviceReadout, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();
        if let Some(banner) = self.render_status_banner(key, r, cx) {
            col = col.child(banner);
        }
        if let Some(game) = self.locked_game() {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::tf(
                "Locked while {game} is running - these are your game profile's settings, and they're editable again once the game closes.",
                &[("game", &game)],
            )));
        }
        if let Some(quick) = self.render_quick_settings(r, cx) {
            col = col.child(quick);
        }

        let mut facts: Vec<(&str, String)> = Vec::new();
        if let Some(connection) = &r.connection {
            facts.push(("Connection", crate::i18n::lookup(connection).map(str::to_string).unwrap_or_else(|| connection.clone())));
        }
        if let Some(battery) = r.battery {
            let charging = if r.charging { crate::i18n::t(" · charging") } else { "" };
            facts.push(("Battery", format!("{battery:.0}%{charging}")));
        }
        if let Some(mode) = &r.mode {
            facts.push(("Memory mode", crate::i18n::lookup(mode).map(str::to_string).unwrap_or_else(|| mode.clone())));
        }
        for version in &r.firmware {
            facts.push((
                "Firmware",
                version
                    .strip_prefix("Firmware ")
                    .map(|rest| crate::i18n::tf("Firmware {version}", &[("version", rest)]))
                    .unwrap_or_else(|| version.clone()),
            ));
        }
        if !facts.is_empty() {
            let mut card = panel(cx).child(card_title("Device", cx));
            for (i, (name, value)) in facts.into_iter().enumerate() {
                if i > 0 {
                    card = card.child(super::device_page::divider(cx));
                }
                card = card.child(
                    h_flex()
                        .justify_between()
                        .gap_4()
                        .text_sm()
                        .child(div().text_color(muted).child(crate::i18n::lookup(name).unwrap_or(name)))
                        .child(div().text_color(fg).child(value)),
                );
            }
            col = col.child(card);
        }

        if r.battery.is_some() {
            col = col.child(self.render_battery_graph(key, r.charging, cx));
        }

        if self.devices.writing.is_some() && self.settings.instant_apply {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(self.progress_label("Applying…"))));
        }
        if let Some(error) = &self.devices.write_error {
            col = col.child(div().text_sm().text_color(cx.theme().danger).child(crate::i18n::tf("Could not apply: {error}", &[("error", error)])));
        }
        col.into_any_element()
    }

    /// Sensitivity, polling rate, lift-off and surface in one card; none if the
    /// mouse offers nothing of them.
    fn render_quick_settings(&self, r: &DeviceReadout, cx: &mut Context<Self>) -> Option<Div> {
        let fg = cx.theme().foreground;
        let staged = &self.devices.staged;
        let mut rows: Vec<Div> = Vec::new();

        // A mouse with several DPI stages picks one; others, including one
        // holding a single stage, set a number.
        let picker = r.tabs.performance.iter().flat_map(|s| &s.controls).find(|c| c.id == "perf.dpiStage");
        if let Some(picker) = picker {
            rows.push(div().child(self.render_control(picker, cx)));
        } else if let (Some(current), Some(c)) = (r.dpi.filter(|d| *d > 0.0), &r.controls) {
            let (min, max, step) = (c.dpi.min, c.dpi.max, c.dpi.step.max(1.0));
            let options = c.dpi.options.clone();
            let shown = self.devices.dpi_pending.or(staged.dpi).unwrap_or(current);
            let cur_y = r.dpi_y.unwrap_or(current);
            let set = move |this: &mut Self, x: f64, cx: &mut Context<Self>| {
                let y = this.devices.unlinked_axes.then(|| this.devices.staged.dpi_y.unwrap_or(cur_y));
                this.edit_dpi(x, y, cx);
            };
            let nudge = |id: &'static str, label: &'static str, by: f64, cx: &mut Context<Self>| {
                let options = options.clone();
                Button::new(id).compact().label(label).on_click(cx.listener(move |this, _, _, cx| {
                    let from = this.devices.dpi_pending.or(this.devices.staged.dpi).unwrap_or(current);
                    let next = if by > 0.0 {
                        options.iter().copied().find(|o| *o > from).unwrap_or(from + by)
                    } else {
                        options.iter().rev().copied().find(|o| *o < from).unwrap_or(from + by)
                    }
                    .clamp(min, max);
                    if this.settings.instant_apply && this.editing_profile().is_none() && this.locked_game().is_none() {
                        this.devices.dpi_pending = Some(next);
                    }
                    set(this, next, cx);
                }))
            };
            let stepper = h_flex()
                .gap_3()
                .items_center()
                .child(nudge("overview-dpi-down", "−", -step, cx))
                .child(
                    div()
                        .min_w(px(96.))
                        .text_center()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(format!("{shown:.0}")),
                )
                .child(nudge("overview-dpi-up", "+", step, cx));
            let mut presets = segmented(cx);
            for preset in c.dpi_presets.iter().copied().filter(|p| *p >= min && *p <= max).take(6) {
                presets = presets.child(self.chip(
                    format!("overview-dpi-{preset}"),
                    format!("{preset:.0}"),
                    (shown - preset).abs() < 0.5,
                    cx,
                    move |this, cx| set(this, preset, cx),
                ));
            }
            rows.push(quick_row("Sensitivity (DPI)", div().flex().flex_col().gap_2().child(stepper).child(h_flex().child(presets)), cx));
        }

        if !r.polling_rates.is_empty() {
            let shown = staged.polling.or(r.polling_hz.map(|hz| hz as u32));
            let read_only = r.polling_read_only;
            let mut chips = segmented(cx);
            for rate in r.polling_rates.iter().copied() {
                chips = chips.child(self.chip(
                    format!("overview-poll-{rate}"),
                    format!("{rate} Hz"),
                    shown == Some(rate),
                    cx,
                    move |this, cx| {
                        if !read_only {
                            this.edit("pollingRate", serde_json::json!(rate), cx)
                        }
                    },
                ));
            }
            rows.push(quick_row("Polling rate", h_flex().child(chips.when(read_only, |c| c.opacity(0.45))), cx));
        }

        let lod: Vec<String> = r.lod_options.iter().filter(|o| !(r.hide_lod_low && o.as_str() == "Low")).cloned().collect();
        if !lod.is_empty() {
            let shown = staged.lod.clone().or_else(|| r.lod.clone());
            // Ignored by the mouse while surface tracking is off.
            let disabled = r.lod_requires_surface && staged.surface.as_deref().or(r.surface.as_deref()) == Some("Off");
            let mut chips = segmented(cx);
            for option in lod {
                let picked = option.clone();
                chips = chips.child(self.chip(
                    format!("overview-lod-{option}"),
                    option.clone(),
                    shown.as_deref() == Some(option.as_str()),
                    cx,
                    move |this, cx| {
                        if !disabled {
                            this.edit("liftOff", serde_json::json!(picked), cx)
                        }
                    },
                ));
            }
            rows.push(quick_row("Lift-off distance", h_flex().child(chips.when(disabled, |c| c.opacity(0.45))), cx));
        }

        // The list of modes is fixed; only a mouse reporting one has the setting.
        if let (Some(current), Some(c)) = (&r.surface, &r.controls) {
            let shown = staged.surface.clone().unwrap_or_else(|| current.clone());
            let mut chips = segmented(cx);
            for mode in c.surface_modes.iter().cloned() {
                chips = chips.child(self.chip(
                    format!("overview-surface-{mode}"),
                    mode.clone(),
                    shown == mode,
                    cx,
                    move |this, cx| this.edit("surface", serde_json::json!(mode), cx),
                ));
            }
            if !c.surface_modes.is_empty() {
                rows.push(quick_row("Gaming surface", h_flex().child(chips), cx));
            }
        }

        if rows.is_empty() {
            return None;
        }
        let mut card = panel(cx).child(card_title("Quick settings", cx));
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(super::device_page::divider(cx));
            }
            card = card.child(row);
        }
        Some(card)
    }
}

pub(super) fn card_title(title: &'static str, cx: &App) -> Div {
    div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(crate::i18n::t(title))
}

fn quick_row(label: &'static str, control: Div, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::t(label)))
        .child(control)
}
