//! The window frame: sidebar, title bar and toast.

use super::*;

/// Release stage label shown in the titlebar badge: every 0.x build is a
/// Beta, 1.0 and later are Public; a Nightly build is always Nightly.
pub(super) fn release_stage(version: &str) -> &'static str {
    if crate::channel::is_nightly() {
        return "Nightly";
    }
    let major = version
        .trim_start_matches('v')
        .split('.')
        .next()
        .unwrap_or("0")
        .parse::<u64>()
        .unwrap_or(0);
    if major == 0 {
        "Beta"
    } else {
        "Public"
    }
}

/// The community server, the same invite openmouse.app links to.
pub(super) const DISCORD_INVITE_URL: &str = "https://discord.gg/yxC9jzMdw6";

/// The Discord glyph (drawn in the theme colour by `themed_discord`), embedded so
/// there is no file to ship or find at runtime.
pub(super) static DISCORD_SVG: &str = include_str!("../../assets/discord.svg");

/// The Discord glyph drawn in `color`, so it follows the theme like the other
/// sidebar icons instead of being a fixed brand blue. One image per colour.
pub(super) fn themed_discord(color: Hsla) -> std::sync::Arc<Image> {
    static CACHE: std::sync::Mutex<Vec<(u32, std::sync::Arc<Image>)>> = std::sync::Mutex::new(Vec::new());
    let rgba: Rgba = color.into();
    let hex = ((rgba.r * 255.0).round() as u32) << 16 | ((rgba.g * 255.0).round() as u32) << 8 | (rgba.b * 255.0).round() as u32;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, image)) = cache.iter().find(|(h, _)| *h == hex) {
        return image.clone();
    }
    let svg = DISCORD_SVG.replace("#5865F2", &format!("#{hex:06X}"));
    let image = std::sync::Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
    cache.push((hex, image.clone()));
    image
}

