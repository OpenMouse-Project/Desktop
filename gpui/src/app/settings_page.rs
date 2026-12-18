//! The Settings page.
//!
//! Each section is a heading over its own card, and each setting in a card is a
//! row: icon, title and description, then the control.

use super::*;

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
    div().h(px(1.)).w_full().bg(cx.theme().border)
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
                } else if switch_id == "tray-battery-switch" {
                    this.settings.tray_battery_enabled = *enabled;
                    this.refresh_tray_battery();
                } else if switch_id == "tray-estimate-switch" {
                    this.settings.tray_battery_estimate = *enabled;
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
        let card = settings_card(cx)
            .child(settings_row(
                IconName::Globe,
                "Language",
                "Interface language. Applies immediately.",
                cx,
            ))
            .child(languages)
            .child(settings_divider(cx))
            .child(self.render_switch_row(
                "startup-switch",
                IconName::Power,
                "Launch on startup",
                "Open OpenMouse automatically when you log in.",
                self.settings.launch_on_startup,
                cx,
            ))
            .child(settings_divider(cx))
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
        if cfg!(target_os = "macos") {
            card.child(settings_divider(cx)).child(self.render_switch_row(
                "dock-switch",
                IconName::AppWindow,
                "Show icon in Dock",
                "Keep OpenMouse in the Dock. Turn off to run from the menu bar only.",
                self.settings.show_in_dock,
                cx,
            ))
        } else {
            card
        }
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
        settings_card(cx).child(self.render_switch_row(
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
        .child(rescue)
    }

    fn render_notifications_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = settings_card(cx).child(self.render_switch_row(
            "tray-battery-switch",
            IconName::BatteryMedium,
            "Show battery in system tray",
            "Display the active wireless mouse's battery level in the tray icon and menu.",
            self.settings.tray_battery_enabled,
            cx,
        ));
        if cfg!(windows) {
            card = card.child(settings_divider(cx)).child(self.render_switch_row(
                "tray-pin-switch",
                IconName::Pin,
                "Keep the icon on the taskbar",
                "Show the tray icon next to the clock instead of behind the ^ arrow.",
                self.settings.tray_pinned,
                cx,
            ));
        }
        if self.settings.tray_battery_enabled {
            card = card.child(settings_divider(cx)).child(self.render_switch_row(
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
            card = card
                .child(settings_divider(cx))
                .child(settings_row(
                    IconName::Palette,
                    "Tray icon theme",
                    "How the battery icon is drawn in the taskbar.",
                    cx,
                ))
                .child(themes);
        }

        card = card.child(settings_divider(cx)).child(self.render_switch_row(
            "full-charge-switch",
            IconName::BatteryFull,
            "Fully charged alerts",
            "Show an on-screen notice when a charging mouse reaches 100%.",
            self.settings.full_charge_alert,
            cx,
        ));

        card = card.child(settings_divider(cx)).child(self.render_switch_row(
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
            card = card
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

        card = card.child(settings_divider(cx)).child(self.render_switch_row(
            "overlay-switch",
            IconName::Bell,
            "Game notifications",
            "Show a message on screen when a game with a profile launches or closes. Appears over the game without taking focus.",
            self.settings.overlay_enabled,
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
            card = card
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

        card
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

    pub(super) fn render_settings(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const TABS: [(IconName, &str, &str); 5] = [
            (IconName::Palette, "Appearance", "Choose a theme and adjust the window backdrop."),
            (IconName::SlidersHorizontal, "General", "How the app starts."),
            (IconName::Mouse, "Devices", "How changes reach your mouse."),
            (IconName::Bell, "Tray & notifications", "Taskbar battery icon, low-battery alerts, and on-screen notifications."),
            (IconName::Wrench, "Troubleshooting", "Help with finding what went wrong."),
        ];
        let selected = self.settings_tab.min(TABS.len() - 1);
        let body = match selected {
            0 => self.render_appearance_card(cx),
            1 => self.render_general_card(cx),
            2 => self.render_devices_card(cx),
            3 => self.render_notifications_card(cx),
            _ => self.render_troubleshooting_card(cx),
        };
        let mut tab_bar = segmented(cx);
        for (index, (_, label, _)) in TABS.iter().enumerate() {
            tab_bar = tab_bar.child(self.chip(format!("settings-tab-{index}"), label.to_string(), index == selected, cx, move |this, cx| {
                this.settings_tab = index;
                cx.notify();
            }));
        }
        let (icon, title, description) = TABS[selected];
        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t("Settings")))
                            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(crate::i18n::t("Appearance and app preferences"))),
                    )
                    .child(tab_bar)
                    .child(settings_section(icon, title, description, body, cx)),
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
