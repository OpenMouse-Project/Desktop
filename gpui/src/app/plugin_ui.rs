//! Native GPUI renderer for declarative Rich UI pages sent by release-free
//! native sidecar plugins (e.g. hardware mixers, audio interfaces, stream decks,
//! lighting controllers).

use super::*;
use super::settings_page::{settings_card, settings_divider, settings_row};
use crate::plugins::{
    MeterMap, PluginDevice, PluginUiNode, PluginUiPage, PluginUiSection, SectionLayout,
};

/// Translate plugin-supplied UI text when a translation exists; otherwise
/// show it as the plugin sent it.
fn tr(text: &str) -> String {
    crate::i18n::lookup(text).map(str::to_string).unwrap_or_else(|| text.to_string())
}

fn device_icon(icon: Option<&str>) -> IconName {
    match icon.unwrap_or("sliders") {
        "audio" | "volume" => IconName::Volume2,
        "gamepad" => IconName::Gamepad2,
        "zap" => IconName::Zap,
        "globe" => IconName::Globe,
        "mouse" => IconName::Mouse,
        "sliders" => IconName::SlidersHorizontal,
        _ => IconName::Blocks,
    }
}

impl AppView {
    /// Renders virtual device cards registered by enabled sidecar plugins on Overview.
    pub(super) fn render_plugin_device_cards(&self, cx: &mut Context<Self>) -> Option<Div> {
        let plugin_devices = self.plugins.all_plugin_devices();
        if plugin_devices.is_empty() {
            return None;
        }
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let danger = cx.theme().danger;

        let mut grid = h_flex().flex_wrap().gap_4().items_stretch();
        for (plugin_id, dev) in plugin_devices {
            let pid_click = plugin_id.clone();
            let did_click = dev.id.clone();
            let pid_btn = plugin_id.clone();
            let did_btn = dev.id.clone();
            let is_connected = dev.status.eq_ignore_ascii_case("connected");
            let is_error = dev.status.eq_ignore_ascii_case("error");
            let status_color = if is_connected {
                accent
            } else if is_error {
                danger
            } else {
                muted
            };
            let status_label = if is_connected {
                "Connected"
            } else if is_error {
                "Error"
            } else {
                "Waiting"
            };

            grid = grid.child(
                div()
                    .id(SharedString::from(format!("plugin-dev-{plugin_id}-{}", dev.id)))
                    .w(px(320.))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_4()
                    .p_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(if is_connected {
                        Hsla { a: 0.45, ..accent }
                    } else {
                        Hsla { a: 0.55, ..border }
                    })
                    .bg(Hsla { a: 0.06, ..fg })
                    .hover(|c| c.bg(Hsla { a: 0.10, ..fg }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_start()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .gap_2p5()
                                            .items_center()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .size(px(38.))
                                                    .flex_none()
                                                    .rounded_lg()
                                                    .bg(Hsla { a: 0.14, ..accent })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(
                                                        Icon::new(device_icon(dev.icon.as_deref()))
                                                            .size(px(18.))
                                                            .text_color(accent),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(fg)
                                                            .truncate()
                                                            .child(dev.name.clone()),
                                                    )
                                                    .when(!dev.brand.is_empty(), |c| {
                                                        c.child(div().text_xs().text_color(muted).truncate().child(dev.brand.clone()))
                                                    }),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_none()
                                            .gap_1p5()
                                            .items_center()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(Hsla { a: 0.14, ..status_color })
                                            .child(div().size(px(6.)).rounded_full().bg(status_color))
                                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(status_color).child(crate::i18n::t(status_label))),
                                    ),
                            )
                            .when_some(dev.subtitle.clone(), |c, sub| {
                                c.child(div().text_xs().text_color(muted).child(tr(&sub)))
                            })
                            .when_some(dev.badge.clone(), |c, badge| {
                                c.child(h_flex().gap_1().child(Tag::secondary().small().child(tr(&badge))))
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("open-plugin-dev-{plugin_id}-{}", dev.id)))
                            .w_full()
                            .compact()
                            .when(is_connected, |b| b.primary())
                            .label(crate::i18n::t("Open"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_plugin_device(pid_btn.clone(), did_btn.clone(), cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_plugin_device(pid_click.clone(), did_click.clone(), cx);
                    })),
            );
        }

