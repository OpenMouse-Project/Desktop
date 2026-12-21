//! The Settings page.
//!
//! Each section is a heading over its own card, and each setting in a card is a
//! row: icon, title and description, then the control.

use super::*;
use gpui_kit::component::input::{Input, InputEvent};

/// Lines content up with a row's text: the icon tile plus the gap after it.
pub(super) const ROW_INDENT: f32 = 44.0;

/// An icon in its tile; section headings use the accent colour.
fn settings_icon(icon: IconName, heading: bool, cx: &App) -> Div {
    let (tile, glyph) = if heading { (36.0, 18.0) } else { (32.0, 16.0) };
    let (ink, fill) = if heading {
        (cx.theme().primary, Hsla { a: 0.14, ..cx.theme().primary })
    } else {
        (cx.theme().muted_foreground, Hsla { a: 0.07, ..cx.theme().foreground })
    };
    div()
        .flex_none()
        .size(px(tile))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(fill)
        .child(Icon::new(icon).size(px(glyph)).text_color(ink))
}

/// The bordered surface that holds one section's settings.
pub(super) fn settings_card(cx: &App) -> Div {
    let style = crate::theme::active_style();
    div()
        .flex()
        .flex_col()
        .gap(style.card_gap())
        .p(style.card_padding())
        .rounded(style.radius_lg())
        .border(px(style.border_width()))
        .border_color(style.border_color(cx.theme().border, 1.0))
        .bg(style.settings_card_surface(cx))
}

/// A heading above its card, so where one section ends is plain to see.
fn settings_section(icon: IconName, title: &'static str, description: &'static str, card: Div, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .child(settings_icon(icon, true, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t(title)))
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::t(description))),
                ),
        )
        .child(card)
}

/// Icon, title and description, with the control (if any) on the right.
pub(super) fn settings_row(icon: IconName, title: impl Into<SharedString>, description: impl Into<SharedString>, cx: &App) -> Div {
    let title: SharedString = title.into();
    let title: SharedString = crate::i18n::lookup(&title)
        .map(SharedString::from)
        .unwrap_or(title);
    let description: SharedString = description.into();
    let description: SharedString = crate::i18n::lookup(&description)
        .map(SharedString::from)
        .unwrap_or(description);
    h_flex()
        .items_center()
        .gap_3()
        .py_1()
        .child(settings_icon(icon, false, cx))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .child(title),
                )
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(description)),
        )
}

pub(super) fn settings_divider(cx: &App) -> Div {
    div()
        .h(px(1.))
        .w_full()
        .bg(Hsla { a: 0.45, ..cx.theme().border })
}

/// A compact uppercase-style group label above a sub-card within a settings tab.
fn settings_group(title: &'static str, card: Div, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::t(title)),
        )
        .child(card)
}

impl AppView {
    /// A [`settings_row`] with a [`Switch`]. `switch_id` selects which setting
    /// it drives.
    pub(super) fn render_switch_row(
        &self,
        switch_id: &'static str,
        icon: IconName,
        title: &'static str,
        description: &'static str,
        checked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let error = match switch_id {
            "startup-switch" => self.startup_error.clone(),
            _ => None,
        };
        let switch = Switch::new(switch_id)
            .checked(checked)
            .on_change(cx.listener(move |this, enabled: &bool, _, cx| {
                if switch_id == "startup-switch" {
                    this.set_launch_on_startup(*enabled);
                } else if switch_id == "auto-updates-switch" {
                    this.settings.auto_check_updates = *enabled;
                    if *enabled {
                        let channel = this.update_channel();
                        cx.spawn(async move |view, cx| {
                            let info = cx.background_executor().spawn(async move { crate::update_check::fetch_latest(channel) }).await;
                            if let Some(info) = info {
                                let _ = view.update(cx, |view, cx| view.note_update_available(info, cx));
                            }
                        })
                        .detach();
                    }
                } else if switch_id == "dock-switch" {
                    this.settings.show_in_dock = *enabled;
                    crate::tray::set_show_in_dock(*enabled);
                } else if switch_id == "save-sound" {
                    this.settings.save_sound = *enabled;
                    if *enabled {
                        crate::audio::play(crate::audio::Chime::Success);
                    }
                } else if switch_id == "overlay-sound" {
                    this.settings.overlay_sound = *enabled;
                    if *enabled {
                        crate::audio::play(crate::audio::Chime::Success);
                    }
                } else if switch_id == "overlay-switch" {
                    this.settings.overlay_enabled = *enabled;
                    if *enabled {
                        this.announce(crate::i18n::t("Game notifications are on.").into(), false, true, cx);
                    } else if let Some(open) = this.overlay.take() {
                        let _ = open.update(cx, |_, window, _| window.remove_window());
                    }
                } else if switch_id == "ring-menu-switch" {
                    this.settings.ring_menu = *enabled;
                    if !*enabled {
                        this.ring_editor_open = None;
                    }
                } else if switch_id == "hold-ring-switch" {
                    this.settings.hold_ring = *enabled;
                    if !*enabled {
                        if let Some(ring) = this.ring.take() {
                            let _ = ring.update(cx, |_, window, _| window.remove_window());
                        }
                    }
                } else if switch_id == "tray-battery-switch" {
                    this.settings.tray_battery_enabled = *enabled;
                    this.refresh_tray_battery();
                } else if switch_id == "tray-estimate-switch" {
                    this.settings.tray_battery_estimate = *enabled;
                } else if switch_id == "autopilot-switch" {
                    this.settings.battery_autopilot_enabled = *enabled;
                    this.settings.save();
                    this.reconcile_battery_autopilot(cx);
                    cx.notify();
                    return;
                } else if switch_id == "autopilot-notify-switch" {
                    this.settings.autopilot_notifications = *enabled;
                    if *enabled {
                        this.notify_autopilot("Battery Autopilot notifications are on.".to_string(), cx);
                    }
                    this.refresh_tray_battery();
                } else if switch_id == "tray-pin-switch" {
                    this.settings.tray_pinned = *enabled;
                    crate::tray::pin(*enabled);
                } else if switch_id == "low-battery-switch" {
                    this.settings.low_battery_alert = *enabled;
                    this.battery.reset_alerts();
                    this.check_low_battery_alerts(cx);
                } else if switch_id == "full-charge-switch" {
                    this.settings.full_charge_alert = *enabled;
                } else if switch_id == "instant-apply-switch" {
                    this.settings.instant_apply = *enabled;
                    if *enabled {
                        this.apply_staged(cx);
                    }
                } else if switch_id == "rescue-hotkey-switch" {
                    this.settings.rescue_hotkey = *enabled;
                    this.set_rescue_hotkey(*enabled, cx);
                }
                this.settings.save();
                cx.notify();
            }));
        let row = settings_row(icon, title, description, cx).child(switch);
        div()
            .flex()
            .flex_col()
            .child(row)
            .children(error.map(|error| div().pl(px(ROW_INDENT)).text_xs().text_color(cx.theme().danger).child(error)))
            .into_any_element()
    }

