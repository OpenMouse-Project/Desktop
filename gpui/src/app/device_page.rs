//! The page for a single device.

use super::*;

/// The selected device's detail card (battery bar, DPI, polling rate,
/// firmware) under the grid. Hidden until per-device menus exist to hold it.
pub(super) const SHOW_DEVICE_DETAILS: bool = false;

impl AppView {
    /// Per-device settings: sensitivity, polling rate, lift-off distance and
    /// gaming-surface mode, written through the shared protocol drivers.
    /// With instant apply off, edits are staged and the bottom bar applies them.
    pub(super) fn render_device_page(&self, tile: &Tile, view_width: f32, view_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let _ = view_height;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let busy = self.devices.writing.is_some();
        let staged = &self.devices.staged;

        // One quiet line under the name: brand, link and battery.
        let mut facts = h_flex().gap_3().items_center().text_sm().text_color(muted).child(tile.display_brand.clone());
        if let TileStatus::Connected(r) = &tile.status {
            if let Some(c) = &r.connection {
                facts = facts.child(super::status_icons::connection(c, cx));
            }
            if let Some(b) = r.battery {
                facts = facts.child(super::status_icons::battery(b, r.charging, cx));
            }
        }
        let header = h_flex()
            .gap_3()
            .items_center()
            .child(
                Button::new("device-back")
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .accessibility_label(crate::i18n::t("Back to devices"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.devices.open = None;
                        this.devices.write_error = None;
                        this.devices.staged = Staged::default();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(self.render_device_name(tile, cx))
                    .child(facts),
            );


        let body = self.render_device_body(tile, view_width, view_height, false, cx);

        let show_bar = !staged.is_empty();
        let apply_bar = div()
            .absolute()
            .left(px(PAGE_PAD))
            .right(px(PAGE_PAD))
            .bottom(px(PAGE_PAD))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().primary)
            .bg(cx.theme().sidebar)
            .shadow_lg()
            .child(div().text_sm().text_color(fg).child(crate::i18n::t("You have unsaved changes")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("revert")
                            .ghost()
                            .compact()
                            .label(crate::i18n::t("Revert"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.devices.staged = Staged::default();
                                this.devices.write_error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("apply-changes")
                            .compact()
                            .label(crate::i18n::t(if busy { self.progress_label("Applying…") } else { "Apply Changes" }))
                            .on_click(cx.listener(|this, _, _, cx| this.apply_staged(cx))),
                    ),
            );

        div()
            .relative()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .p_4()
                    .gap_4()
                    .overflow_hidden()
                    .child(header)
                    .child(body),
            )
            .when(show_bar, |this| this.child(apply_bar))
            .children(self.render_button_modal(cx))
            .children(self.render_macro_modal(cx))
            .into_any_element()
    }

    /// The device's two-column body (artwork and the Device card on the left, tab strip
    /// and settings panels on the right). Shared 1:1 between the Devices page
    /// and the Games profile editor (`profile_mode = true`).
    pub(super) fn render_device_body(
        &self,
        tile: &Tile,
        view_width: f32,
        view_height: f32,
        profile_mode: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let busy = !profile_mode && self.devices.writing.is_some();
        let empty_staged = Staged::default();
        let staged = if profile_mode { &empty_staged } else { &self.devices.staged };
        let instant = !profile_mode && self.settings.instant_apply;

        let heading = move |title: &str| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(crate::i18n::lookup(title).map(str::to_string).unwrap_or_else(|| title.to_string()))
        };
        let section = |title: &str, cx: &App| panel(cx).child(heading(title));

        let content: AnyElement = match &tile.status {
            TileStatus::Connected(r) if self.devices.tab == DeviceTab::Overview => self.render_device_overview(&tile.key, r, cx),
            TileStatus::Connected(r)
                if tile.keyboard
                    && (matches!(self.devices.tab, DeviceTab::Actuation | DeviceTab::Keys)
                        || (self.devices.tab == DeviceTab::Lighting && r.keyboard.lighting)) =>
            {
                if self.devices.tab == DeviceTab::Lighting && !r.tabs.keyboard_lighting.is_empty() {
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .flex_1()
                        .min_w_0()
                        .child(self.render_keyboard(cx))
                        .child(self.render_extra_tab(r, cx))
                        .into_any_element()
                } else {
                    self.render_keyboard(cx)
                }
            }
            TileStatus::Connected(r) if self.devices.tab != DeviceTab::Performance => self.render_extra_tab(r, cx),
            TileStatus::Connected(r) => {
                let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();

                if let Some(banner) = self.render_status_banner(&tile.key, r, cx) {
                    col = col.child(banner);
                }

                // Locked while a game profile is in control of this device.
                if let Some(game) = self.locked_game() {
                    col = col.child(div().text_sm().text_color(muted).child(crate::i18n::tf(
                        "Locked while {game} is running - these are your game profile's settings, and they're editable again once the game closes.",
                        &[("game", &game)],
                    )));
                }

                // Sensitivity. Hidden when the driver reports no real DPI (a
                // control whose Apply would fail), as the Tauri tab does.
                let staged_dpi = r
                    .tabs
                    .performance
                    .iter()
                    .flat_map(|s| &s.controls)
                    .any(|c| c.id.starts_with("perf.stage.x."));
                let profile_stages = r.onboard_profiles_writable
                    && r.mode.as_deref() == Some("Onboard")
                    && self.editing_profile().is_none()
                    && self.onboard().is_none_or(|list| !list.profiles.is_empty());
                if profile_stages {
                    let running = self.onboard().and_then(|list| list.profiles.iter().find(|p| p.is_current && p.crc_valid));
                    let unread = self.onboard().is_none() && !self.devices.onboard_loading;
                    let note = if self.devices.onboard_loading {
                        "Reading the profile's DPI stages…"
                    } else if unread {
                        "DPI stages haven't been read yet."
                    } else {
                        "The running profile has no DPI stages this app can edit. Pick or set up a profile on the Profiles tab."
                    };
                    match running.and_then(|p| self.render_logitech_stages(p, cx)) {
                        Some(stages) => col = col.child(stages),
                        None => col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(note))),
                    }
                    if unread {
                        col = col.child(
                            Button::new("stages-read-again")
                                .label(crate::i18n::t("Read DPI stages"))
                                .on_click(cx.listener(|this, _, _, cx| this.load_onboard_profiles(cx))),
                        );
                    }
                }
                if let (Some(current), Some(c), false) = (r.dpi.filter(|d| *d > 0.0), &r.controls, staged_dpi || profile_stages) {
                    let unlinked = r.separate_axes && self.devices.unlinked_axes;
                    let cur_y = r.dpi_y.unwrap_or(current);
                    let x_now = self.devices.dpi_pending.or(staged.dpi).unwrap_or(current);
                    let y_now = self.devices.dpi_pending_y.or(staged.dpi_y).unwrap_or(cur_y);
                    let (min, max, step) = (c.dpi.min, c.dpi.max, c.dpi.step.max(1.0));
                    let mut presets = segmented(cx);
                    for preset in c.dpi_presets.iter().copied().filter(|p| *p >= min && *p <= max) {
                        presets = presets.child(self.chip(
                            format!("dpi-preset-{preset}"),
                            format!("{preset:.0}"),
                            (x_now - preset).abs() < 0.5,
                            cx,
                            move |this, cx| {
                                let y = this.devices.unlinked_axes.then(|| this.devices.staged.dpi_y.unwrap_or(cur_y));
                                this.edit_dpi(preset, y, cx)
                            },
                        ));
                    }
                    // One stepper per axis: `axis_row(label, value, is_y)`.
                    let axis_row = |label: Option<&str>, value: f64, is_y: bool, cx: &mut Context<Self>| {
                        let (down_id, up_id) = (format!("dpi-down-{is_y}"), format!("dpi-up-{is_y}"));
                        let apply = move |this: &mut Self, by: f64, cx: &mut Context<Self>| {
                            let x_cur = this.devices.dpi_pending.or(this.devices.staged.dpi.filter(|_| !profile_mode)).unwrap_or(current);
                            let y_cur = this.devices.dpi_pending_y.or(this.devices.staged.dpi_y.filter(|_| !profile_mode)).unwrap_or(cur_y);
                            let to = |from: f64| this.dpi_bounds().map_or(from + by, |b| b.nudge(from, by)).clamp(min, max);
                            if is_y {
                                let y = to(y_cur);
                                this.edit_dpi(x_cur, Some(y), cx);
                            } else {
                                let (x, y) = (to(x_cur), this.devices.unlinked_axes.then_some(y_cur));
                                this.edit_dpi(x, y, cx);
                            }
                        };
                        h_flex()
                            .gap_3()
                            .items_center()
                            .children(label.map(|l| div().w(px(14.)).text_sm().text_color(muted).child(l.to_string())))
                            .child(Button::new(SharedString::from(down_id)).compact().label("−").on_click(
                                cx.listener(move |this, _, _, cx| apply(this, -step, cx)),
                            ))
                            .child(
                                div()
                                    .min_w(px(96.))
                                    .text_center()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(fg)
                                    .child(format!("{value:.0}")),
                            )
                            .child(Button::new(SharedString::from(up_id)).compact().label("+").on_click(
                                cx.listener(move |this, _, _, cx| apply(this, step, cx)),
                            ))
                    };
                    let mut card = section("Sensitivity (DPI)", cx).child(axis_row(unlinked.then_some("X"), x_now, false, cx));
                    if unlinked {
                        card = card.child(axis_row(Some("Y"), y_now, true, cx));
                    }
                    card = card.child(h_flex().child(presets));
                    if r.separate_axes {
                        card = card.child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(
                                    Switch::new("dpi-link").checked(!unlinked).on_change(cx.listener(move |this, linked: &bool, _, cx| {
                                        if *linked {
                                            // Re-linking puts Y back on X, so what is written is what is shown.
                                            let x = this.devices.staged.dpi.unwrap_or(current);
                                            this.devices.unlinked_axes = false;
                                            this.devices.staged.dpi_y = None;
                                            if (cur_y - x).abs() > 0.5 {
                                                this.edit_dpi(x, None, cx);
                                            }
                                        } else {
                                            this.devices.unlinked_axes = true;
                                        }
                                        cx.notify();
                                    })),
                                )
                                .child(div().text_sm().text_color(fg).child(crate::i18n::t("Link X and Y")))
                                .child(div().text_xs().text_color(muted).child(crate::i18n::t("Move both axes together"))),
                        );
                    }
                    let now = if (cur_y - current).abs() > 0.5 {
                        crate::i18n::tf(
                            "now {current} (Y {y})",
                            &[("current", &format!("{current:.0}")), ("y", &format!("{cur_y:.0}"))],
                        )
                    } else {
                        crate::i18n::tf("now {current}", &[("current", &format!("{current:.0}"))])
                    };
                    col = col.child(card.child(div().text_xs().text_color(muted).child(now)));
                }

                for group in r.tabs.performance.iter().filter(|g| g.title == "DPI stages") {
                    let presets = r.controls.as_ref().map(|c| c.dpi_presets.as_slice()).unwrap_or_default();
                    col = col.child(self.render_dpi_stages(group, presets, cx));
                }

                if profile_mode && !tile.keyboard && crate::pointer_speed::SUPPORTED {
                    if let Some((gid, dev)) = self.editing_profile() {
                        let current_os = crate::pointer_speed::get();
                        let override_speed = self
                            .profile_for(&gid, &dev)
                            .and_then(|p| p.pointer_speed)
                            .map(crate::pointer_speed::clamp);
                        let shown = override_speed.or(current_os).unwrap_or(crate::pointer_speed::DEFAULT);
                        let mut presets = segmented(cx);
                        for preset in [4u8, 6, 8, 10, 12, 14, 16, 20] {
                            let (gid_p, dev_p) = (gid.clone(), dev.clone());
                            presets = presets.child(self.chip(
                                format!("ptr-speed-{preset}"),
                                format!("{preset}"),
                                override_speed == Some(preset),
                                cx,
                                move |this, cx| {
                                    this.edit_profile(&gid_p, &dev_p, |p| p.pointer_speed = Some(preset), cx);
                                },
                            ));
                        }
                        let (gid_down, dev_down) = (gid.clone(), dev.clone());
                        let (gid_up, dev_up) = (gid.clone(), dev.clone());
                        let (gid_reset, dev_reset) = (gid.clone(), dev.clone());
                        let header_row = h_flex()
                            .justify_between()
                            .items_center()
                            .child(heading("Windows pointer speed"))
                            .when(override_speed.is_some(), |row| {
                                row.child(
                                    Button::new("ptr-speed-clear")
                                        .ghost()
                                        .compact()
                                        .label(crate::i18n::t("Reset"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.edit_profile(&gid_reset, &dev_reset, |p| p.pointer_speed = None, cx);
                                        })),
                                )
                            });
                        let stepper = h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                Button::new("ptr-speed-down")
                                    .compact()
                                    .label("−")
                                    .disabled(shown <= crate::pointer_speed::MIN)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = crate::pointer_speed::clamp(shown.saturating_sub(1));
                                        this.edit_profile(&gid_down, &dev_down, |p| p.pointer_speed = Some(next), cx);
                                    })),
                            )
                            .child(
                                div()
                                    .min_w(px(96.))
                                    .text_center()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if override_speed.is_some() { fg } else { muted })
                                    .child(format!("{shown} / 20")),
                            )
                            .child(
                                Button::new("ptr-speed-up")
                                    .compact()
                                    .label("+")
                                    .disabled(shown >= crate::pointer_speed::MAX)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = crate::pointer_speed::clamp(shown.saturating_add(1));
                                        this.edit_profile(&gid_up, &dev_up, |p| p.pointer_speed = Some(next), cx);
                                    })),
                            )
                            .when(override_speed.is_none(), |row| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(crate::i18n::t("Not overridden")),
                                )
                            });
                        let note = match (override_speed, current_os) {
                            (Some(_), Some(cur)) => crate::i18n::tf(
                                "Overrides Windows pointer speed while this profile is active (Windows is currently {cur}/20).",
                                &[("cur", &cur.to_string())],
                            ),
                            (Some(_), None) => {
                                crate::i18n::t("Overrides Windows pointer speed while this profile is active.").to_string()
                            }
                            (None, Some(cur)) => crate::i18n::tf(
                                "Windows is currently {cur}/20 (10 is default). Pick a value to override it for this game.",
                                &[("cur", &cur.to_string())],
                            ),
                            (None, None) => {
                                crate::i18n::t("Pick a speed (1–20, 10 is default) to override Windows pointer speed for this game.").to_string()
                            }
                        };
                        col = col.child(
                            panel(cx)
                                .child(header_row)
                                .child(stepper)
                                .child(h_flex().child(presets))
                                .child(div().text_xs().text_color(muted).child(note)),
                        );
                    }
                }

                if !r.polling_rates.is_empty() {
                    let shown = staged.polling.or(r.polling_hz.map(|hz| hz as u32));
                    // `pollingReadOnly`: the protocol says this rate can be read but not set.
                    let read_only = r.polling_read_only;
                    let mut row = segmented(cx);
                    for rate in r.polling_rates.iter().copied() {
                        row = row.child(self.chip(
                            format!("poll-{rate}"),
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
                    let mut card = section("Polling rate", cx).child(h_flex().child(row.when(read_only, |r| r.opacity(0.45))));
                    if read_only {
                        card = card.child(div().text_xs().text_color(muted).child(crate::i18n::t("This mouse reports its polling rate but doesn't let it be changed.")));
                    }
                    if let Some(sensor_mode) = r
                        .tabs
                        .performance
                        .iter()
                        .flat_map(|g| &g.controls)
                        .find(|c| c.id == "perf.x.sensorMode")
                    {
                        card = card.child(divider(cx)).child(self.render_control(sensor_mode, cx));
                    }
                    col = col.child(card);
                }

                let lod_options: Vec<String> =
                    r.lod_options.iter().filter(|o| !(r.hide_lod_low && o.as_str() == "Low")).cloned().collect();
                if !lod_options.is_empty() {
                    let shown = staged.lod.clone().or_else(|| r.lod.clone());
                    // Lift-off only applies while a gaming surface mode is selected.
                    let surface_now = staged.surface.as_deref().or(r.surface.as_deref());
                    let disabled = r.lod_requires_surface && surface_now == Some("Off");
                    let mut row = segmented(cx);
                    for option in lod_options {
                        let picked = option.clone();
                        row = row.child(self.chip(
                            format!("lod-{option}"),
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
                    col = col.child(section("Lift-off distance", cx).child(h_flex().child(row.when(disabled, |r| r.opacity(0.45)))).child(div().text_xs().text_color(muted).child(crate::i18n::t(
                        if disabled {
                            "Available with a gaming surface mode selected - lift-off distance is ignored while surface tracking is off."
                        } else {
                            "How far you can lift the mouse before tracking stops. Higher values keep tracking a little longer."
                        },
                    ))));
                }

                if let (Some(current), Some(c)) = (&r.surface, &r.controls) {
                    let shown = staged.surface.clone().unwrap_or_else(|| current.clone());
                    let mut row = segmented(cx);
                    for mode in c.surface_modes.iter().cloned() {
                        row = row.child(self.chip(
                            format!("surface-{mode}"),
                            mode.clone(),
                            shown == mode,
                            cx,
                            move |this, cx| this.edit("surface", serde_json::json!(mode), cx),
                        ));
                    }
                    col = col.child(section("Gaming surface mode", cx).child(h_flex().child(row)).child(div().text_xs().text_color(muted).child(crate::i18n::t(
                        "Tunes the sensor for gaming mouse pads. Auto lets the mouse decide; turn it off if tracking misbehaves on a non-gaming surface.",
                    ))));
                }

                // Everything else the device reports (sleep, motion sync, DPI stages,
                // debounce, low-power threshold, USB speed, primary button…), from the
                // shared JS with the Tauri tab's own gating. These apply immediately.
                let embedded_sensor_mode = !r.polling_rates.is_empty();
                for group in r.tabs.performance.iter().filter(|g| g.title != "DPI stages") {
                    if super::curve_panel::is_curve(group) {
                        col = col.child(self.render_curve(group, cx));
                        continue;
                    }
                    let visible: Vec<_> = group
                        .controls
                        .iter()
                        .filter(|c| !(embedded_sensor_mode && c.id == "perf.x.sensorMode"))
                        .collect();
                    if visible.is_empty() {
                        continue;
                    }
                    let mut card = section(&group.title, cx);
                    for (i, control) in visible.into_iter().enumerate() {
                        if i > 0 {
                            card = card.child(divider(cx));
                        }
                        card = card.child(self.render_control(control, cx));
                    }
                    col = col.child(card);
                }

                if busy && instant {
                    col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(self.progress_label("Applying…"))));
                }
                if let Some(error) = &self.devices.write_error {
                    col = col.child(div().text_sm().text_color(cx.theme().danger).child(crate::i18n::tf("Could not apply: {error}", &[("error", error)])));
                }
                col.into_any_element()
            }
            TileStatus::Failed(error) if super::device_io::asleep(tile.keyboard, error) => div()
                .text_sm()
                .text_color(muted)
                .child(crate::i18n::t("Asleep or out of range - wake to retry"))
                .into_any_element(),
            TileStatus::Failed(error) => div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(crate::i18n::tf("Could not read this device: {error}", &[("error", &super::device_io::display_failed_error(error))]))
                .into_any_element(),
            _ => div().text_sm().text_color(muted).child(crate::i18n::t("Connecting…")).into_any_element(),
        };

        let facts = match &tile.status {
            TileStatus::Connected(r) if !profile_mode => super::device_overview::device_facts(r, cx),
            _ => None,
        };
        let sidebar = self.sidebar_width();
        let column = ((view_width - sidebar - 2.0 * PAGE_PAD) * 0.36).clamp(260.0, 520.0);
        let art_side = if facts.is_some() { column.min(view_height - 360.0).max(200.0) } else { column };

        let mut tab_bar = segmented(cx);
        // Only tabs this device has something for: Buttons if its driver (or a
        // Logitech profile) has remappable buttons, Lighting if it reports
        // lighting, Advanced if its brand has extras.
        let has_receiver = matches!(&tile.status, TileStatus::Connected(r) if !r.tabs.receiver.is_empty());
        let (has_buttons, has_lighting, has_advanced, has_profiles) = match &tile.status {
            TileStatus::Connected(r) => (
                !r.tabs.buttons.is_empty() || r.onboard_profiles || r.tabs.macros.is_some(),
                r.tabs.lighting.is_some() || !r.tabs.lighting_sections.is_empty() || !r.tabs.keyboard_lighting.is_empty(),
                !r.tabs.advanced.is_empty(),
                r.onboard_profiles,
            ),
            _ => (false, false, false, false),
        };
        let features = match &tile.status {
            TileStatus::Connected(r) if tile.keyboard => r.keyboard,
            _ => Default::default(),
        };
        let tabs: Vec<DeviceTab> = [
            (DeviceTab::Overview, !profile_mode),
            // A keyboard's polling rate is on its Overview.
            (DeviceTab::Performance, !tile.keyboard),
            (DeviceTab::Actuation, features.actuation),
            (DeviceTab::Keys, features.remap),
            (DeviceTab::Lighting, features.lighting),
            (DeviceTab::Buttons, has_buttons),
            (DeviceTab::Lighting, has_lighting && !features.lighting),
            (DeviceTab::Receiver, has_receiver),
            (DeviceTab::Advanced, has_advanced),
            (DeviceTab::Profiles, has_profiles && !profile_mode),
        ]
        .into_iter()
        .filter_map(|(tab, shown)| shown.then_some(tab))
        .collect();
        for tab in tabs {
            tab_bar = tab_bar.child(self.chip(
                format!("tab-{}", tab.id_key()),
                if tile.keyboard && tab == DeviceTab::Buttons {
                    crate::i18n::t("Macros").to_string()
                } else {
                    tab.label().to_string()
                },
                self.devices.tab == tab,
                cx,
                move |this, cx| {
                    this.devices.tab = tab;
                    if tab == DeviceTab::Buttons {
                        this.load_macro_library();
                    }
                    if matches!(tab, DeviceTab::Actuation | DeviceTab::Keys) && (features.actuation || features.remap) || tab == DeviceTab::Lighting && features.lighting {
                        // Selections mean different things on each of these.
                        this.keyboard.clear_selection();
                        this.load_keyboard_tab(tab, cx);
                    }
                    // Logitech's stored profiles back both tabs; read them once.
                    if has_profiles
                        && matches!(tab, DeviceTab::Profiles | DeviceTab::Buttons | DeviceTab::Performance)
                        && this.onboard().is_none()
                    {
                        this.load_onboard_profiles(cx);
                    }
                    cx.notify();
                },
            ));
        }

        let pad_bottom = !profile_mode && !staged.is_empty();
        h_flex()
            .flex_1()
            .min_h_0()
            .gap_6()
            .items_start()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .child(self.render_device_art_editable(tile, art_side, 1.4, cx))
                    .when_some(facts, |this, card| this.child(card.w(px(column)))),
            )
            // Tabs stay pinned above the scrollable controls column.
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .child(h_flex().flex_none().child(tab_bar))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .pr_2()
                            .when(pad_bottom, |this| this.pb(px(88.)))
                            .child(content),
                    ),
            )
            .into_any_element()
    }
}

/// A hairline between the rows of a panel.
pub(super) fn divider(cx: &App) -> Div {
    div().h(px(1.)).w_full().bg(Hsla { a: 0.45, ..cx.theme().border })
}
