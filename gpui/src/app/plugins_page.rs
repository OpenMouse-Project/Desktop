//! Optional integrations: a tile for each, and its own page of settings.

use super::*;
use super::settings_page::{settings_card, settings_divider, ROW_INDENT};

const SITE_URL: &str = "https://openmouse.app";
/// Stands in for a game in the preview while none is running.
const SAMPLE_GAME: &str = "Counter-Strike 2";

fn verified(cx: &App) -> Div {
    let accent = cx.theme().primary;
    h_flex()
        .flex_none()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(Hsla { a: 0.14, ..accent })
        .child(Icon::new(IconName::BadgeCheck).size(px(12.)).text_color(accent))
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(accent).child(crate::i18n::t("Verified by OpenMouse")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MarketplaceTab {
    Plugins,
    Themes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Plugin {
    Obs,
    Discord,
}

impl Plugin {
    const ALL: [Plugin; 2] = [Plugin::Obs, Plugin::Discord];

    fn name(self) -> &'static str {
        match self {
            Plugin::Obs => "OBS overlay",
            Plugin::Discord => "Discord Rich Presence",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Plugin::Obs => "Show the mouse you're using on stream, with its DPI, polling rate and battery.",
            Plugin::Discord => "Show your mouse and current game in your Discord status.",
        }
    }

    fn mark(self, cx: &App) -> Div {
        let accent = cx.theme().primary;
        let glyph = match self {
            Plugin::Obs => Icon::new(IconName::MonitorPlay).size(px(22.)).text_color(accent).into_any_element(),
            Plugin::Discord => img(super::chrome::themed_discord(accent)).w(px(24.)).h(px(18.)).into_any_element(),
        };
        div()
            .size(px(44.))
            .flex_none()
            .rounded_lg()
            .bg(Hsla { a: 0.14, ..accent })
            .flex()
            .items_center()
            .justify_center()
            .child(glyph)
    }
}

fn heading(title: &'static str, description: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(crate::i18n::t(title)))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::t(description)))
}

impl AppView {
    pub(super) fn render_plugins(&self, view_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let sidebar = self.sidebar_width();
        let avail = (view_width - sidebar - 48.0).max(320.0);
        let cols = ((avail + 16.0) / 336.0).floor().max(1.0);
        let card_w = ((avail - 16.0 * (cols - 1.0)) / cols).floor() - 1.0;
        let body = if self.theme_studio.is_some() {
            self.render_theme_studio(cx)
        } else if let Some(plugin) = self.plugin_open {
            self.render_plugin(plugin, cx)
        } else {
            self.render_marketplace_home(card_w, cx)
        };
        let mut root = div()
            .relative()
            .size_full()
            .child(
                div()
                    .size_full()
                    .overflow_y_scrollbar()
                    .child(
                        body.w_full()
                            .p_6()
                            .flex()
                            .flex_col()
                            .gap_6(),
                    ),
            );
        if self.marketplace_auth_modal {
            root = root.child(self.render_discord_auth_modal(cx));
        }
        root.into_any_element()
    }

    fn render_discord_auth_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let surface = cx.theme().sidebar;
        let waiting = self.marketplace_signing_in;

        div()
            .id("discord-auth-backdrop")
            .absolute()
            .inset_0()
            .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.65 })
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .id("discord-auth-modal")
                    .w(px(440.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(Hsla { a: 0.65, ..border })
                    .bg(surface)
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .size(px(42.))
                                    .flex_none()
                                    .rounded_lg()
                                    .bg(Hsla { a: 0.16, ..accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(img(super::chrome::themed_discord(accent)).w(px(22.)).h(px(17.))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(crate::i18n::t("Sign in with Discord to publish")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(crate::i18n::t("OpenMouse Marketplace")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(Hsla { a: 0.4, ..border })
                            .bg(Hsla { a: 0.04, ..fg })
                            .text_xs()
                            .text_color(muted)
                            .child(
                                "Discord sign-in is required before publishing themes to prevent spam, abuse, and bot activity. We only read your Discord username and user ID to credit you as the author and let you update your own themes.",
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                div()
                                    .id("discord-modal-cancel")
                                    .h(px(34.))
                                    .px_4()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(Hsla { a: 0.45, ..border })
                                    .bg(Hsla { a: 0.05, ..fg })
                                    .hover(move |b| b.bg(Hsla { a: 0.11, ..fg }))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(crate::i18n::t("Cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.marketplace_auth_modal = false;
                                        this.marketplace_signing_in = false;
                                        this.pending_upload_theme = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("discord-modal-continue")
                                    .h(px(34.))
                                    .px_4()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(Hsla { a: 0.5, ..accent })
                                    .bg(Hsla { a: if waiting { 0.10 } else { 0.22 }, ..accent })
                                    .when(!waiting, |b| b.hover(move |b| b.bg(Hsla { a: 0.32, ..accent })).cursor_pointer())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if waiting { muted } else { fg })
                                    .child(if waiting {
                                        "Waiting for Discord…"
                                    } else {
                                        "Continue with Discord"
                                    })
                                    .when(!waiting, |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.start_discord_sign_in(cx);
                                        }))
                                    }),
                            ),
                    ),
            )
    }

    /// Reloads local `.css` themes and fetches the latest remote Marketplace
    /// catalog in the background.
    pub(super) fn refresh_marketplace(&mut self, cx: &mut Context<Self>) {
        self.installed_themes = crate::marketplace::list_installed_themes();
        if self.marketplace_loading {
            cx.notify();
            return;
        }
        self.marketplace_loading = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let catalog = cx
                .background_executor()
                .spawn(async { crate::marketplace::fetch_catalog() })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_catalog = catalog;
                this.marketplace_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn install_and_apply_theme(
        &mut self,
        entry: crate::marketplace::MarketplaceTheme,
        cx: &mut Context<Self>,
    ) {
        if self.marketplace_busy_id.is_some() {
            return;
        }
        let id = entry.id.clone();
        self.marketplace_busy_id = Some(id.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let css = crate::marketplace::fetch_theme_css(&entry)?;
                    crate::marketplace::install_theme_css(&entry.id, &css)
                })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(installed) => {
                        let name = installed.theme.name.clone();
                        let installed_id = installed.theme.id.clone();
                        this.installed_themes = crate::marketplace::list_installed_themes();
                        let previous = cx.theme().colors;
                        this.marketplace_preview = None;
                        this.settings.custom_theme = Some(installed_id);
                        this.settings.save();
                        this.repaint_theme(None, cx);
                        this.theme_seq += 1;
                        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
                        this.show_toast(format!("Applied theme: {name}"), false, cx);
                    }
                    Err(err) => {
                        this.show_toast(format!("Couldn't install theme: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_discord_sign_in(&mut self, cx: &mut Context<Self>) {
        if self.marketplace_signing_in {
            return;
        }
        self.marketplace_signing_in = true;
        self.show_toast("Complete Discord sign-in in your browser…", false, cx);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async { crate::marketplace::sign_in_with_discord() })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_signing_in = false;
                match result {
                    Ok(session) => {
                        let name = session.username.clone();
                        this.settings.marketplace_session = Some(session);
                        this.settings.save();
                        this.marketplace_auth_modal = false;
                        if let Some(pending) = this.pending_upload_theme.take() {
                            this.show_toast(format!("Signed in as {name} - publishing theme…"), false, cx);
                            this.upload_local_theme(pending, cx);
                        } else {
                            this.show_toast(format!("Signed in as {name}"), false, cx);
                        }
                    }
                    Err(err) => {
                        this.show_toast(err, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sign_out_discord(&mut self, cx: &mut Context<Self>) {
        self.settings.marketplace_session = None;
        self.settings.save();
        self.show_toast("Signed out of Marketplace", false, cx);
        cx.notify();
    }

    pub(super) fn upload_local_theme(
        &mut self,
        installed: crate::marketplace::InstalledTheme,
        cx: &mut Context<Self>,
    ) {
        if self.marketplace_busy_id.is_some() {
            return;
        }
        let Some(session) = self.settings.marketplace_session.clone() else {
            self.pending_upload_theme = Some(installed);
            self.marketplace_auth_modal = true;
            cx.notify();
            return;
        };
        let id = installed.theme.id.clone();
        let name = installed.theme.name.clone();
        self.marketplace_busy_id = Some(id);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::marketplace::submit_theme(&installed, &session.token) })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(status) => {
                        let msg = if status == "pending" {
                            format!("Submitted “{name}” for review!")
                        } else {
                            format!("Published “{name}” to Marketplace!")
                        };
                        this.show_toast(msg, false, cx);
                        this.refresh_marketplace(cx);
                    }
                    Err(err) => {
                        if err.contains("Sign in with Discord") {
                            this.settings.marketplace_session = None;
                            this.settings.save();
                        }
                        this.show_toast(format!("Upload failed: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview_catalog_theme(
        &mut self,
        entry: crate::marketplace::MarketplaceTheme,
        cx: &mut Context<Self>,
    ) {
        // Toggle off if already previewing this theme.
        if self.marketplace_preview.as_ref().is_some_and(|p| p.id == entry.id) {
            let previous = cx.theme().colors;
            self.marketplace_preview = None;
            self.repaint_theme(None, cx);
            self.theme_seq += 1;
            crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
            cx.notify();
            return;
        }
        if self.marketplace_busy_id.is_some() {
            return;
        }
        self.marketplace_busy_id = Some(entry.id.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let css = crate::marketplace::fetch_theme_css(&entry)?;
                    crate::marketplace::parse_css_theme(&entry.id, &css)
                })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(parsed) => {
                        let previous = cx.theme().colors;
                        this.marketplace_preview = Some(parsed);
                        this.repaint_theme(None, cx);
                        this.theme_seq += 1;
                        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
                    }
                    Err(err) => {
                        this.show_toast(format!("Couldn't preview theme: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_marketplace_home(&self, card_w: f32, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let tabs = h_flex()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(Hsla { a: 0.08, ..cx.theme().foreground })
            .child(self.chip(
                "marketplace-tab-plugins".into(),
                "Plugins".into(),
                self.marketplace_tab == MarketplaceTab::Plugins,
                cx,
                |this, cx| {
                    this.marketplace_tab = MarketplaceTab::Plugins;
                    cx.notify();
                },
            ))
            .child(self.chip(
                "marketplace-tab-themes".into(),
                "Themes".into(),
                self.marketplace_tab == MarketplaceTab::Themes,
                cx,
                |this, cx| {
                    this.marketplace_tab = MarketplaceTab::Themes;
                    this.refresh_marketplace(cx);
                },
            ));

        let header = h_flex()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t("Marketplace")))
                    .child(div().text_sm().text_color(muted).child(match self.marketplace_tab {
                        MarketplaceTab::Plugins => "Optional integrations and extensions. Choose one to set it up.",
                        MarketplaceTab::Themes => "Community CSS themes and your local themes folder.",
                    })),
            )
            .child(tabs);

        let content = match self.marketplace_tab {
            MarketplaceTab::Plugins => self.render_plugin_tiles(card_w, cx),
            MarketplaceTab::Themes => self.render_themes_tab(card_w, cx),
        };
        div().child(header).child(content)
    }

    fn render_themes_tab(&self, card_w: f32, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let danger = cx.theme().danger;
        let style = crate::theme::active_style();
        let surface = style.card_surface(cx);
        let card_radius = style.radius_lg();
        let card_bw = px(style.border_width());
        let card_border = style.border_color(border, 0.55);

        // Mini-app preview banner rendered directly from the theme's 5 swatches:
        // [bg, sidebar, muted/card, accent, fg]
        let theme_preview_banner = |colors: &[Hsla]| {
            let p_bg = colors.first().copied().unwrap_or(cx.theme().background);
            let p_sidebar = colors.get(1).copied().unwrap_or(p_bg);
            let p_card = colors.get(2).copied().unwrap_or(p_sidebar);
            let p_accent = colors.get(3).copied().unwrap_or(accent);
            let p_fg = colors.get(4).copied().unwrap_or(fg);

            h_flex()
                .w_full()
                .h(px(112.))
                .rounded_lg()
                .overflow_hidden()
                .border_1()
                .border_color(Hsla { a: 0.35, ..border })
                .bg(p_bg)
                // Mini sidebar
                .child(
                    div()
                        .w(px(74.))
                        .h_full()
                        .bg(p_sidebar)
                        .border_r_1()
                        .border_color(Hsla { a: 0.25, ..p_fg })
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        // Mini brand bar
                        .child(div().h(px(6.)).w(px(44.)).rounded_full().bg(Hsla { a: 0.75, ..p_fg }))
                        // Active nav pill
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .px_1p5()
                                .py_1()
                                .rounded_md()
                                .bg(Hsla { a: 0.18, ..p_accent })
                                .child(div().size(px(5.)).rounded_full().bg(p_accent))
                                .child(div().h(px(5.)).flex_1().rounded_full().bg(p_fg)),
                        )
                        // Inactive nav items
                        .child(div().h(px(5.)).w(px(36.)).rounded_full().bg(Hsla { a: 0.28, ..p_fg }))
                        .child(div().h(px(5.)).w(px(42.)).rounded_full().bg(Hsla { a: 0.22, ..p_fg })),
                )
                // Mini main content area
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .p_3()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(div().h(px(7.)).w(px(84.)).rounded_full().bg(Hsla { a: 0.85, ..p_fg }))
                                .child(div().h(px(5.)).w(px(120.)).rounded_full().bg(Hsla { a: 0.30, ..p_fg })),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_end()
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(44.))
                                        .rounded_md()
                                        .bg(p_card)
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..p_accent })
                                        .p_2()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .child(div().h(px(5.)).w(px(48.)).rounded_full().bg(Hsla { a: 0.70, ..p_fg }))
                                        .child(div().h(px(10.)).w_full().rounded_sm().bg(p_accent)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(44.))
                                        .rounded_md()
                                        .bg(p_card)
                                        .border_1()
                                        .border_color(Hsla { a: 0.18, ..p_fg })
                                        .p_2()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .child(div().h(px(5.)).w(px(40.)).rounded_full().bg(Hsla { a: 0.50, ..p_fg }))
                                        .child(div().h(px(10.)).w_full().rounded_sm().bg(Hsla { a: 0.14, ..p_fg })),
                                ),
                        ),
                )
        };

        let active_label = self.settings.custom_theme.as_deref().map(|id| {
            self.installed_themes
                .iter()
                .find(|t| t.theme.id == id)
                .map(|t| t.theme.name.clone())
                .unwrap_or_else(|| id.to_string())
        });

        let toolbar = h_flex()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .id("new-theme-template")
                            .h(px(32.))
                            .px_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(Hsla { a: 0.5, ..accent })
                            .bg(Hsla { a: 0.18, ..accent })
                            .hover(move |b| b.bg(Hsla { a: 0.28, ..accent }))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(Icon::new(IconName::Plus).size(px(13.)).text_color(accent))
                            .child(crate::i18n::t("Create theme"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_theme_studio(None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-themes-folder")
                            .compact()
                            .icon(IconName::FolderOpen)
                            .label(crate::i18n::t("Themes folder"))
                            .on_click(cx.listener(|_, _, _, _| {
                                crate::marketplace::open_themes_folder();
                            })),
                    )
                    .child(
                        Button::new("refresh-marketplace")
                            .compact()
                            .label(if self.marketplace_loading { "Refreshing…" } else { "Refresh" })
                            .disabled(self.marketplace_loading)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_marketplace(cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when_some(self.settings.marketplace_session.clone(), |row, session| {
                        row.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .pl_2p5()
                                .pr_1p5()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .border_color(Hsla { a: 0.45, ..border })
                                .bg(Hsla { a: 0.05, ..fg })
                                .child(img(super::chrome::themed_discord(accent)).w(px(14.)).h(px(11.)))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(session.username))
                                .child(
                                    Button::new("discord-sign-out")
                                        .compact()
                                        .ghost()
                                        .label(crate::i18n::t("Sign out"))
                                        .on_click(cx.listener(|this, _, _, cx| this.sign_out_discord(cx))),
                                ),
                        )
                    })
                    .when(active_label.is_some() || self.marketplace_preview.is_some(), |row| {
                        row.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .pl_3()
                                .pr_1p5()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .border_color(Hsla { a: 0.35, ..accent })
                                .bg(Hsla { a: 0.08, ..accent })
                                .child(div().size(px(7.)).rounded_full().bg(accent))
                                .when_some(active_label.clone(), |r, name| {
                                    r.child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Active:")))
                                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(name)),
                                    )
                                })
                                .child(
                                    Button::new("reset-custom-theme")
                                        .compact()
                                        .ghost()
                                        .label(if self.marketplace_preview.is_some() {
                                            "Exit preview"
                                        } else {
                                            "Reset"
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if this.marketplace_preview.is_some() {
                                                this.set_preview_theme(None, window, cx);
                                            } else {
                                                this.set_custom_theme(None, window, cx);
                                            }
                                        })),
                                ),
                        )
                    }),
            );

        let mut col = div().flex().flex_col().gap_6().child(toolbar);

        // Live preview banner.
        if let Some(preview) = &self.marketplace_preview {
            let preview_id = preview.id.clone();
            let preview_name = preview.name.clone();
            let catalog_match = self
                .marketplace_catalog
                .themes
                .iter()
                .find(|t| t.id == preview_id)
                .cloned();
            col = col.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(accent)
                    .bg(Hsla { a: 0.10, ..accent })
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(format!("Previewing “{preview_name}” - not saved yet.")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("cancel-theme-preview")
                                    .compact()
                                    .label(crate::i18n::t("Cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.set_preview_theme(None, window, cx);
                                    })),
                            )
                            .when_some(catalog_match, |row, entry| {
                                row.child(
                                    Button::new("keep-theme-preview")
                                        .compact()
                                        .primary()
                                        .label(crate::i18n::t("Install & keep"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.install_and_apply_theme(entry.clone(), cx);
                                        })),
                                )
                            }),
                    ),
            );
        }

        // User-created local `.css` themes that aren't part of the Marketplace catalog.
        let local_only: Vec<&crate::marketplace::InstalledTheme> = self
            .installed_themes
            .iter()
            .filter(|t| {
                let own = self
                    .settings
                    .marketplace_session
                    .as_ref()
                    .is_some_and(|s| s.username == t.theme.author);
                own || !self
                    .marketplace_catalog
                    .themes
                    .iter()
                    .any(|c| c.id == t.theme.id && c.author == t.theme.author)
            })
            .collect();
        if !local_only.is_empty() {
            let mut local_grid = h_flex().flex_wrap().gap_4().items_stretch();
            for item in local_only {
                let id = item.theme.id.clone();
                let active = self.settings.custom_theme.as_deref() == Some(id.as_str())
                    && self.marketplace_preview.is_none();
                let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
                let apply_id = id.clone();
                let edit_item = (*item).clone();
                let upload_item = (*item).clone();
                let remove_id = id.clone();
                let remove_name = item.theme.name.clone();
                let mut feature_tags: Vec<String> = Vec::new();
                if let Some(font) = &item.theme.typography.font_family {
                    feature_tags.push(font.clone());
                }
                if !item.theme.ascii.enabled {
                    feature_tags.push("No ASCII".to_string());
                } else if item.theme.ascii.pattern != crate::marketplace::AsciiPattern::Clouds {
                    feature_tags.push(format!("ASCII: {}", item.theme.ascii.pattern.label()));
                }
                if item.theme.backdrop.gradient_from.is_some() || item.theme.backdrop.image.is_some() {
                    feature_tags.push("Backdrop".to_string());
                }
                if let Some(r) = item.theme.layout.radius {
                    if r <= 0.5 {
                        feature_tags.push("Sharp".to_string());
                    }
                }
                local_grid = local_grid.child(
                    div()
                        .w(px(card_w))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap(style.card_gap())
                        .p(style.card_padding())
                        .rounded(card_radius)
                        .border(card_bw)
                        .border_color(if active { accent } else { card_border })
                        .bg(surface)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(theme_preview_banner(&item.theme.swatches))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(fg)
                                                        .truncate()
                                                        .child(item.theme.name.clone()),
                                                )
                                                .when(active, |r| r.child(accent_badge("Active", accent, fg))),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(format!("Local CSS · by {} · v{}", item.theme.author, item.theme.version)),
                                        )
                                        .when(!feature_tags.is_empty(), |col| {
                                            col.child(h_flex().gap_1().flex_wrap().children(
                                                feature_tags.into_iter().map(|tag| Tag::secondary().small().child(tag)),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new(SharedString::from(format!("apply-local-{id}")))
                                        .flex_1()
                                        .compact()
                                        .when(!active, |b| b.primary())
                                        .disabled(active)
                                        .label(if active { "Active" } else { "Apply" })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.set_custom_theme(Some(apply_id.clone()), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("edit-local-{id}")))
                                        .compact()
                                        .label(crate::i18n::t("Edit"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_theme_studio(Some(&edit_item), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("upload-local-{id}")))
                                        .compact()
                                        .disabled(is_busy)
                                        .label(if is_busy { "Uploading…" } else { "Upload" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.upload_local_theme(upload_item.clone(), cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("remove-local-{id}")))
                                        .compact()
                                        .label(crate::i18n::t("Remove"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Err(err) = crate::marketplace::remove_theme(&remove_id) {
                                                this.show_toast(err, true, cx);
                                                return;
                                            }
                                            if this.settings.custom_theme.as_deref() == Some(remove_id.as_str()) {
                                                this.set_custom_theme(None, window, cx);
                                            }
                                            this.installed_themes = crate::marketplace::list_installed_themes();
                                            this.show_toast(format!("Removed {remove_name}"), false, cx);
                                            cx.notify();
                                        })),
                                ),
                        ),
                );
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Your custom themes")))
                    .child(local_grid),
            );
        }

        // Main Marketplace themes grid (each theme appears once, showing Installed/Active/Remove inline).
        let mut catalog_grid = h_flex().flex_wrap().gap_4().items_stretch();
        for entry in &self.marketplace_catalog.themes {
            let id = entry.id.clone();
            let is_installed = self.installed_themes.iter().any(|t| t.theme.id == id);
            let is_active = self.settings.custom_theme.as_deref() == Some(id.as_str())
                && self.marketplace_preview.is_none();
            let is_previewing = self.marketplace_preview.as_ref().is_some_and(|p| p.id == id);
            let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
            let swatches: Vec<Hsla> = entry
                .swatches
                .iter()
                .filter_map(|hex| crate::marketplace::parse_css_color(hex))
                .collect();
            let preview_entry = entry.clone();
            let install_entry = entry.clone();
            let apply_id = id.clone();
            let remove_id = id.clone();
            let remove_name = entry.name.clone();

            catalog_grid = catalog_grid.child(
                div()
                    .w(px(card_w))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(style.card_gap())
                    .p(style.card_padding())
                    .rounded(card_radius)
                    .border(card_bw)
                    .border_color(if is_active || is_previewing { accent } else { card_border })
                    .bg(surface)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(theme_preview_banner(&swatches))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(fg)
                                                            .truncate()
                                                            .child(entry.name.clone()),
                                                    )
                                                    .when(entry.verified, |r| {
                                                        r.child(
                                                            Icon::new(IconName::BadgeCheck)
                                                                .size(px(14.))
                                                                .text_color(accent),
                                                        )
                                                    }),
                                            )
                                            .when(is_active, |r| r.child(accent_badge("Active", accent, fg)))
                                            .when(!is_active && is_installed, |r| {
                                                r.child(Tag::secondary().small().child(crate::i18n::t("Installed")))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("by {} · v{}", entry.author, entry.version)),
                                    )
                                    .when(!entry.description.is_empty(), |d| {
                                        d.child(div().text_xs().text_color(muted).child(entry.description.clone()))
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .when(is_installed && is_active, |row| {
                                let remove_id = remove_id.clone();
                                let remove_name = remove_name.clone();
                                row.child(
                                    h_flex()
                                        .flex_1()
                                        .h(px(32.))
                                        .gap_1p5()
                                        .items_center()
                                        .justify_center()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.35, ..accent })
                                        .bg(Hsla { a: 0.12, ..accent })
                                        .child(Icon::new(IconName::Check).size(px(13.)).text_color(accent))
                                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Active"))),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("remove-catalog-{id}")))
                                        .h(px(32.))
                                        .px_3()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..border })
                                        .bg(Hsla { a: 0.05, ..fg })
                                        .hover(move |b| {
                                            b.border_color(Hsla { a: 0.55, ..danger })
                                                .bg(Hsla { a: 0.14, ..danger })
                                                .text_color(danger)
                                        })
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .child(crate::i18n::t("Remove"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Err(err) = crate::marketplace::remove_theme(&remove_id) {
                                                this.show_toast(err, true, cx);
                                                return;
                                            }
                                            if this.settings.custom_theme.as_deref() == Some(remove_id.as_str()) {
                                                this.set_custom_theme(None, window, cx);
                                            }
                                            this.installed_themes = crate::marketplace::list_installed_themes();
                                            this.show_toast(format!("Removed {remove_name}"), false, cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(is_installed && !is_active, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("apply-catalog-{id}")))
                                        .flex_1()
                                        .h(px(32.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..accent })
                                        .bg(Hsla { a: 0.18, ..accent })
                                        .hover(move |b| b.bg(Hsla { a: 0.28, ..accent }))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(crate::i18n::t("Apply"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.set_custom_theme(Some(apply_id.clone()), window, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("remove-catalog-{id}")))
                                        .h(px(32.))
                                        .px_3()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..border })
                                        .bg(Hsla { a: 0.05, ..fg })
                                        .hover(move |b| {
                                            b.border_color(Hsla { a: 0.55, ..danger })
                                                .bg(Hsla { a: 0.14, ..danger })
                                                .text_color(danger)
                                        })
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .child(crate::i18n::t("Remove"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Err(err) = crate::marketplace::remove_theme(&remove_id) {
                                                this.show_toast(err, true, cx);
                                                return;
                                            }
                                            if this.settings.custom_theme.as_deref() == Some(remove_id.as_str()) {
                                                this.set_custom_theme(None, window, cx);
                                            }
                                            this.installed_themes = crate::marketplace::list_installed_themes();
                                            this.show_toast(format!("Removed {remove_name}"), false, cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(!is_installed, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("preview-theme-{id}")))
                                        .flex_1()
                                        .h(px(32.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..border })
                                        .bg(Hsla { a: 0.05, ..fg })
                                        .hover(move |b| b.bg(Hsla { a: 0.11, ..fg }))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(if is_previewing { "Stop preview" } else { "Preview" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.preview_catalog_theme(preview_entry.clone(), cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("install-theme-{id}")))
                                        .flex_1()
                                        .h(px(32.))
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(Hsla { a: 0.45, ..accent })
                                        .bg(Hsla { a: 0.18, ..accent })
                                        .hover(move |b| b.bg(Hsla { a: 0.28, ..accent }))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(if is_busy { "Installing…" } else { "Install" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.install_and_apply_theme(install_entry.clone(), cx);
                                        })),
                                )
                            }),
                    ),
            );
        }

        col.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(catalog_grid)
                .child(div().text_xs().text_color(muted).child(
                    "Drop any custom .css theme into the themes folder and click Refresh to load it immediately.",
                )),
        )
    }

    /// Off, trying, or working.
    fn plugin_state(&self, plugin: Plugin, cx: &App) -> Div {
        let (on, working) = match plugin {
            Plugin::Obs => (self.settings.obs_overlay, self.obs.is_running()),
            Plugin::Discord => (self.settings.discord_presence, self.presence.is_connected()),
        };
        let (text, colour) = match (on, working, plugin) {
            (false, ..) => ("Off", cx.theme().muted_foreground),
            (true, true, Plugin::Obs) => ("Running", cx.theme().primary),
            (true, true, Plugin::Discord) => ("Connected", cx.theme().primary),
            (true, false, Plugin::Obs) => ("Couldn't start", cx.theme().danger),
            (true, false, Plugin::Discord) => ("Waiting for Discord", cx.theme().muted_foreground),
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded_full().bg(colour))
            .child(div().text_xs().text_color(colour).child(text))
    }

    fn render_plugin_banner(&self, plugin: Plugin, cx: &App) -> Div {
        let bg = cx.theme().background;
        let card = cx.theme().sidebar;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;

        let inner = match plugin {
            Plugin::Obs => h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(card)
                .border_1()
                .border_color(Hsla { a: 0.45, ..accent })
                .child(plugin.mark(cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child("Superlight 2"),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(Hsla { a: 0.16, ..accent })
                                        .text_xs()
                                        .text_color(accent)
                                        .child("800 DPI"),
                                )
                                .child(div().text_xs().text_color(muted).child("1000 Hz · 84%")),
                        ),
                ),
            Plugin::Discord => h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(card)
                .border_1()
                .border_color(Hsla { a: 0.35, ..border })
                .child(plugin.mark(cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child("OpenMouse Desktop"),
                        )
                        .child(div().text_xs().text_color(muted).child(SAMPLE_GAME))
                        .child(div().text_xs().text_color(accent).child("800 DPI · 1000 Hz")),
                ),
        };

        div()
            .w_full()
            .h(px(112.))
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(Hsla { a: 0.35, ..border })
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .p_3()
            .child(inner)
    }

    fn render_plugin_tiles(&self, card_w: f32, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let surface = Hsla { a: 0.82, ..cx.theme().sidebar };

        let mut tiles = h_flex().flex_wrap().gap_4().items_stretch();
        for plugin in Plugin::ALL {
            let active = match plugin {
                Plugin::Obs => self.settings.obs_overlay && self.obs.is_running(),
                Plugin::Discord => self.settings.discord_presence && self.presence.is_connected(),
            };
            tiles = tiles.child(
                div()
                    .id(plugin.name())
                    .w(px(card_w))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .border_1()
                    .border_color(if active { accent } else { Hsla { a: 0.55, ..border } })
                    .bg(surface)
                    .hover(move |tile| tile.border_color(accent))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(self.render_plugin_banner(plugin, cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(fg)
                                                            .truncate()
                                                            .child(plugin.name()),
                                                    )
                                                    .child(
                                                        Icon::new(IconName::BadgeCheck)
                                                            .size(px(14.))
                                                            .text_color(accent),
                                                    ),
                                            )
                                            .child(self.plugin_state(plugin, cx)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(crate::i18n::t("by OpenMouse · Built-in")),
                                    )
                                    .child(div().text_xs().text_color(muted).child(plugin.about())),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("configure-plugin-{}", plugin.name())))
                            .w_full()
                            .compact()
                            .when(active, |b| b.primary())
                            .label(crate::i18n::t("Configure"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.plugin_open = Some(plugin);
                                cx.notify();
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.plugin_open = Some(plugin);
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(tiles)
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::t("Community plugins will join this Marketplace in a future update.")),
            )
    }

    fn render_plugin(&self, plugin: Plugin, cx: &mut Context<Self>) -> Div {
        let top = h_flex()
            .justify_between()
            .child(
                Button::new("plugin-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label(crate::i18n::t("Marketplace"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.plugin_open = None;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("plugin-site")
                    .ghost()
                    .compact()
                    .icon(IconName::Globe)
                    .label("openmouse.app")
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SITE_URL))),
            );
        let card = settings_card(cx)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(plugin.mark(cx))
                    .child(heading(plugin.name(), plugin.about(), cx))
                    .child(verified(cx)),
            )
            .child(settings_divider(cx));
        let card = match plugin {
            Plugin::Obs => self.render_obs_plugin(card, cx),
            Plugin::Discord => self.render_discord_plugin(card, cx),
        };
        div().child(top).child(card)
    }

    fn render_discord_plugin(&self, mut card: Div, cx: &mut Context<Self>) -> Div {
        card = card.child(self.render_switch_row(
            "discord-switch",
            IconName::MessageCircle,
            "Enable",
            "Needs Discord running. Stays on, and connects the next time Discord starts.",
            self.settings.discord_presence,
            cx,
        ));
        if self.settings.discord_presence {
            card = card
                .child(settings_divider(cx))
                .child(self.render_switch_row(
                    "discord-device",
                    IconName::Mouse,
                    "Connected mouse",
                    "Your mouse's name, e.g. PRO X SUPERLIGHT 2c.",
                    self.settings.discord_show_device,
                    cx,
                ))
                .child(self.render_switch_row(
                    "discord-game",
                    IconName::Gamepad2,
                    "Current game",
                    "\"Playing …\" while a game from your library is running.",
                    self.settings.discord_show_game,
                    cx,
                ))
                .child(self.render_switch_row(
                    "discord-stats",
                    IconName::Gauge,
                    "Live stats",
                    "Your mouse's current DPI and polling rate.",
                    self.settings.discord_show_stats,
                    cx,
                ))
                .child(settings_divider(cx))
                .child(self.discord_preview(cx))
                .child(div().pl(px(ROW_INDENT)).child(self.plugin_state(Plugin::Discord, cx)));
        }
        card
    }

    /// The status as Discord lays it out.
    fn discord_preview(&self, cx: &App) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let sample = self.settings.discord_show_game && !self.games.iter().any(|g| g.running);
        let (details, state) = self.presence_text_with(sample.then_some(SAMPLE_GAME));
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_3()
            .rounded_lg()
            .bg(Hsla { a: 0.06, ..fg })
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("PLAYING A GAME")))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("OpenMouse Desktop"))
            .child(div().text_sm().text_color(fg).child(details))
            .children((!state.is_empty()).then(|| div().text_sm().text_color(fg).child(state)))
            .children(sample.then(|| {
                div().pt_1().text_xs().text_color(muted).child(crate::i18n::t("An example game is shown. A running game replaces it."))
            }))
    }
}