    /// Theme, accent and backdrop. These keep their entities and save at once.
    fn render_appearance_card(&self, cx: &mut Context<Self>) -> Div {
        let selected = if self.settings.custom_theme.is_some() {
            None
        } else {
            THEME_CHOICES
                .iter()
                .position(|choice| *choice == self.settings.theme)
        };
        let show_vibrancy = self.settings.custom_theme.is_none() && self.settings.theme == ThemeChoice::Dynamic;
        let themes = RadioGroup::horizontal("theme-choice")
            .children(THEME_CHOICES.into_iter().map(|choice| {
                let description = match choice {
                    ThemeChoice::System => {
                        if cfg!(target_os = "macos") {
                            "Follow macOS"
                        } else if cfg!(target_os = "windows") {
                            "Follow Windows"
                        } else {
                            "Follow system"
                        }
                    }
                    ThemeChoice::Dark => "Warm, muted",
                    ThemeChoice::Oled => "True black",
                    ThemeChoice::Light => "Bright, clear",
                    ThemeChoice::Dynamic => "From wallpaper",
                };
                Radio::new(choice.label())
                    .label(crate::i18n::t(choice.label()))
                    .flex_1()
                    .min_w(rems(7.5))
                    .p_3()
                    .border_1()
                    .rounded(cx.theme().radius)
                    .border_color(if choice == self.settings.theme {
                        cx.theme().primary
                    } else {
                        cx.theme().border
                    })
                    .when(choice == self.settings.theme, |this| {
                        this.bg(Hsla { a: 0.12, ..cx.theme().primary })
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(crate::i18n::t(description)),
                    )
            }))
            .selected_index(selected)
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                if let Some(choice) = THEME_CHOICES.get(*index) {
                    this.set_theme(*choice, window, cx);
                }
            }));
        let reset = self.settings.accent.is_some().then(|| {
            Button::new("accent-reset")
                .compact()
                .label(crate::i18n::t("Reset"))
                .on_click(cx.listener(|this, _, window, cx| this.set_accent(None, window, cx)))
        });
        let blur = Switch::new("background-blur")
            .checked(self.settings.panel_blur > 0.0)
            .on_change(cx.listener(|this, enabled: &bool, window, cx| {
                this.settings.panel_blur = if *enabled { MAX_BLUR } else { 0.0 };
                window.set_background_appearance(crate::native_window::backdrop(
                    this.settings.panel_blur,
                    this.settings.window_opacity,
                ));
                this.settings.save();
                cx.notify();
            }));
        let accents = self.render_accent_picker(cx);
        let custom_subtitle = match self.settings.custom_theme.as_deref() {
            Some(id) => {
                let name = self
                    .installed_themes
                    .iter()
                    .find(|t| t.theme.id == id)
                    .map(|t| t.theme.name.clone())
                    .unwrap_or_else(|| id.to_string());
                crate::i18n::tf("Active CSS theme: {name}", &[("name", &name)])
            }
            None => crate::i18n::t("Install community CSS themes or drop your own .css files in the themes folder.").to_string(),
        };
        settings_card(cx)
            .child(settings_row(IconName::SunMoon, "Theme", "How the app looks.", cx))
            .child(themes)
            .child(settings_divider(cx))
            .child(
                settings_row(IconName::Palette, "Custom CSS themes", custom_subtitle, cx)
                    .child(
                        Button::new("open-theme-marketplace")
                            .compact()
                            .label(crate::i18n::t("Browse themes"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.marketplace_tab = plugins_page::MarketplaceTab::Themes;
                                this.plugin_open = None;
                                this.set_page(Page::Plugins, cx);
                                this.refresh_marketplace(cx);
                            })),
                    ),
            )
            .child(settings_divider(cx))
            .child(
                settings_row(
                    IconName::Pipette,
                    "Accent color",
                    "Override the theme's accent, or reset to use the theme's own.",
                    cx,
                )
                .children(reset),
            )
            .child(h_flex().pl(px(ROW_INDENT)).child(accents))
            .child(settings_divider(cx))
            .child(self.render_effect_slider(
                IconName::Droplets,
                "Background opacity",
                "Lower the tint to reveal more of the desktop behind the window.",
                &self.opacity_slider,
                format!("{:.0}%", self.settings.window_opacity),
                cx,
            ))
            // Nothing shows through an opaque window, so there is nothing to blur.
            .when(self.settings.window_opacity < 100.0, |card| {
                card.child(settings_divider(cx)).child(
                    settings_row(
                        IconName::Blend,
                        "Background blur",
                        if cfg!(windows) {
                            "Soften the desktop behind the window. Dragging the window may stutter."
                        } else {
                            "Soften the desktop behind the window. The system controls blur strength."
                        },
                        cx,
                    )
                    .child(blur),
                )
            })
            .when(show_vibrancy, |card| {
                card.child(settings_divider(cx)).child(self.render_effect_slider(
                    IconName::Sparkles,
                    "Vibrancy",
                    "Adjust the intensity of your wallpaper-derived colors.",
                    &self.vibrancy_slider,
                    format!("{:.0}%", self.settings.dynamic_vibrancy),
                    cx,
                ))
            })
    }

    /// "Update channel": a Stable | Nightly switch. Picking the other channel asks
    /// first, then downloads and installs it (showing live progress here) and
    /// restarts into it.
    fn render_channel_row(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::channel::{Channel, BUILD_CHANNEL};
        let active = self.settings.update_channel;
        let fetching = self.channel_switch == ChannelSwitch::Fetching;
        let busy = fetching || self.update_state.is_busy();
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let accent = cx.theme().primary;
        let danger = cx.theme().danger;
        let amber = nightly_tone();
        // The only channel this build can switch to.
        let other = if BUILD_CHANNEL == Channel::Stable { Channel::Nightly } else { Channel::Stable };

        let mut tabs = segmented(cx);
        for channel in [Channel::Stable, Channel::Nightly] {
            tabs = tabs.child(self.chip(
                format!("update-channel-{}", channel.as_str()),
                channel.label().to_string(),
                active == channel,
                cx,
                move |this, cx| {
                    if this.update_state.is_busy() || this.channel_switch == ChannelSwitch::Fetching {
                        return;
                    }
                    this.channel_switch = if channel == this.settings.update_channel {
                        ChannelSwitch::Idle
                    } else {
                        ChannelSwitch::Confirming(channel)
                    };
                    cx.notify();
                },
            ));
        }

        let description = if active == Channel::Nightly {
            "You're on Nightly: daily builds with the newest changes, which may be unstable."
        } else {
            "Stable gets tested releases. Nightly gets daily builds with the newest changes."
        };
        let mut body = div().flex().flex_col().gap_2().pl(px(ROW_INDENT));
        let mut has_body = false;

        if let ChannelSwitch::Confirming(target) = self.channel_switch {
            has_body = true;
            let (tone, warning) = match target {
                Channel::Nightly => (
                    amber,
                    "Nightly builds are untested daily previews and may be unstable. OpenMouse will download the latest Nightly, install it and restart.",
                ),
                Channel::Stable => (
                    accent,
                    "This installs the latest Stable release, which may be older than your current Nightly build. OpenMouse will download it, install it and restart.",
                ),
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .p_3()
                    .rounded(crate::theme::active_style().radius_md())
                    .border_1()
                    .border_color(Hsla { a: 0.5, ..tone })
                    .bg(Hsla { a: 0.08, ..tone })
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(crate::i18n::tf("Switch to the {channel} channel?", &[("channel", crate::i18n::t(target.label()))])),
                    )
                    .child(div().text_xs().line_height(relative(1.45)).text_color(muted).child(crate::i18n::t(warning)))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("channel-switch-confirm")
                                    .primary()
                                    .compact()
                                    .label(crate::i18n::t("Switch & restart"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.channel_switch = ChannelSwitch::Idle;
                                        this.request_channel_switch(target, cx);
                                    })),
                            )
                            .child(
                                Button::new("channel-switch-cancel")
                                    .compact()
                                    .label(crate::i18n::t("Cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.channel_switch = ChannelSwitch::Idle;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        } else if fetching {
            has_body = true;
            body = body.child(div().text_xs().text_color(accent).child(crate::i18n::tf(
                "Looking up the latest {channel} release…",
                &[("channel", crate::i18n::t(other.label()))],
            )));
        } else if busy {
            if let Some(progress) = render_update_progress(&self.update_state, fg, muted, accent, danger) {
                has_body = true;
                body = body.child(progress);
            }
        } else if let UpdateState::Failed(_) = &self.update_state {
            // A plain "update available" failure belongs to the Updates page;
            // only a failed channel switch (or its lookup) shows up here.
            let switch_related = self
                .update_available
                .as_ref()
                .map_or(true, |info| info.resolved_channel() != BUILD_CHANNEL);
            if switch_related {
                if let Some(error) = render_update_progress(&self.update_state, fg, muted, accent, danger) {
                    has_body = true;
                    body = body.child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(error))
                            .child(
                                Button::new("channel-switch-retry")
                                    .compact()
                                    .label(crate::i18n::t("Retry"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.request_channel_switch(other, cx))),
                            ),
                    );
                }
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(settings_row(IconName::FlaskConical, "Update channel", description, cx).child(tabs))
            .when(has_body, |col| col.child(body))
            .into_any_element()
    }

    fn render_general_card(&self, cx: &mut Context<Self>) -> Div {
        let mut languages = segmented(cx);
        for language in crate::i18n::Language::ALL {
            languages = languages.child(self.chip(
                format!("language-{}", language.as_str()),
                language.native_name().to_string(),
                self.settings.language == language,
                cx,
                move |this, cx| {
                    this.settings.language = language;
                    crate::i18n::set_language(language);
                    // The tray estimate and cached USB advice carry text
                    // baked in the previous language; regenerate both.
                    this.refresh_tray_battery();
                    if let Some(topo) = &this.usb_map.topology {
                        this.usb_map.advice = Some(crate::usb_topology::analyze(topo));
                    }
                    crate::tray::refresh_labels();
                    this.settings.save();
                    cx.notify();
                },
            ));
        }
        let mut app_card = settings_card(cx)
            .child(settings_row(
                IconName::Globe,
                "Language",
                "Interface language. Applies immediately.",
                cx,
            ))
            .child(h_flex().pl(px(ROW_INDENT)).child(languages))
            .child(settings_divider(cx))
            .child(self.render_switch_row(
                "startup-switch",
                IconName::Power,
                "Launch on startup",
                "Open OpenMouse automatically when you log in.",
                self.settings.launch_on_startup,
                cx,
            ));
        if cfg!(target_os = "macos") {
            app_card = app_card.child(settings_divider(cx)).child(self.render_switch_row(
                "dock-switch",
                IconName::AppWindow,
                "Show icon in Dock",
                "Keep OpenMouse in the Dock. Turn off to run from the menu bar only.",
                self.settings.show_in_dock,
                cx,
            ));
        }
        let updates_card = settings_card(cx)
            .child(self.render_switch_row(
                "auto-updates-switch",
                IconName::Sparkles,
                "Automatic update checks",
                "Check for newer releases at startup and every 6 hours.",
                self.settings.auto_check_updates,
                cx,
            ))
            .child(settings_divider(cx))
            .child(self.render_channel_row(cx));

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(settings_group("App & startup", app_card, cx))
            .child(settings_group("Updates", updates_card, cx))
            .child(settings_group("Troubleshooting", self.render_troubleshooting_card(cx), cx))
    }

    fn render_devices_card(&self, cx: &mut Context<Self>) -> Div {
        let sound = self.render_switch_row(
            "save-sound",
            IconName::Volume2,
            "Sound when a change is saved",
            "A short, quiet chime once your mouse has accepted a change.",
            self.settings.save_sound,
            cx,
        );
        let rescue_description = if cfg!(target_os = "macos") {
            "Global shortcut (Ctrl+Option+Shift+L) to give a remapped left button its click back."
        } else if cfg!(target_os = "linux") {
            "Global shortcut (Ctrl+Alt+Shift+L) to give a remapped left button its click back. Uses your desktop's global shortcuts portal."
        } else {
            "Global shortcut (Ctrl+Alt+Shift+L) to give a remapped left button its click back."
        };
        let rescue = self.render_switch_row(
            "rescue-hotkey-switch",
            IconName::RotateCcw,
            "Left-click rescue shortcut",
            rescue_description,
            self.settings.rescue_hotkey,
            cx,
        );
        let behavior_card = settings_card(cx)
            .child(self.render_switch_row(
                "instant-apply-switch",
                IconName::Zap,
                "Apply changes instantly",
                "On: every change is written to the mouse as you make it. Off: changes are held until you press Apply Changes in the bar at the bottom.",
                self.settings.instant_apply,
                cx,
            ))
            .child(settings_divider(cx))
            .child(sound)
            .child(settings_divider(cx))
            .child(rescue);

        let reset_btn = self.settings.battery_autopilot_enabled.then(|| {
            Button::new("autopilot-reset")
                .ghost()
                .compact()
                .icon(IconName::RotateCcw)
                .tooltip(crate::i18n::t("Reset to recommended defaults"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.auto_configure_autopilot(cx);
                }))
        });

        let mut autopilot_card = settings_card(cx).child(
            settings_row(
                IconName::BatteryCharging,
                "Battery Autopilot",
                "Automatically step down polling rate on low battery, then restore once charging or recharged.",
                cx,
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .children(reset_btn)
                    .child(
                        Switch::new("autopilot-switch")
                            .checked(self.settings.battery_autopilot_enabled)
                            .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                                if *enabled {
                                    this.auto_configure_autopilot(cx);
                                } else {
                                    this.settings.battery_autopilot_enabled = false;
                                    this.settings.save();
                                    this.reconcile_battery_autopilot(cx);
                                    cx.notify();
                                }
                            })),
                    ),
            ),
        );

        if self.settings.battery_autopilot_enabled {
            let mut threshold_chips = segmented(cx);
            for level in [15u8, 20, 25, 30] {
                threshold_chips = threshold_chips.child(self.chip(
                    format!("autopilot-thresh-{level}"),
                    format!("{level}%"),
                    self.settings.autopilot_low_battery_threshold == level,
                    cx,
                    move |this, cx| {
                        this.settings.autopilot_low_battery_threshold = level;
                        this.settings.save();
                        this.reconcile_battery_autopilot(cx);
                        cx.notify();
                    },
                ));
            }

            let mut saver_chips = segmented(cx);
            for hz in [250u32, 500, 1000] {
                saver_chips = saver_chips.child(self.chip(
                    format!("autopilot-saver-{hz}"),
                    format!("{hz} Hz"),
                    self.settings.autopilot_saver_polling_hz == hz,
                    cx,
                    move |this, cx| {
                        this.settings.autopilot_saver_polling_hz = hz;
                        this.settings.save();
                        this.reconcile_battery_autopilot(cx);
                        cx.notify();
                    },
                ));
            }

            let test_btn = Button::new("test-autopilot-notify")
                .compact()
                .label(crate::i18n::t("Test"))
                .on_click(cx.listener(|this, _, _, cx| {
                    let name = this
                        .active_battery_mouse_name()
                        .unwrap_or_else(|| crate::i18n::t("Wireless Mouse").to_string());
                    let hz = this.settings.autopilot_saver_polling_hz;
                    let pct = this.settings.autopilot_low_battery_threshold;
                    this.notify_autopilot(format!("Battery Autopilot · {name} → {hz} Hz ({pct}%)"), cx);
                }));

            autopilot_card = autopilot_card
                .child(settings_divider(cx))
                .child(settings_row(
                    IconName::BatteryLow,
                    "Low-battery trigger",
                    "Step down to the power-saver polling rate when battery drops to or below this level.",
                    cx,
                ))
                .child(h_flex().pl(px(ROW_INDENT)).child(threshold_chips))
                .child(settings_divider(cx))
                .child(settings_row(
                    IconName::Gauge,
                    "Power-saver polling rate",
                    "Polling rate used while in low-battery power saver mode.",
                    cx,
                ))
                .child(h_flex().pl(px(ROW_INDENT)).child(saver_chips))
                .child(settings_divider(cx))
                .child(
                    settings_row(
                        IconName::Bell,
                        "Autopilot notifications",
                        "Show an on-screen toast whenever Battery Autopilot changes or restores polling rate.",
                        cx,
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(test_btn)
                            .child(
                                Switch::new("autopilot-notify-switch")
                                    .checked(self.settings.autopilot_notifications)
                                    .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                                        this.settings.autopilot_notifications = *enabled;
                                        this.settings.save();
                                        if *enabled {
                                            this.notify_autopilot(
                                                "Battery Autopilot notifications are on.".to_string(),
                                                cx,
                                            );
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
                );
        }

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(settings_group("Device behavior", behavior_card, cx))
            .child(settings_group("Battery Autopilot", autopilot_card, cx))
    }

    fn render_notifications_card(&self, cx: &mut Context<Self>) -> Div {
        let mut tray_card = settings_card(cx).child(self.render_switch_row(
            "tray-battery-switch",
            IconName::BatteryMedium,
            "Show battery in system tray",
            "Display the active wireless mouse's battery level in the tray icon and menu.",
            self.settings.tray_battery_enabled,
            cx,
        ));
        if cfg!(windows) {
            tray_card = tray_card.child(settings_divider(cx)).child(self.render_switch_row(
                "tray-pin-switch",
                IconName::Pin,
                "Keep the icon on the taskbar",
                "Show the tray icon next to the clock instead of behind the ^ arrow.",
                self.settings.tray_pinned,
                cx,
            ));
        }
        if self.settings.tray_battery_enabled {
            tray_card = tray_card.child(settings_divider(cx)).child(self.render_switch_row(
                "tray-estimate-switch",
                IconName::Clock,
                "Show time left in the battery tooltip",
                "Add the hours of use left, or the time until full, to the tray icon's tooltip.",
                self.settings.tray_battery_estimate,
                cx,
            ));
            let selected = crate::tray::TrayBatteryTheme::ALL
                .iter()
                .position(|t| *t == self.settings.tray_battery_theme);
            let themes = RadioGroup::horizontal("tray-battery-theme")
                .children(crate::tray::TrayBatteryTheme::ALL.into_iter().map(|theme| {
                    let active = theme == self.settings.tray_battery_theme;
                    Radio::new(theme.as_str())
                        .label(crate::i18n::t(theme.label()))
                        .flex_1()
                        .min_w(rems(7.))
                        .p_3()
                        .border_1()
                        .rounded(cx.theme().radius)
                        .border_color(if active { cx.theme().primary } else { cx.theme().border })
                        .when(active, |this| this.bg(Hsla { a: 0.12, ..cx.theme().primary }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(crate::i18n::t(theme.description())),
                        )
                }))
                .selected_index(selected)
                .on_click(cx.listener(|this, index: &usize, _, cx| {
                    if let Some(&theme) = crate::tray::TrayBatteryTheme::ALL.get(*index) {
                        this.settings.tray_battery_theme = theme;
                        this.settings.save();
                        this.refresh_tray_battery();
                        cx.notify();
                    }
                }));
            tray_card = tray_card
                .child(settings_divider(cx))
                .child(settings_row(
                    IconName::Palette,
                    "Tray icon theme",
                    "How the battery icon is drawn in the taskbar.",
                    cx,
                ))
                .child(themes);
        }

        let mut battery_card = settings_card(cx)
            .child(self.render_switch_row(
                "full-charge-switch",
                IconName::BatteryFull,
                "Fully charged alerts",
                "Show an on-screen notice when a charging mouse reaches 100%.",
                self.settings.full_charge_alert,
                cx,
            ))
            .child(settings_divider(cx))
            .child(self.render_switch_row(
                "low-battery-switch",
                IconName::BatteryLow,
                "Low battery alerts",
                "Show an on-screen warning when a wireless mouse drops to or below your threshold.",
                self.settings.low_battery_alert,
                cx,
            ));

        if self.settings.low_battery_alert {
            let threshold = self.settings.low_battery_threshold;
            let mut chips = segmented(cx);
            for level in [10u8, 15, 20, 25, 30] {
                chips = chips.child(self.chip(
                    format!("low-battery-{level}"),
                    format!("{level}%"),
                    threshold == level,
                    cx,
                    move |this, cx| {
                        this.settings.low_battery_threshold = level;
                        this.settings.save();
                        this.battery.reset_alerts();
                        this.refresh_tray_battery();
                        this.check_low_battery_alerts(cx);
                    },
                ));
            }
            let test = Button::new("test-low-battery")
                .compact()
                .label(crate::i18n::t("Test"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let name = this
                        .active_battery_mouse_name()
                        .unwrap_or_else(|| crate::i18n::t("Wireless Mouse").to_string());
                    this.notify_low_battery(&name, threshold, cx);
                }));
            battery_card = battery_card
                .child(settings_divider(cx))
                .child(
                    settings_row(
                        IconName::Bell,
                        "Alert threshold",
                        "Notifies once at or below this level, then resets after charging.",
                        cx,
                    )
                    .child(test),
                )
                .child(h_flex().pl(px(ROW_INDENT)).child(chips));
        }

        let mut overlay_card = settings_card(cx).child(self.render_switch_row(
            "overlay-switch",
            IconName::Bell,
            "Game notifications",
            "Show a message on screen when a game with a profile launches or closes. Appears over the game without taking focus.",
            self.settings.overlay_enabled,
            cx,
        ));
        overlay_card = overlay_card
            .child(settings_divider(cx))
            .child(self.render_switch_row(
                "hold-ring-switch",
                IconName::Mouse,
                "Button hold ring",
                "Show a ring next to the pointer with what a button is set to while you hold it.",
                self.settings.hold_ring,
                cx,
            ));

        if self.settings.overlay_enabled || self.settings.low_battery_alert || self.settings.full_charge_alert {
            let mut corners = segmented(cx);
            for corner in crate::native_window::OverlayCorner::ALL {
                corners = corners.child(self.chip(
                    format!("corner-{}", corner.as_str()),
                    corner.label().to_string(),
                    self.settings.overlay_corner == corner,
                    cx,
                    move |this, cx| {
                        this.settings.overlay_corner = corner;
                        this.settings.save();
                        // Show it where it will appear, even when only battery alerts are on.
                        this.overlay = crate::overlay::show(
                            cx,
                            this.overlay.take(),
                            crate::i18n::t("Notifications will appear here.").into(),
                            false,
                            corner,
                        );
                        if this.settings.overlay_sound {
                            crate::audio::play(crate::audio::Chime::Success);
                        }
                    },
                ));
            }
            overlay_card = overlay_card
                .child(settings_divider(cx))
                .child(self.render_switch_row(
                    "overlay-sound",
                    IconName::Volume2,
                    "Play a sound",
                    "A short, quiet chime with each on-screen notification.",
                    self.settings.overlay_sound,
                    cx,
                ))
                .child(settings_divider(cx))
                .child(settings_row(
                    IconName::PictureInPicture2,
                    "Notification position",
                    "Which corner of the screen notifications appear in.",
                    cx,
                ))
                .child(h_flex().pl(px(ROW_INDENT)).child(corners));
        }

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(settings_group("System tray", tray_card, cx))
            .child(settings_group("Battery alerts", battery_card, cx))
            .child(settings_group("On-screen notifications", overlay_card, cx))
            .child(settings_group("Ring menu", self.render_ring_menu_card(cx), cx))
    }

    /// The radial menu: what opens it, how many slots, and what each runs.
    fn render_ring_menu_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = settings_card(cx).child(self.render_switch_row(
            "ring-menu-switch",
            IconName::Mouse,
            "Ring menu",
            "Hold a button to open a radial menu, aim at a slot and release to run it.",
            self.settings.ring_menu,
            cx,
        ));
        if !self.settings.ring_menu {
            return card;
        }

        let mut triggers = segmented(cx).justify_end();
        for (usage, name) in [(3u16, "Middle"), (4, "Back"), (5, "Forward"), (6, "Button 6"), (7, "Button 7"), (8, "Button 8")] {
            triggers = triggers.child(self.chip(
                format!("ring-trigger-{usage}"),
                crate::i18n::t(name).to_string(),
                self.settings.ring_trigger == usage,
                cx,
                move |this, cx| {
                    this.settings.ring_trigger = usage;
                    this.settings.save();
                    cx.notify();
                },
            ));
        }
        card = card
            .child(settings_divider(cx))
            .child(settings_row(IconName::Mouse, "Opened by", "Which button opens the ring.", cx))
            .child(h_flex().pl(px(ROW_INDENT)).child(triggers))
            .child(
                div()
                    .pl(px(ROW_INDENT))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::t(
                        "If the button also does its own action, set it to Disabled on the mouse's Buttons page.",
                    )),
            );

        let mut counts = segmented(cx).justify_end();
        for count in 4..=8usize {
            counts = counts.child(self.chip(
                format!("ring-count-{count}"),
                count.to_string(),
                self.settings.ring_count == count,
                cx,
                move |this, cx| {
                    this.settings.ring_count = count;
                    this.settings.save();
                    cx.notify();
                },
            ));
        }
        card = card
            .child(settings_divider(cx))
            .child(settings_row(IconName::Mouse, "Slots", "How many actions the ring shows.", cx))
            .child(h_flex().pl(px(ROW_INDENT)).child(counts));

        for (index, action) in self.settings.ring_actions().into_iter().enumerate() {
            card = card.child(settings_divider(cx)).child(self.render_ring_slot(index, &action, cx));
        }
        card
    }

    /// One ring slot: what it runs now, and (unfolded) everything it could.
    fn render_ring_slot(&self, index: usize, action: &str, cx: &mut Context<Self>) -> Div {
        let open = self.ring_editor_open == Some(index);
        let (fg, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
        let hover = Hsla { a: 0.06, ..fg };
        let row = h_flex()
            .id(SharedString::from(format!("ring-slot-{index}")))
            .justify_between()
            .items_center()
            .gap_4()
            .px_2()
            .py_1p5()
            .rounded_lg()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .border_1()
                            .border_color(cx.theme().border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(muted)
                            .child((index + 1).to_string()),
                    )
                    .child(div().text_sm().text_color(fg).child(self.ring_action_label(action))),
            )
            .child(div().text_sm().text_color(muted).child(if open { "▴" } else { "▾" }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ring_editor_open = if this.ring_editor_open == Some(index) { None } else { Some(index) };
                cx.notify();
            }));
        let mut column = div().flex().flex_col().gap_2().child(row);
        if open {
            let mut options = segmented(cx).justify_end();
            let mut choose = |options: Div, value: String, label: String| {
                let selected = action == value.as_str();
                options.child(self.chip(
                    format!("ring-slot-{index}-{label}"),
                    label,
                    selected,
                    cx,
                    move |this, cx| {
                        this.set_ring_slot(index, &value);
                        cx.notify();
                    },
                ))
            };
            options = choose(options, String::new(), crate::i18n::t("Off").to_string());
            for name in [
                "DPI up",
                "DPI down",
                "Next profile",
                "Previous profile",
                "Play/Pause",
                "Next track",
                "Previous track",
                "Volume up",
                "Volume down",
                "Mute",
            ] {
                options = choose(options, name.to_string(), crate::i18n::t(name).to_string());
            }
            for saved in crate::macro_runner::library::Library::load().macros() {
                options = choose(options, format!("Macro:{}", saved.id), saved.name.clone());
            }
            column = column.child(h_flex().pl(px(ROW_INDENT)).child(options));
        }
        column
    }

    /// Stores one ring slot's action, padding the list to the shown count.
    fn set_ring_slot(&mut self, index: usize, action: &str) {
        let count = self.settings.ring_count.clamp(4, 8);
        if index >= count {
            return;
        }
        if self.settings.ring_items.len() < count {
            self.settings.ring_items.resize(count, String::new());
        }
        self.settings.ring_items[index] = action.to_string();
        self.settings.save();
    }

    /// What a ring slot shows for an action value.
    fn ring_action_label(&self, action: &str) -> String {
        if action.is_empty() {
            return crate::i18n::t("Off").to_string();
        }
        if let Some(id) = action.strip_prefix("Macro:") {
            let library = crate::macro_runner::library::Library::load();
            return id
                .parse()
                .ok()
                .and_then(|id| library.get(id))
                .map(|saved| saved.name.clone())
                .unwrap_or_else(|| crate::i18n::t("Macro").to_string());
        }
        crate::i18n::lookup(action).map(str::to_string).unwrap_or_else(|| action.to_string())
    }

    /// The logs folder, with a button that opens it.
    fn render_troubleshooting_card(&self, cx: &mut Context<Self>) -> Div {
        let open = Button::new("open-logs").compact().label(crate::i18n::t("Open folder")).on_click(cx.listener(
            |this, _, _, cx| match crate::logging::dir().filter(|dir| std::fs::create_dir_all(dir).is_ok()) {
                Some(dir) => cx.open_with_system(&dir),
                None => this.show_toast(crate::i18n::t("Couldn't open the logs folder."), true, cx),
            },
        ));
        settings_card(cx).child(
            settings_row(
                IconName::FolderOpen,
                "Logs and crash reports",
                "Saved only on this computer. Nothing is sent.",
                cx,
            )
            .child(open),
        )
    }

    /// Ensures the settings search input exists and is bound to `window`,
    /// preserving any existing query across window rebuilds.
    pub(super) fn rebind_settings_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self
            .settings_search
            .take()
            .map(|(state, _)| state.read(cx).value().to_string())
            .unwrap_or_default();
        self.settings_search = Some(Self::new_settings_search(query, window, cx));
    }

    fn new_settings_search(
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::i18n::t("Search settings..."))
                .default_value(query)
        });
        let changed = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        (state, changed)
    }

    pub(super) fn render_settings(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const TABS: [(IconName, &str, &str); 4] = [
            (IconName::SlidersHorizontal, "General", "Language, startup, updates, and diagnostics."),
            (IconName::Palette, "Appearance", "Choose a theme and adjust the window backdrop."),
            (IconName::Mouse, "Devices", "How changes reach your mouse."),
            (IconName::Bell, "Tray & notifications", "Taskbar battery icon, low-battery alerts, and on-screen notifications."),
        ];
        const SEARCH_INDEX: &[(usize, IconName, &str, &str, &str)] = &[
            (0, IconName::Globe, "Language", "Interface language. Applies immediately.", "locale translate i18n"),
            (0, IconName::Power, "Launch on startup", "Open OpenMouse automatically when you log in.", "autostart boot login"),
            (0, IconName::Sparkles, "Automatic update checks", "Check for newer releases at startup and every 6 hours.", "updates version"),
            (0, IconName::Sparkles, "Update channel", "Switch between Stable and Nightly releases.", "nightly stable beta prerelease"),
            (0, IconName::FolderOpen, "Logs and crash reports", "Saved only on this computer. Nothing is sent.", "troubleshooting debug folder"),
            (1, IconName::Palette, "Theme", "Choose a colour theme or open Theme Studio.", "dark light oled colors"),
            (1, IconName::Sparkles, "Window backdrop & effects", "Adjust transparency, blur, glass, and ASCII backdrop.", "mica acrylic wallpaper opacity"),
            (2, IconName::Zap, "Apply changes instantly", "Write changes to the mouse as you make them.", "instant save staged"),
            (2, IconName::Volume2, "Sound when a change is saved", "Play a quiet chime once your mouse accepts a change.", "audio chime"),
            (2, IconName::RotateCcw, "Left-click rescue shortcut", "Global shortcut to give a remapped left button its click back.", "hotkey unbind recover"),
            (2, IconName::BatteryCharging, "Battery Autopilot", "Automatically step down polling rate on desktop or low battery.", "autopilot power saver throttle polling hz auto configure"),
            (3, IconName::BatteryMedium, "Show battery in system tray", "Display the active wireless mouse's battery in the tray.", "taskbar icon"),
            (3, IconName::Pin, "Keep the icon on the taskbar", "Show the tray icon next to the clock.", "pin taskbar windows"),
            (3, IconName::Clock, "Show time left in the battery tooltip", "Add hours of use left or time until full to the tooltip.", "estimate eta"),
            (3, IconName::Palette, "Tray icon theme", "How the battery icon is drawn in the taskbar.", "minimal classic pill"),
            (3, IconName::BatteryFull, "Fully charged alerts", "Show an on-screen notice when a charging mouse reaches 100%.", "charge complete"),
            (3, IconName::BatteryLow, "Low battery alerts", "Show an on-screen warning when a mouse drops below your threshold.", "warning threshold"),
            (3, IconName::Bell, "Game notifications", "Show a message when a game with a profile launches or closes.", "overlay toast hud"),
            (3, IconName::PictureInPicture2, "Notification position", "Which corner of the screen notifications appear in.", "overlay corner sound"),
        ];

        let query = self
            .settings_search
            .as_ref()
            .map(|(state, _)| state.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();

        let selected = self.settings_tab.min(TABS.len() - 1);
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        let search_box = self.settings_search.as_ref().map(|(state, _)| {
            div().w(px(260.)).child(
                Input::new(state)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted)),
            )
        });

        let header = h_flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t("Settings")))
                    .child(div().text_sm().text_color(muted).child(crate::i18n::t("Appearance and app preferences"))),
            )
            .children(search_box);

        let content: AnyElement = if !words.is_empty() {
            let matches: Vec<_> = SEARCH_INDEX
                .iter()
                .filter(|&&(tab, _, title, desc, keywords)| {
                    let haystack = format!(
                        "{} {} {} {} {} {}",
                        title,
                        crate::i18n::t(title),
                        desc,
                        crate::i18n::t(desc),
                        TABS[tab].1,
                        keywords
                    )
                    .to_lowercase();
                    words.iter().all(|w| haystack.contains(w))
                })
                .collect();

            if matches.is_empty() {
                settings_card(cx)
                    .items_center()
                    .py_8()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(crate::i18n::t("No matching settings found.")),
                    )
                    .into_any_element()
            } else {
                let mut card = settings_card(cx);
                for (i, &&(tab, row_icon, title, desc, _)) in matches.iter().enumerate() {
                    if i > 0 {
                        card = card.child(settings_divider(cx));
                    }
                    let tab_label = crate::i18n::t(TABS[tab].1);
                    card = card.child(
                        div()
                            .id(format!("settings-search-hit-{i}"))
                            .cursor_pointer()
                            .rounded(cx.theme().radius)
                            .px_2()
                            .mx(px(-8.))
                            .hover(|h| h.bg(Hsla { a: 0.06, ..fg }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings_tab = tab;
                                if let Some((state, _)) = &this.settings_search {
                                    state.update(cx, |s, cx| s.set_value("", window, cx));
                                }
                                window.blur(cx);
                                cx.notify();
                            }))
                            .child(
                                settings_row(row_icon, title, desc, cx).child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(Hsla { a: 0.12, ..accent })
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(accent)
                                        .child(tab_label),
                                ),
                            ),
                    );
                }
                settings_group("Search results", card, cx).into_any_element()
            }
        } else {
            let body = match selected {
                0 => self.render_general_card(cx),
                1 => self.render_appearance_card(cx),
                2 => self.render_devices_card(cx),
                _ => self.render_notifications_card(cx),
            };
            let mut tab_bar = segmented(cx);
            for (index, (tab_icon, label, _)) in TABS.iter().enumerate() {
                let active = index == selected;
                tab_bar = tab_bar.child(
                    div()
                        .id(format!("settings-tab-{index}"))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .px_3()
                        .py_1p5()
                        .rounded(cx.theme().radius)
                        .text_xs()
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(if active { fg } else { muted })
                        .when(active, |el| el.bg(Hsla { a: 0.16, ..accent }))
                        .when(!active, |el| el.hover(|h| h.bg(Hsla { a: 0.07, ..fg }).text_color(fg)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings_tab = index;
                            window.blur(cx);
                            cx.notify();
                        }))
                        .child(Icon::new(*tab_icon).size(px(14.)).text_color(if active { accent } else { muted }))
                        .child(crate::i18n::t(label)),
                );
            }
            let (icon, title, description) = TABS[selected];
            div()
                .flex()
                .flex_col()
                .gap_6()
                .child(tab_bar)
                .child(settings_section(icon, title, description, body, cx))
                .into_any_element()
        };

        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .max_w(px(860.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(header)
                    .child(content),
            )
            .into_any_element()
    }

    /// A slider setting: its row shows the value, the slider sits underneath.
    fn render_effect_slider(
        &self,
        icon: IconName,
        label: &'static str,
        description: &'static str,
        state: &Option<Entity<SliderState>>,
        value_text: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slider = match state {
            Some(state) => div().child(Slider::new(state)).into_any_element(),
            None => div().into_any_element(),
        };
        let value = div().text_sm().text_color(cx.theme().foreground).child(value_text);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(settings_row(icon, label, description, cx).child(value))
            .child(div().pl(px(ROW_INDENT)).child(slider))
            .into_any_element()
    }
}
