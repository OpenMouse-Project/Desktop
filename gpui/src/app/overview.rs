//! The Overview page.

use super::*;

/// Compact card width on the Overview page (matches the WebUI card proportions
/// so a single device never stretches into a giant full-window box).
pub(super) const CARD_W: f32 = 380.0;
pub(super) const CARD_ART_SIDE: f32 = 270.0;

impl AppView {
    /// Overview: the connected mouse and its artwork, read through the shared
    /// protocol drivers (`crate::hid`).
    pub(super) fn render_overview(&self, view_width: f32, view_height: f32, cx: &mut Context<Self>) -> AnyElement {
        if let Some((plugin_id, device_id)) = &self.plugin_device_open {
            return self.render_plugin_device_page(plugin_id, device_id, cx);
        }
        if let (Some(serial), Some(panel)) = (&self.goxlr_device, &self.goxlr_panel) {
            return self.render_goxlr_page(serial, panel.clone(), cx);
        }
        if let Some(tile) = self
            .devices
            .open
            .as_ref()
            .and_then(|key| self.devices.tiles.iter().find(|t| &t.key == key))
        {
            return self.render_device_page(tile, view_width, view_height, cx);
        }
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let devices = &self.devices;
        let goxlrs = if self.settings.is_plugin_enabled(crate::plugins::PLUGIN_ID_GOXLR) { super::goxlr::connected() } else { Vec::new() };
        let total = devices.tiles.len() + goxlrs.len();

        let header = h_flex()
            .justify_between()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::t("Overview")),
                    )
                    .child(div().text_sm().text_color(muted).child(match total {
                        0 => crate::i18n::t("No mouse connected").to_string(),
                        1 => crate::i18n::t("1 supported device found").to_string(),
                        n => crate::i18n::tf(
                            "{n} supported devices found",
                            &[("n", &n.to_string())],
                        ),
                    })),
            );

        let body: AnyElement = if devices.tiles.is_empty() && !goxlrs.is_empty() {
            let (card_w, art_side) = self.card_size(view_width);
            let mut grid = div().my_auto().flex().flex_row().flex_wrap().justify_center().gap_4().w_full();
            for card in self.goxlr_cards(&goxlrs, card_w, art_side, cx) {
                grid = grid.child(card);
            }
            grid.into_any_element()
        } else if let Some(tile) = devices.tiles.get(devices.selected) {
            let mut stats = div().flex().flex_row().flex_wrap().gap_2();
            let stat = |label: &str, value: String| {
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w(px(110.))
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .child(div().text_xs().text_color(muted).child(crate::i18n::lookup(label).map(str::to_string).unwrap_or_else(|| label.to_string())))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(value),
                    )
            };
            let mut tags = h_flex().gap_1().child(Tag::secondary().small().child(tile.display_brand.clone()));
            let mut details = div().flex().flex_col().gap_3().flex_1().min_w_0();
            match &tile.status {
                TileStatus::Connected(r) => {
                    if let Some(c) = &r.connection {
                        tags = tags.child(accent_badge(c.clone(), cx.theme().primary, cx.theme().foreground));
                    }
                    if let Some(b) = r.battery {
                        let fill = (b / 100.0).clamp(0.0, 1.0) as f32;
                        details = details.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div().text_sm().text_color(muted).child(crate::i18n::tf(
                                        "Battery {percent}%{charging}",
                                        &[
                                            ("percent", &format!("{b:.0}")),
                                            ("charging", if r.charging { crate::i18n::t(" · charging") } else { "" }),
                                        ],
                                    )),
                                )
                                .child(
                                    div()
                                        .h(px(8.))
                                        .w_full()
                                        .max_w(px(320.))
                                        .rounded_full()
                                        .bg(Hsla { a: 0.25, ..cx.theme().muted_foreground })
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(fill))
                                                .rounded_full()
                                                .bg(cx.theme().primary),
                                        ),
                                ),
                        );
                    }
                    if let Some(d) = r.dpi {
                        stats = stats.child(stat("DPI", format!("{d:.0}")));
                    }
                    // A fixed-rate pipeline (Starlight X) has no rate to show, only its name.
                    if r.polling_read_only && r.polling_rates.is_empty() {
                        stats = stats.child(stat("Polling rate", "Perfect Polling".to_string()));
                    } else if let Some(hz) = r.polling_hz {
                        stats = stats.child(stat("Polling rate", format!("{hz:.0} Hz")));
                    }
                    if !r.firmware.is_empty() {
                        stats = stats.child(stat(
                            "Firmware",
                            r.firmware
                                .iter()
                                .map(|version| {
                                    version
                                        .strip_prefix("Firmware ")
                                        .map(|rest| crate::i18n::tf("Firmware {version}", &[("version", rest)]))
                                        .unwrap_or_else(|| version.clone())
                                })
                                .collect::<Vec<_>>()
                                .join(" · "),
                        ));
                    }
                    details = details.child(stats);
                }
                TileStatus::Connecting => {
                    details = details.child(div().text_sm().text_color(muted).child(crate::i18n::t("Connecting…")));
                }
                TileStatus::Failed(error) => {
                    details = details
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().danger)
                                .child(crate::i18n::tf("Could not read this device: {error}", &[("error", &super::device_io::display_failed_error(error))])),
                        )
                        .child({
                            let key = tile.key.clone();
                            Button::new("retry")
                                .compact()
                                .label(crate::i18n::t("Try again"))
                                .on_click(cx.listener(move |this, _, _, cx| this.connect_tile(&key, false, cx)))
                        });
                }
                TileStatus::Idle => {
                    details = details.child({
                        let key = tile.key.clone();
                        Button::new("connect")
                            .compact()
                            .label(crate::i18n::t("Connect"))
                            .on_click(cx.listener(move |this, _, _, cx| this.connect_tile(&key, false, cx)))
                    });
                }
            }
            let hero = h_flex()
                .gap_5()
                .items_start()
                .p_4()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(if tile.name.is_empty() {
                                            crate::i18n::t("Unknown device").to_string()
                                        } else {
                                            tile.name.clone()
                                        }),
                                )
                                .child(tags),
                        )
                        .child(details),
                );

            // Compact fixed-width cards that wrap naturally, matching the WebUI
            // overview instead of stretching one card across the whole window.
            let (card_w, art_side) = self.card_size(view_width);
            let mut grid = div().flex().flex_row().flex_wrap().justify_center().gap_4().w_full();
            for (i, t) in devices.tiles.iter().enumerate() {
                if self.hidden_twin(i) {
                    continue;
                }
                let key = t.key.clone();
                let active = i == devices.selected;
                let (status_line, status_color) = match &t.status {
                    TileStatus::Idle => (crate::i18n::t("Click to connect").to_string(), muted),
                    TileStatus::Connecting => (crate::i18n::t("Connecting…").to_string(), muted),
                    // A wireless mouse that is off or asleep answers nothing; say what to do.
                    TileStatus::Failed(error) if super::device_io::asleep(t.keyboard, error) => {
                        (crate::i18n::t("Asleep or out of range - wake to retry").to_string(), cx.theme().danger)
                    }
                    TileStatus::Failed(_) => (crate::i18n::t("Couldn't connect - click to retry").to_string(), cx.theme().danger),
                    TileStatus::Connected(_) => (crate::i18n::t("Connected").to_string(), muted),
                };
                let kind_label = crate::i18n::t(if t.keyboard { "Keyboard" } else { "Mouse" });
                let subtitle = if t.display_brand.trim().is_empty() {
                    kind_label.to_string()
                } else {
                    format!("{} · {kind_label}", t.display_brand)
                };
                // Connection, battery and polling rate on one tidy line.
                let mut facts = h_flex().h(px(22.)).gap_3().items_center().text_xs().text_color(status_color);
                match &t.status {
                    TileStatus::Connected(r)
                        if r.connection.is_some() || r.battery.is_some() || r.polling_hz.is_some() =>
                    {
                        if let Some(c) = &r.connection {
                            facts = facts.child(super::status_icons::connection(c, cx));
                        }
                        if let Some(b) = r.battery {
                            facts = facts.child(super::status_icons::battery(b, r.charging, cx));
                        }
                        if let Some(hz) = r.polling_hz {
                            facts = facts.child(div().text_xs().text_color(muted).child(format!("{hz:.0} Hz")));
                        }
                    }
                    _ => facts = facts.child(div().truncate().child(status_line)),
                }
                let is_connected = matches!(t.status, TileStatus::Connected(_));
                let is_connecting = matches!(t.status, TileStatus::Connecting);
                let action_label = crate::i18n::t(match &t.status {
                    TileStatus::Connected(_) => "Configure",
                    TileStatus::Connecting => "Connecting…",
                    TileStatus::Failed(_) => "Retry",
                    TileStatus::Idle => "Connect",
                });
                let status_pill = is_connected.then(|| {
                    let accent = cx.theme().primary;
                    h_flex()
                        .flex_none()
                        .gap_1p5()
                        .items_center()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(Hsla { a: 0.14, ..accent })
                        .child(div().size(px(6.)).rounded_full().bg(accent))
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(accent).child(crate::i18n::t("Connected")))
                });
                let open_key = key.clone();
                let btn_key = key.clone();
                let action_btn = Button::new(SharedString::from(format!("tile-action-{}", t.key)))
                    .w_full()
                    .compact()
                    .when(is_connected, |b| b.primary())
                    .disabled(is_connecting)
                    .label(action_label)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_device(&btn_key, cx)));

                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("tile-{}", t.key)))
                        .w(px(card_w))
                        .flex_none()
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .p_5()
                        .rounded_xl()
                        .border_1()
                        .border_color(if active { cx.theme().primary } else { Hsla { a: 0.55, ..border } })
                        // A faint lift off the page, derived from the text colour so
                        // it is a surface in every theme (`muted` is a text tone
                        // in the Matt palettes).
                        .bg(Hsla { a: 0.06, ..fg })
                        .hover(|this| this.bg(Hsla { a: 0.10, ..fg }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .items_start()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .text_lg()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(fg)
                                                        .truncate()
                                                        .child(if t.name.is_empty() {
                                                            crate::i18n::t("Unknown device").to_string()
                                                        } else {
                                                            t.name.clone()
                                                        }),
                                                )
                                                .child(div().text_xs().text_color(muted).truncate().child(subtitle)),
                                        )
                                        .children(status_pill),
                                )
                                .child(facts),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(art_side + 16.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(self.device_art(t, art_side, 1.3)),
                        )
                        .child(action_btn)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_device(&open_key, cx))),
                );
            }
            for card in self.goxlr_cards(&goxlrs, card_w, art_side, cx) {
                grid = grid.child(card);
            }
            let col = div()
                .my_auto()
                .flex()
                .flex_col()
                .gap_4()
                .child(grid)
                .when(SHOW_DEVICE_DETAILS, |col| col.child(hero));
            col.into_any_element()
        } else {
            let message = match (&devices.error, devices.scanning) {
                (Some(error), _) => crate::i18n::tf("Could not scan for devices: {error}", &[("error", error)]),
                (None, true) => crate::i18n::t("Looking for devices…").to_string(),
                (None, false) => crate::i18n::t("No supported mouse or keyboard found. Plug one in and it will appear here.").to_string(),
            };
            div()
                .p_6()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .text_sm()
                .text_color(muted)
                .child(message)
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_4()
            .overflow_y_scrollbar()
            .child(header)
            .when(!self.hid_blocked.is_empty() || self.udev_outdated, |col| {
                col.child(self.render_udev_card(cx))
            })
            .child(body)
            .children(self.render_plugin_device_cards(cx))
            .into_any_element()
    }

    fn card_size(&self, view_width: f32) -> (f32, f32) {
        let sidebar = self.sidebar_width();
        let avail = (view_width - sidebar - 2.0 * PAGE_PAD).max(220.0);
        let scale = ((view_width - sidebar) / 1656.0).clamp(0.85, 1.2);
        let card_w = (CARD_W * scale).min(avail).floor();
        (card_w, (CARD_ART_SIDE * card_w / CARD_W).floor())
    }

    fn goxlr_cards(&self, goxlrs: &[(String, &'static str, bool)], card_w: f32, art_side: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;
        goxlrs
            .iter()
            .map(|(serial, name, mini)| {
                let open = |serial: String| {
                    move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                        this.goxlr_device = Some(serial.clone());
                        this.close_goxlr_panel(window, cx);
                        cx.notify();
                    }
                };
                let pill = h_flex()
                    .flex_none()
                    .gap_1p5()
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(Hsla { a: 0.14, ..accent })
                    .child(div().size(px(6.)).rounded_full().bg(accent))
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(accent).child(crate::i18n::t("Connected")));
                let picture = match super::goxlr::card_picture(serial) {
                    Some(picture) => img(picture),
                    None => img(super::goxlr::art(*mini)),
                };
                div()
                    .id(SharedString::from(format!("goxlr-tile-{serial}")))
                    .w(px(card_w))
                    .flex_none()
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(Hsla { a: 0.55, ..border })
                    .bg(Hsla { a: 0.06, ..fg })
                    .hover(|this| this.bg(Hsla { a: 0.10, ..fg }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_start()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .min_w_0()
                                            .flex_1()
                                            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(*name))
                                            .child(div().text_xs().text_color(muted).truncate().child("TC-Helicon · Mixer")),
                                    )
                                    .child(pill),
                            )
                            .child(h_flex().h(px(22.)).items_center().text_xs().text_color(muted).child("USB")),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(art_side + 16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(picture.w(px(art_side)).h(px(art_side)).object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("goxlr-action-{serial}")))
                            .w_full()
                            .compact()
                            .primary()
                            .label(crate::i18n::t("Configure"))
                            .on_click(cx.listener(open(serial.clone()))),
                    )
                    .on_click(cx.listener(open(serial.clone())))
                    .into_any_element()
            })
            .collect()
    }

    fn render_goxlr_page(&self, serial: &str, panel: Entity<super::goxlr::GoxlrPanel>, cx: &mut Context<Self>) -> AnyElement {
        let serial = &panel.read(cx).serial().unwrap_or_else(|| serial.to_string());
        let name = super::goxlr::connected().into_iter().find(|(s, ..)| s == serial).map_or("GoXLR", |(_, name, _)| name);
        let header = h_flex()
            .gap_3()
            .items_center()
            .child(
                Button::new("goxlr-back")
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .accessibility_label("Back to devices")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.devices.open = None;
                        this.goxlr_device = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(name))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!("TC-Helicon · {serial}"))),
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_4()
            .overflow_hidden()
            .child(header.flex_none())
            .child(panel)
            .into_any_element()
    }

    /// Copy for the Linux udev card and popup: distinguish an actively blocked
    /// device from an older mouse-only rule that just lacks keyboard support.
    fn udev_prompt_copy(&self) -> (&'static str, &'static str, &'static str) {
        if !self.hid_blocked.is_empty() {
            (
                "Device access is blocked",
                "Linux needs a udev rule to let OpenMouse Desktop open supported mice and keyboards. Fixing it asks for your password once.",
                "Fix permissions",
            )
        } else {
            (
                "Update device permissions",
                "OpenMouse Desktop now supports keyboards on Linux and needs an updated udev rule to reach them. Updating it asks for your password once.",
                "Update permissions",
            )
        }
    }

    fn render_udev_failure(&self, copy_id: &'static str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let UdevFix::Failed { error, command } = &self.udev_fix else {
            return Vec::new();
        };
        let muted = cx.theme().muted_foreground;
        let mut items = vec![
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error.clone())
                .into_any_element(),
        ];
        if let Some(command) = command.clone() {
            items.push(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(div().flex_1().truncate().child(crate::i18n::t("Or run it in a terminal")))
                    .child(
                        Button::new(copy_id)
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .label(crate::i18n::t("Copy command"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                                this.show_toast("Copied udev install command", false, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        items
    }

    /// Linux-only modal popup shown on any page when a mouse/keyboard is
    /// blocked by permissions or an older mouse-only udev rule needs updating,
    /// so existing users who update without re-running the installer see it.
    pub(super) fn render_udev_prompt(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.udev_prompt_dismissed || self.confirm.is_some() || self.app_picker.is_some() {
            return None;
        }
        let blocked = !self.hid_blocked.is_empty();
        let outdated = self.udev_outdated && !self.settings.udev_update_dismissed;
        if !blocked && !outdated {
            return None;
        }
        let running = matches!(self.udev_fix, UdevFix::Running);
        let (title, detail, action) = self.udev_prompt_copy();
        let failure = self.render_udev_failure("udev-prompt-copy-command", cx);
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .child(
                Button::new("udev-prompt-dismiss")
                    .ghost()
                    .label(crate::i18n::t("Dismiss"))
                    .disabled(running)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.udev_prompt_dismissed = true;
                        if this.hid_blocked.is_empty() && this.udev_outdated {
                            this.settings.udev_update_dismissed = true;
                            this.settings.save();
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("udev-prompt-fix")
                    .primary()
                    .label(crate::i18n::t(if running { "Waiting…" } else { action }))
                    .disabled(running)
                    .on_click(cx.listener(|this, _, _, cx| this.fix_hid_permissions(cx))),
            );
        Some(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.55 })
                .child(
                    div()
                        .w(px(460.))
                        .max_w_full()
                        .mx_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(Hsla { a: 1.0, ..cx.theme().sidebar })
                        .shadow_lg()
                        .text_color(cx.theme().foreground)
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(crate::i18n::t(title)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(crate::i18n::t(detail)),
                        )
                        .children(failure)
                        .child(buttons),
                )
                .into_any_element(),
        )
    }

    /// Linux-only card shown when USB mice, keyboards or receivers have
    /// root-only `/dev/hidraw*` permissions (or an outdated mouse-only rule):
    /// explains why, offers one-click `pkexec` install, and falls back to
    /// copying the manual terminal command if `pkexec` fails.
    fn render_udev_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let running = matches!(self.udev_fix, UdevFix::Running);
        let (title, detail, action) = self.udev_prompt_copy();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(Hsla { a: 0.06, ..fg })
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::t(title)),
                    )
                    .child(
                        Button::new("fix-hid-permissions")
                            .primary()
                            .small()
                            .label(crate::i18n::t(if running { "Waiting…" } else { action }))
                            .disabled(running)
                            .on_click(cx.listener(|this, _, _, cx| this.fix_hid_permissions(cx))),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(crate::i18n::t(detail)))
            .children(self.render_udev_failure("copy-udev-command", cx))
            .into_any_element()
    }

    fn fix_hid_permissions(&mut self, cx: &mut Context<Self>) {
        if matches!(self.udev_fix, UdevFix::Running) {
            return;
        }
        self.udev_fix = UdevFix::Running;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async {
                    crate::hid_access::install_rule().map_err(|error| {
                        let command = crate::hid_access::save_rule_files()
                            .ok()
                            .map(|dir| crate::hid_access::manual_command(&dir));
                        (error.to_string(), command)
                    })
                })
                .await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                match result {
                    Ok(()) => {
                        v.udev_fix = UdevFix::Idle;
                        v.udev_generation = v.udev_generation.wrapping_add(1);
                        v.hid_blocked.clear();
                        v.udev_outdated = false;
                        v.udev_prompt_dismissed = false;
                        if v.settings.udev_update_dismissed {
                            v.settings.udev_update_dismissed = false;
                            v.settings.save();
                        }
                        v.show_toast("Permissions updated - scanning for devices", false, cx);
                        v.scan_devices(cx);
                    }
                    Err((error, command)) => {
                        crate::logging::log(&format!("[hid] udev rule install failed: {error}"));
                        v.udev_fix = UdevFix::Failed { error, command };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