        Some(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .pt_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(crate::i18n::t("Plugin Devices")),
                )
                .child(grid),
        )
    }

    /// Full-page native GPUI view for a virtual device registered by a sidecar plugin.
    pub(super) fn render_plugin_device_page(
        &self,
        plugin_id: &str,
        device_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let plugin = self.plugins.get(plugin_id);
        let device: Option<PluginDevice> = plugin
            .and_then(|p| p.devices().into_iter().find(|d| d.id == device_id));
        let page = plugin.and_then(|p| p.ui_page(Some(device_id)));
        let meters = plugin.map(|p| p.meters()).unwrap_or_default();

        let title = page
            .as_ref()
            .and_then(|p| p.title.clone())
            .or_else(|| device.as_ref().map(|d| d.name.clone()))
            .unwrap_or_else(|| device_id.to_string());
        let subtitle = page
            .as_ref()
            .and_then(|p| p.subtitle.clone())
            .or_else(|| device.as_ref().and_then(|d| d.subtitle.clone()));

        let top = h_flex()
            .justify_between()
            .items_center()
            .child(
                Button::new("plugin-device-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label(crate::i18n::t("Overview"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_plugin_device(cx);
                    })),
            );

        let header = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(tr(&title)))
            .when_some(subtitle, |c, s| c.child(div().text_sm().text_color(muted).child(tr(&s))));

        let body = if let Some(ui_page) = page {
            self.render_declarative_ui_page(plugin_id, Some(device_id), &ui_page, &meters, cx)
        } else {
            settings_card(cx).child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(crate::i18n::t("Waiting for plugin interface…")),
            )
        };

        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(top)
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }

    /// Renders a declarative [`PluginUiPage`] (tabs + sections + interactive controls)
    /// natively in GPUI.
    pub(super) fn render_declarative_ui_page(
        &self,
        plugin_id: &str,
        device_id: Option<&str>,
        page: &PluginUiPage,
        meters: &MeterMap,
        cx: &mut Context<Self>,
    ) -> Div {
        if page.tabs.is_empty() {
            return div();
        }
        let tab_state_key = format!("{plugin_id}::{}", device_id.unwrap_or(""));
        let active_tab_id = self
            .plugin_ui_tabs
            .get(&tab_state_key)
            .filter(|id| page.tabs.iter().any(|t| &t.id == *id))
            .cloned()
            .unwrap_or_else(|| page.tabs[0].id.clone());

        let mut root = div().flex().flex_col().gap_4();

        if page.tabs.len() > 1 {
            let mut bar = segmented(cx);
            for tab in &page.tabs {
                let key = tab_state_key.clone();
                let tid = tab.id.clone();
                bar = bar.child(self.chip(
                    format!("plugin-ui-tab-{tab_state_key}-{}", tab.id),
                    tab.label.clone(),
                    tab.id == active_tab_id,
                    cx,
                    move |this, cx| {
                        this.plugin_ui_tabs.insert(key.clone(), tid.clone());
                        cx.notify();
                    },
                ));
            }
            root = root.child(h_flex().flex_wrap().child(bar));
        }

        if let Some(tab) = page.tabs.iter().find(|t| t.id == active_tab_id) {
            for (sec_idx, section) in tab.sections.iter().enumerate() {
                root = root.child(self.render_declarative_section(
                    plugin_id,
                    device_id,
                    sec_idx,
                    section,
                    meters,
                    cx,
                ));
            }
        }

        root
    }

    fn render_declarative_section(
        &self,
        plugin_id: &str,
        device_id: Option<&str>,
        sec_idx: usize,
        section: &PluginUiSection,
        meters: &MeterMap,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let mut card = settings_card(cx);

        if section.title.is_some() || section.description.is_some() {
            card = card
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .when_some(section.title.clone(), |c, t| {
                            c.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(tr(&t)))
                        })
                        .when_some(section.description.clone(), |c, d| {
                            c.child(div().text_xs().text_color(muted).child(tr(&d)))
                        }),
                )
                .child(settings_divider(cx));
        }

        let mut container = match section.layout {
            SectionLayout::Vertical => div().flex().flex_col().gap_3(),
            SectionLayout::Row => h_flex().flex_wrap().gap_4().items_end(),
            SectionLayout::Grid => h_flex().flex_wrap().gap_3().items_stretch(),
        };

        for (idx, node) in section.controls.iter().enumerate() {
            container = container.child(self.render_declarative_node(
                plugin_id,
                device_id,
                sec_idx,
                idx,
                node,
                meters,
                cx,
            ));
        }

        card.child(container)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_declarative_node(
        &self,
        plugin_id: &str,
        device_id: Option<&str>,
        sec_idx: usize,
        idx: usize,
        node: &PluginUiNode,
        meters: &MeterMap,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let danger = cx.theme().danger;
        let pid = plugin_id.to_string();
        let did = device_id.map(str::to_string);

        match node {
            PluginUiNode::Text { text, muted: is_muted, emphasis } => div()
                .text_sm()
                .when(*emphasis, |d| d.font_weight(FontWeight::SEMIBOLD))
                .text_color(if *is_muted { muted } else { fg })
                .child(tr(text))
                .into_any_element(),

            PluginUiNode::Badge { label, tone } => {
                let col = match tone.as_deref() {
                    Some("danger") => danger,
                    Some("warning") => cx.theme().warning,
                    Some("muted") => muted,
                    _ => accent,
                };
                div()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(Hsla { a: 0.14, ..col })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(col)
                    .child(tr(label))
                    .into_any_element()
            }

            PluginUiNode::Toggle { id, label, description, value } => {
                let action_id = id.clone();
                settings_row(IconName::SlidersHorizontal, label.clone(), description.clone(), cx)
                    .child(
                        Switch::new(SharedString::from(format!("pui-sw-{plugin_id}-{sec_idx}-{idx}-{id}")))
                            .checked(*value)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                this.plugins.dispatch_action(
                                    &pid,
                                    did.as_deref(),
                                    &action_id,
                                    serde_json::Value::Bool(*on),
                                );
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }

            PluginUiNode::Slider {
                id,
                label,
                min,
                max,
                step,
                value,
                unit,
                vertical,
            } => {
                let span = (max - min).max(1e-6);
                let frac = ((*value - min) / span).clamp(0.0, 1.0) as f32;
                let step = step.abs().max(1e-6);
                let dec_val = (*value - step).max(*min);
                let inc_val = (*value + step).min(*max);
                let readout = match unit {
                    Some(u) if !u.is_empty() => format!("{value:.0} {u}"),
                    _ => format!("{value:.0}"),
                };
                let (pid_d, did_d, aid_d) = (pid.clone(), did.clone(), id.clone());
                let (pid_i, did_i, aid_i) = (pid.clone(), did.clone(), id.clone());

                if *vertical {
                    // Vertical mixer fader strip (ideal for GoXLR / audio mixers).
                    div()
                        .w(px(84.))
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(Hsla { a: 0.45, ..border })
                        .bg(Hsla { a: 0.04, ..fg })
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(tr(label)))
                        .child(div().text_xs().text_color(accent).child(readout))
                        .child(
                            div()
                                .w(px(12.))
                                .h(px(140.))
                                .rounded_full()
                                .bg(Hsla { a: 0.16, ..fg })
                                .flex()
                                .flex_col()
                                .justify_end()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w_full()
                                        .h(relative(frac))
                                        .rounded_full()
                                        .bg(accent),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new(SharedString::from(format!("pui-dec-{plugin_id}-{sec_idx}-{idx}-{id}")))
                                        .compact()
                                        .label("-")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.plugins.dispatch_action(&pid_d, did_d.as_deref(), &aid_d, serde_json::json!(dec_val));
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("pui-inc-{plugin_id}-{sec_idx}-{idx}-{id}")))
                                        .compact()
                                        .label("+")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.plugins.dispatch_action(&pid_i, did_i.as_deref(), &aid_i, serde_json::json!(inc_val));
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(tr(label)))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(
                                            Button::new(SharedString::from(format!("pui-dec-{plugin_id}-{sec_idx}-{idx}-{id}")))
                                                .compact()
                                                .label("-")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.plugins.dispatch_action(&pid_d, did_d.as_deref(), &aid_d, serde_json::json!(dec_val));
                                                    cx.notify();
                                                })),
                                        )
                                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(accent).child(readout))
                                        .child(
                                            Button::new(SharedString::from(format!("pui-inc-{plugin_id}-{sec_idx}-{idx}-{id}")))
                                                .compact()
                                                .label("+")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.plugins.dispatch_action(&pid_i, did_i.as_deref(), &aid_i, serde_json::json!(inc_val));
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(8.))
                                .rounded_full()
                                .bg(Hsla { a: 0.16, ..fg })
                                .overflow_hidden()
                                .child(div().h_full().w(relative(frac)).rounded_full().bg(accent)),
                        )
                        .into_any_element()
                }
            }

            PluginUiNode::Select { id, label, description, options, value } => {
                let mut bar = segmented(cx);
                for opt in options {
                    let pid = pid.clone();
                    let did = did.clone();
                    let aid = id.clone();
                    let oid = opt.id.clone();
                    bar = bar.child(self.chip(
                        format!("pui-sel-{plugin_id}-{sec_idx}-{idx}-{id}-{}", opt.id),
                        opt.label.clone(),
                        value == &opt.id,
                        cx,
                        move |this, cx| {
                            this.plugins.dispatch_action(
                                &pid,
                                did.as_deref(),
                                &aid,
                                serde_json::Value::String(oid.clone()),
                            );
                            cx.notify();
                        },
                    ));
                }
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(tr(label)))
                    .child(h_flex().flex_wrap().child(bar))
                    .when(!description.is_empty(), |c| {
                        c.child(div().text_xs().text_color(muted).child(tr(description)))
                    })
                    .into_any_element()
            }

            PluginUiNode::Button { id, label, primary, danger: is_danger, disabled } => {
                let aid = id.clone();
                Button::new(SharedString::from(format!("pui-btn-{plugin_id}-{sec_idx}-{idx}-{id}")))
                    .compact()
                    .when(*primary, |b| b.primary())
                    .when(*is_danger, |b| b.danger())
                    .disabled(*disabled)
                    .label(tr(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.plugins.dispatch_action(&pid, did.as_deref(), &aid, serde_json::Value::Bool(true));
                        cx.notify();
                    }))
                    .into_any_element()
            }

            PluginUiNode::Meter { id, label, value, vertical } => {
                let live = meters.get(id).copied().unwrap_or(*value).clamp(0.0, 1.0);
                let fill_color = if live > 0.88 {
                    danger
                } else if live > 0.70 {
                    cx.theme().warning
                } else {
                    accent
                };
                if *vertical {
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .w(px(14.))
                                .h(px(140.))
                                .rounded_full()
                                .bg(Hsla { a: 0.14, ..fg })
                                .flex()
                                .flex_col()
                                .justify_end()
                                .overflow_hidden()
                                .child(div().w_full().h(relative(live)).rounded_full().bg(fill_color)),
                        )
                        .child(div().text_xs().text_color(muted).child(tr(label)))
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(div().text_xs().text_color(muted).child(tr(label)))
                                .child(div().text_xs().text_color(fill_color).child(format!("{:.0}%", live * 100.0))),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(8.))
                                .rounded_full()
                                .bg(Hsla { a: 0.14, ..fg })
                                .overflow_hidden()
                                .child(div().h_full().w(relative(live)).rounded_full().bg(fill_color)),
                        )
                        .into_any_element()
                }
            }

            PluginUiNode::Color { id, label, hex, presets } => {
                let current_color = crate::marketplace::parse_css_color(hex).unwrap_or(accent);
                let mut swatches = h_flex().gap_1p5().items_center().flex_wrap();
                for (p_idx, preset) in presets.iter().enumerate() {
                    let swatch_col = crate::marketplace::parse_css_color(preset).unwrap_or(accent);
                    let active = preset.eq_ignore_ascii_case(hex);
                    let pid = pid.clone();
                    let did = did.clone();
                    let aid = id.clone();
                    let val = preset.clone();
                    swatches = swatches.child(
                        div()
                            .id(SharedString::from(format!("pui-col-{plugin_id}-{sec_idx}-{idx}-{id}-{p_idx}")))
                            .size(px(22.))
                            .rounded_full()
                            .bg(swatch_col)
                            .border_2()
                            .border_color(if active { fg } else { Hsla { a: 0.35, ..border } })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.plugins.dispatch_action(
                                    &pid,
                                    did.as_deref(),
                                    &aid,
                                    serde_json::Value::String(val.clone()),
                                );
                                cx.notify();
                            })),
                    );
                }
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().size(px(18.)).rounded_md().bg(current_color).border_1().border_color(border))
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(tr(label)))
                            .child(div().text_xs().text_color(muted).child(hex.clone())),
                    )
                    .child(swatches)
                    .into_any_element()
            }

            PluginUiNode::Matrix { id, rows, cols, cells } => {
                let mut table = div().flex().flex_col().gap_1p5();
                let mut header = h_flex().gap_1p5().items_center().child(div().w(px(110.)));
                for col_name in cols {
                    header = header.child(
                        div()
                            .w(px(78.))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .truncate()
                            .child(tr(col_name)),
                    );
                }
                table = table.child(header);

                for (r_idx, row_name) in rows.iter().enumerate() {
                    let mut row_el = h_flex().gap_1p5().items_center().child(
                        div()
                            .w(px(110.))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .truncate()
                            .child(tr(row_name)),
                    );
                    for (c_idx, _col_name) in cols.iter().enumerate() {
                        let on = cells
                            .get(r_idx)
                            .and_then(|r| r.get(c_idx))
                            .copied()
                            .unwrap_or(false);
                        let pid = pid.clone();
                        let did = did.clone();
                        let aid = id.clone();
                        row_el = row_el.child(
                            div()
                                .id(SharedString::from(format!("pui-mat-{plugin_id}-{sec_idx}-{idx}-{id}-{r_idx}-{c_idx}")))
                                .w(px(78.))
                                .h(px(26.))
                                .rounded_md()
                                .border_1()
                                .border_color(if on { accent } else { Hsla { a: 0.45, ..border } })
                                .bg(if on { Hsla { a: 0.22, ..accent } } else { Hsla { a: 0.04, ..fg } })
                                .hover(move |b| b.border_color(accent))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(8.)).rounded_full().bg(if on { accent } else { Hsla { a: 0.22, ..muted } }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.plugins.dispatch_action(
                                        &pid,
                                        did.as_deref(),
                                        &aid,
                                        serde_json::json!({ "row": r_idx, "col": c_idx, "value": !on }),
                                    );
                                    cx.notify();
                                })),
                        );
                    }
                    table = table.child(row_el);
                }
                table.into_any_element()
            }
        }
    }
}