impl AppView {
    /// One nav row: icon and label, styled according to the theme's `nav_style`.
    pub(super) fn nav_row(&self, id: &'static str, icon: IconName, label: &str, active: bool, collapsed: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let accent_fg = cx.theme().primary_foreground;
        let style = crate::theme::active_style();
        let nav_style = style.layout.nav_style;
        let is_solid = active && nav_style == crate::marketplace::NavStyle::Solid;
        let is_outline = active && nav_style == crate::marketplace::NavStyle::Outline;
        let is_pill = active && nav_style == crate::marketplace::NavStyle::Pill;
        let show_bar = active && matches!(nav_style, crate::marketplace::NavStyle::Pill | crate::marketplace::NavStyle::Bar);
        let text_col = if is_solid {
            accent_fg
        } else if active {
            fg
        } else {
            muted
        };
        let icon_col = if is_solid {
            accent_fg
        } else if active {
            accent
        } else {
            muted
        };
        div()
            .id(id)
            .relative()
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .when(collapsed, |row| row.justify_center())
            .gap_3()
            .h(style.nav_height())
            .px_3()
            .rounded(style.radius_md())
            .text_sm()
            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(text_col)
            .when(is_pill, |row| row.bg(Hsla { a: 0.16, ..accent }))
            .when(is_solid, |row| row.bg(accent))
            .when(is_outline, |row| {
                row.border(px(style.border_width().max(1.0)))
                    .border_color(accent)
                    .bg(Hsla { a: 0.08, ..accent })
            })
            .when(!active, |row| row.hover(|h| h.bg(Hsla { a: 0.07, ..fg }).text_color(fg)))
            .when(show_bar, |row| {
                row.child(
                    div()
                        .absolute()
                        .left(px(-6.))
                        .top(px(10.))
                        .w(px(3.))
                        .h(px(20.))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(Icon::new(icon).size(px(18.)).text_color(icon_col))
            .when(!collapsed, |row| row.child(label.to_string()))
    }

    /// A footer row (Updates, About, Help & Feedback, Settings): an icon, a
    /// title with an optional subtitle, and a chevron. `highlight` draws an
    /// accent indicator (used when an app update is available).
    pub(super) fn footer_row(
        &self,
        id: &'static str,
        glyph: AnyElement,
        title: &str,
        subtitle: Option<&str>,
        active: bool,
        highlight: bool,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let title = crate::i18n::lookup(title).unwrap_or(title);
        let subtitle = subtitle.map(|s| crate::i18n::lookup(s).unwrap_or(s));
        div()
            .id(id)
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .when(collapsed, |row| row.justify_center())
            .gap_3()
            .px_3()
            .py_2p5()
            .when(active, |row| row.bg(Hsla { a: 0.14, ..accent }))
            .when(!active && highlight, |row| {
                row.bg(Hsla { a: 0.08, ..accent })
                    .hover(move |h| h.bg(Hsla { a: 0.14, ..accent }))
            })
            .when(!active && !highlight, |row| row.hover(|h| h.bg(Hsla { a: 0.06, ..fg })))
            .child(div().w(px(22.)).flex_none().flex().items_center().justify_center().child(glyph))
            .when(!collapsed, |row| {
                row.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if active || highlight { fg } else { muted })
                                .child(title.to_string()),
                        )
                        .children(subtitle.map(|s| {
                            div()
                                .text_xs()
                                .text_color(if highlight { accent } else { muted })
                                .truncate()
                                .child(s.to_string())
                        })),
                )
                .when(highlight, |row| {
                    row.child(div().size(px(7.)).flex_none().rounded_full().bg(accent))
                })
                .child(Icon::new(IconName::ChevronRight).size(px(14.)).text_color(if highlight { accent } else { muted }))
            })
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.sidebar_collapsed;
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;

        let mut nav = div().flex().flex_col().gap_1();
        for (id, page) in [
            ("nav-overview", Page::Overview),
            ("nav-usb-map", Page::UsbMap),
            ("nav-games", Page::Games),
            ("nav-plugins", Page::Plugins),
            ("nav-supported", Page::Supported),
        ] {
            nav = nav.child(self.nav_row(id, page.icon(), page.label(), self.page == page, collapsed, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    // Choosing the page you are on goes back to its top level.
                    match page {
                        Page::Overview => {
                            this.devices.open = None;
                            this.goxlr_device = None;
                        }
                        Page::UsbMap => this.ensure_usb_topology(cx),
                        Page::Games => this.profile_editor = None,
                        Page::Plugins => this.plugin_open = None,
                        _ => {}
                    }
                    this.set_page(page, cx);
                }),
            ));
        }

        let discord = img(themed_discord(cx.theme().muted_foreground)).w(px(22.)).h(px(17.)).into_any_element();
        let on_updates = self.page == Page::Updates;
        let on_about = self.page == Page::About;
        let on_settings = self.page == Page::Settings;
        let has_update = self.update_available.is_some();
        let tone = |active: bool| if active { accent } else { cx.theme().muted_foreground };
        let updates_glyph = Icon::new(Page::Updates.icon()).size(px(18.)).text_color(tone(on_updates || has_update));
        let updates_icon: AnyElement = if has_update && collapsed {
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(updates_glyph)
                .child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .right(px(-2.))
                        .size(px(7.))
                        .rounded_full()
                        .bg(accent),
                )
                .into_any_element()
        } else {
            updates_glyph.into_any_element()
        };
        let updates_subtitle = match &self.update_available {
            Some(info) => crate::i18n::tf(
                "Update available · v{version}",
                &[("version", &info.version)],
            ),
            None if crate::channel::is_nightly() => {
                // The id is a timestamp; the date part is enough for a narrow row.
                match crate::channel::build_id().map(|id| id.to_string()) {
                    Some(build) => {
                        let day = build.get(..8).unwrap_or(&build).to_string();
                        crate::i18n::tf("Nightly · {build}", &[("build", &day)])
                    }
                    None => crate::i18n::t("Nightly").to_string(),
                }
            }
            None => crate::i18n::tf(
                "v{version} · Release notes",
                &[("version", APP_VERSION)],
            ),
        };
        let about_icon = Icon::new(Page::About.icon()).size(px(18.)).text_color(tone(on_about)).into_any_element();
        let gear = Icon::new(Page::Settings.icon()).size(px(18.)).text_color(tone(on_settings)).into_any_element();
        let style = crate::theme::active_style();
        let footer_radius = style.radius_lg();
        let row_radius = px((footer_radius.as_f32() - style.border_width()).max(0.));
        let footer = div()
            .flex()
            .flex_col()
            .rounded(footer_radius)
            .border(px(style.border_width()))
            .border_color(style.border_color(border, 0.8))
            .bg(Hsla { a: 0.04, ..fg })
            .overflow_hidden()
            .child(
                self.footer_row("footer-updates", updates_icon, "Updates", Some(&updates_subtitle), on_updates, has_update, collapsed, cx)
                    .rounded_t(row_radius)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page(Page::Updates, cx);
                    })),
            )
            .child(div().h(px(1.)).w_full().bg(style.border_color(border, 0.8)))
            .child(
                self.footer_row("footer-about", about_icon, "About", Some("Credits & sponsors"), on_about, false, collapsed, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page(Page::About, cx);
                        this.refresh_credits_once(cx);
                    })),
            )
            .child(div().h(px(1.)).w_full().bg(style.border_color(border, 0.8)))
            .child(
                self.footer_row("footer-discord", discord, "Help & Feedback", Some("Join the community server"), false, false, collapsed, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(DISCORD_INVITE_URL))),
            )
            .child(div().h(px(1.)).w_full().bg(style.border_color(border, 0.8)))
            .child(
                self.footer_row("footer-settings", gear, Page::Settings.label(), None, self.page == Page::Settings, false, collapsed, cx)
                    .rounded_b(row_radius)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page(Page::Settings, cx);
                    })),
            );
        let _ = accent;

        let sidebar_w = if collapsed { SIDEBAR_COLLAPSED_W } else { style.sidebar_width() };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(sidebar_w))
            .h_full()
            .px_3()
            .pt_3()
            .pb_3()
            .gap_6()
            .child(nav)
            .child(div().flex_1())
            .child(footer)
    }

    pub(super) fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // Badge fade mirrors the theme-transition feel: 380ms in `App.css`
        // is the full-theme swap; a hover reveal reads better faster.
        const BADGE_FADE: Duration = Duration::from_millis(160);
        let hovered = self.badge_hovered;
        let collapsed = self.sidebar_collapsed;
        // The sidebar toggle lives here, just after the window buttons.
        let toggle = Button::new("toggle-sidebar")
            .ghost()
            .compact()
            .icon(IconName::Menu)
            .accessibility_label(crate::i18n::t(if collapsed { "Expand sidebar" } else { "Collapse sidebar" }))
            .tooltip(crate::i18n::t(if collapsed { "Expand sidebar" } else { "Collapse sidebar" }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            }));
        let badge_label = match release_stage(APP_VERSION) {
            "Public" => format!("v{APP_VERSION}"),
            "Nightly" => format!("v{APP_VERSION} · {}", crate::i18n::t("Nightly").to_uppercase()),
            stage => crate::i18n::tf("v{version} · {stage}", &[("version", APP_VERSION), ("stage", crate::i18n::t(stage))]),
        };
        let fg = cx.theme().foreground;
        let border = cx.theme().border;
        let nightly = crate::channel::is_nightly();
        let badge_base = div()
            .text_xs()
            .px_1p5()
            .py_0p5()
            .rounded_full()
            .border_1()
            .child(badge_label);
        // A Nightly build says so at all times (amber, not hover-only), so it is
        // never mistaken for a Stable install in a screenshot or bug report.
        let badge: AnyElement = if nightly {
            let amber = nightly_tone();
            badge_base
                .font_weight(FontWeight::SEMIBOLD)
                .border_color(Hsla { a: 0.55, ..amber })
                .bg(Hsla { a: 0.16, ..amber })
                .text_color(fg)
                .into_any_element()
        } else {
            badge_base
                .border_color(Hsla { a: 0.35, ..border })
                .bg(Hsla { a: 0.08, ..fg })
                .text_color(cx.theme().muted_foreground)
                .when(!hovered, |this| this.invisible())
                .with_animation(
                    ElementId::NamedInteger("title-badge".into(), hovered as u64),
                    Animation::new(BADGE_FADE).with_easing(gpui_kit::base::animation::ease_out_cubic),
                    move |this, delta| {
                        // Fade + slight rise on enter, reversed on exit
                        // via the keyed id retargeting the animation.
                        let progress = if hovered { delta } else { 1.0 - delta };
                        this.opacity(progress).top(px(-4.0 * (1.0 - progress)))
                    },
                )
                .into_any_element()
        };
        let brand = h_flex()
            .id("title-brand")
            .items_center()
            .gap_2()
            .px_1()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.badge_hovered = *hovered;
                cx.notify();
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child("OpenMouse Desktop"),
            )
            .child(badge);
        // The kit's bar is a Windows caption (drag) region, which turns clicks
        // into window moves; occluding it makes the toggle a normal client hit.
        // Collapsed, the sidebar strip is narrower than the name, so the text
        // would straddle its edge; only the toggle stays over the strip.
        h_flex().items_center().gap_1().child(
            // Collapsed, the bar's 12px left inset is mirrored on the right so
            // the button centres over the icon column below it.
            div()
                .occlude()
                .when(collapsed, |slot| slot.w(px(SIDEBAR_COLLAPSED_W - 24.)).flex().justify_center())
                .child(toggle),
        ).when(!collapsed, |row| row.child(brand))
    }

    /// The bottom-of-window message, if one is showing.
    pub(super) fn render_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let accent = if toast.error { cx.theme().danger } else { cx.theme().primary };
        let style = crate::theme::active_style();
        Some(
            div()
                .absolute()
                .bottom(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .max_w(px(560.))
                        .px_4()
                        .py_3()
                        .rounded(style.radius_md())
                        .border(px(style.border_width().max(1.0)))
                        .border_color(accent)
                        .bg(Hsla { a: 1.0, ..style.card_bg.unwrap_or(cx.theme().sidebar) })
                        .when(style.layout.shadow, |el| el.shadow_lg())
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .flex()
                        .items_center()
                        .gap_2()
                        .children((!toast.error).then(|| Icon::new(IconName::Check).size(px(16.)).text_color(accent)))
                        .child(toast.text.clone()),
                )
                .into_any_element(),
        )
    }
}
