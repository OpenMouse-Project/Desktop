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
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(accent).child("Verified by OpenMouse"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MarketplaceTab {
    Plugins,
    Themes,
}

fn plugin_icon(icon: &str) -> IconName {
    match icon {
        "obs" => IconName::MonitorPlay,
        "mouse" => IconName::Mouse,
        "gamepad" => IconName::Gamepad2,
        "gauge" => IconName::Gauge,
        "zap" => IconName::Zap,
        "battery" => IconName::BatteryMedium,
        "tag" => IconName::Tag,
        "globe" => IconName::Globe,
        _ => IconName::Blocks,
    }
}

fn plugin_mark(icon: &str, cx: &App) -> Div {
    let accent = cx.theme().primary;
    let glyph = if icon == "discord" {
        img(super::chrome::themed_discord(accent))
            .w(px(24.))
            .h(px(18.))
            .into_any_element()
    } else {
        Icon::new(plugin_icon(icon))
            .size(px(22.))
            .text_color(accent)
            .into_any_element()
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

fn heading(title: impl Into<SharedString>, description: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(title.into()))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(description.into()))
}

impl AppView {
    pub(super) fn render_plugins(&self, view_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let sidebar = self.sidebar_width();
        let avail = (view_width - sidebar - 48.0).max(320.0);
        let cols = ((avail + 16.0) / 336.0).floor().max(1.0);
        let card_w = ((avail - 16.0 * (cols - 1.0)) / cols).floor() - 1.0;
        let body = if self.theme_studio.is_some() {
            self.render_theme_studio(cx)
        } else if let Some(plugin_id) = self.plugin_open.clone() {
            self.render_plugin_detail(&plugin_id, cx)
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
                                            .child("Sign in with Discord to publish"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child("OpenMouse Marketplace"),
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
                                    .child("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.marketplace_auth_modal = false;
                                        this.marketplace_signing_in = false;
                                        this.pending_upload_theme = None;
                                        this.pending_upload_plugin = None;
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

    /// Reloads local `.css` themes and community plugins, and fetches the latest
    /// remote Marketplace catalog in the background.
    pub(super) fn refresh_marketplace(&mut self, cx: &mut Context<Self>) {
        self.installed_themes = crate::marketplace::list_installed_themes();
        let snapshot = self.plugin_snapshot();
        self.plugins.reload_community(&self.settings.plugins, &snapshot);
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

    fn install_catalog_plugin(
        &mut self,
        entry: crate::marketplace::MarketplacePlugin,
        cx: &mut Context<Self>,
    ) {
        if self.marketplace_busy_id.is_some() {
            return;
        }
        let id = entry.id.clone();
        let name = entry.name.clone();
        self.marketplace_busy_id = Some(id);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bundle = crate::marketplace::fetch_plugin_bundle(&entry)?;
                    crate::marketplace::install_plugin_bundle(&bundle)
                })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(dir) => match this.plugins.register_community_dir(&dir) {
                        Ok(_) => {
                            this.show_toast(format!("Installed plugin: {name}"), false, cx);
                        }
                        Err(err) => {
                            this.show_toast(format!("Couldn't load plugin: {err}"), true, cx);
                        }
                    },
                    Err(err) => {
                        this.show_toast(format!("Couldn't install plugin: {err}"), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn uninstall_plugin(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if let Err(err) = self.plugins.uninstall(id) {
            self.show_toast(err, true, cx);
            return;
        }
        self.settings.plugins.remove(id);
        self.settings.save();
        if self.plugin_open.as_deref() == Some(id) {
            self.plugin_open = None;
        }
        self.show_toast(format!("Removed plugin: {name}"), false, cx);
        cx.notify();
    }

    pub(super) fn upload_local_plugin(
        &mut self,
        id: String,
        name: String,
        dir: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.marketplace_busy_id.is_some() {
            return;
        }
        let Some(session) = self.settings.marketplace_session.clone() else {
            self.pending_upload_plugin = Some((id, name, dir));
            self.marketplace_auth_modal = true;
            cx.notify();
            return;
        };
        self.marketplace_busy_id = Some(id);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::marketplace::submit_plugin(&dir, &session.token) })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(status) => {
                        let msg = if status == "pending" {
                            format!("Submitted plugin “{name}” for review!")
                        } else {
                            format!("Published plugin “{name}” to Marketplace!")
                        };
                        this.show_toast(msg, false, cx);
                        this.refresh_marketplace(cx);
                    }
                    Err(err) => {
                        if err.contains("Sign in with Discord") {
                            this.settings.marketplace_session = None;
                            this.settings.save();
                        }
                        this.show_toast(format!("Plugin upload failed: {err}"), true, cx);
                    }
                }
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
                        } else if let Some((id, pname, dir)) = this.pending_upload_plugin.take() {
                            this.show_toast(format!("Signed in as {name} - publishing plugin…"), false, cx);
                            this.upload_local_plugin(id, pname, dir, cx);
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
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Marketplace"))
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
                            .child("Create theme")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_theme_studio(None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-themes-folder")
                            .compact()
                            .icon(IconName::FolderOpen)
                            .label("Themes folder")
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
                                        .label("Sign out")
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
                                            .child(div().text_xs().text_color(muted).child("Active:"))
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
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.set_preview_theme(None, window, cx);
                                    })),
                            )
                            .when_some(catalog_match, |row, entry| {
                                row.child(
                                    Button::new("keep-theme-preview")
                                        .compact()
                                        .primary()
                                        .label("Install & keep")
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
                                        .label("Edit")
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
                                        .label("Remove")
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
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Your custom themes"))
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
                                                r.child(Tag::secondary().small().child("Installed"))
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
                                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child("Active")),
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
                                        .child("Remove")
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
                                        .child("Apply")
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
                                        .child("Remove")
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

    fn render_plugin_status(&self, status: &crate::plugins::PluginStatus, cx: &App) -> Div {
        let colour = match status {
            crate::plugins::PluginStatus::Off => cx.theme().muted_foreground,
            crate::plugins::PluginStatus::Running(_) => cx.theme().primary,
            crate::plugins::PluginStatus::Waiting(_) => cx.theme().muted_foreground,
            crate::plugins::PluginStatus::Error(_) => cx.theme().danger,
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded_full().bg(colour))
            .child(div().text_xs().text_color(colour).child(status.label().to_string()))
    }

    fn render_plugin_banner(&self, id: &str, icon: &str, name: &str, cx: &App) -> Div {
        let bg = cx.theme().background;
        let card = cx.theme().sidebar;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;

        let inner = match id {
            crate::plugins::PLUGIN_ID_OBS => h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(card)
                .border_1()
                .border_color(Hsla { a: 0.45, ..accent })
                .child(plugin_mark(icon, cx))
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
            crate::plugins::PLUGIN_ID_DISCORD => h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(card)
                .border_1()
                .border_color(Hsla { a: 0.35, ..border })
                .child(plugin_mark(icon, cx))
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
            _ => h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(card)
                .border_1()
                .border_color(Hsla { a: 0.35, ..border })
                .child(plugin_mark(icon, cx))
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
                                .child(name.to_string()),
                        )
                        .child(div().text_xs().text_color(muted).child("OpenMouse Plugin")),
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
        let danger = cx.theme().danger;
        let style = crate::theme::active_style();
        let surface = style.card_surface(cx);
        let card_radius = style.radius_lg();
        let card_bw = px(style.border_width());
        let card_border = style.border_color(border, 0.55);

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
                            .id("new-plugin-template")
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
                            .child("Create plugin")
                            .on_click(cx.listener(|this, _, _, cx| {
                                match crate::marketplace::create_starter_plugin() {
                                    Ok(dir) => {
                                        match this.plugins.register_community_dir(&dir) {
                                            Ok(m) => {
                                                this.show_toast(
                                                    format!("Created starter plugin “{}”", m.name),
                                                    false,
                                                    cx,
                                                );
                                            }
                                            Err(err) => this.show_toast(err, true, cx),
                                        }
                                        cx.notify();
                                    }
                                    Err(err) => this.show_toast(err, true, cx),
                                }
                            })),
                    )
                    .child(
                        Button::new("open-plugins-folder")
                            .compact()
                            .icon(IconName::FolderOpen)
                            .label("Plugins folder")
                            .on_click(cx.listener(|_, _, _, _| {
                                crate::marketplace::open_plugins_folder();
                            })),
                    )
                    .child(
                        Button::new("refresh-plugins-marketplace")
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
                                    Button::new("discord-sign-out-plugins")
                                        .compact()
                                        .ghost()
                                        .label("Sign out")
                                        .on_click(cx.listener(|this, _, _, cx| this.sign_out_discord(cx))),
                                ),
                        )
                    }),
            );

        // Installed plugins (official always-installed built-ins + installed community plugins).
        let mut installed_grid = h_flex().flex_wrap().gap_4().items_stretch();
        for plugin in self.plugins.list() {
            let m = plugin.manifest();
            let id = m.id.clone();
            let name = m.name.clone();
            let status = plugin.status();
            let active = status.is_running();
            let is_enabled = self.settings.is_plugin_enabled(&id);
            let is_builtin = m.builtin;
            let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
            let js_dir = plugin
                .as_any()
                .downcast_ref::<crate::plugins::js_runtime::JsPlugin>()
                .map(|j| j.dir().clone());
            let open_id = id.clone();
            let open_id_btn = id.clone();
            let toggle_id = id.clone();
            let remove_id = id.clone();
            let remove_name = name.clone();
            let upload_id = id.clone();
            let upload_name = name.clone();

            let meta_line = if is_builtin {
                format!("by {} · Official", m.author)
            } else {
                format!("by {} · v{}", m.author, m.version)
            };

            installed_grid = installed_grid.child(
                div()
                    .id(SharedString::from(format!("plugin-tile-{id}")))
                    .w(px(card_w))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(style.card_gap())
                    .p(style.card_padding())
                    .rounded(card_radius)
                    .border(card_bw)
                    .border_color(if active { accent } else { card_border })
                    .bg(surface)
                    .hover(move |tile| tile.border_color(accent))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(self.render_plugin_banner(&id, &m.icon, &name, cx))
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
                                                            .child(name.clone()),
                                                    )
                                                    .when(m.verified, |r| {
                                                        r.child(
                                                            Icon::new(IconName::BadgeCheck)
                                                                .size(px(14.))
                                                                .text_color(accent),
                                                        )
                                                    }),
                                            )
                                            .child(self.render_plugin_status(&status, cx)),
                                    )
                                    .child(div().text_xs().text_color(muted).child(meta_line))
                                    .when(!m.description.is_empty(), |d| {
                                        d.child(div().text_xs().text_color(muted).child(m.description.clone()))
                                    })
                                    .when(!m.permissions.is_empty(), |col| {
                                        col.child(h_flex().gap_1().flex_wrap().pt_1().children(
                                            m.permissions
                                                .iter()
                                                .map(|p| Tag::secondary().small().child(p.label())),
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new(SharedString::from(format!("configure-plugin-{id}")))
                                    .flex_1()
                                    .compact()
                                    .when(active, |b| b.primary())
                                    .label("Configure")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.plugin_open = Some(open_id_btn.clone());
                                        cx.notify();
                                    })),
                            )
                            .when(is_builtin, |row| {
                                row.child(
                                    Button::new(SharedString::from(format!("toggle-plugin-{id}")))
                                        .compact()
                                        .label(if is_enabled { "Disable" } else { "Enable" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_plugin_enabled(&toggle_id, !is_enabled, cx);
                                        })),
                                )
                            })
                            .when_some(js_dir, |row, dir| {
                                row.child(
                                    Button::new(SharedString::from(format!("upload-plugin-{id}")))
                                        .compact()
                                        .disabled(is_busy)
                                        .label(if is_busy { "Uploading…" } else { "Upload" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.upload_local_plugin(
                                                upload_id.clone(),
                                                upload_name.clone(),
                                                dir.clone(),
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("remove-plugin-{id}")))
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
                                        .child("Remove")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.uninstall_plugin(&remove_id, &remove_name, cx);
                                        })),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.plugin_open = Some(open_id.clone());
                        cx.notify();
                    })),
            );
        }

        let mut col = div()
            .flex()
            .flex_col()
            .gap_6()
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Installed plugins"))
                    .child(installed_grid),
            );

        // Remote community plugins from the Marketplace catalog that aren't installed yet.
        let available_catalog: Vec<&crate::marketplace::MarketplacePlugin> = self
            .marketplace_catalog
            .plugins
            .iter()
            .filter(|entry| !entry.builtin && !self.plugins.is_installed(&entry.id))
            .collect();

        if !available_catalog.is_empty() {
            let mut catalog_grid = h_flex().flex_wrap().gap_4().items_stretch();
            for entry in available_catalog {
                let id = entry.id.clone();
                let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
                let install_entry = (*entry).clone();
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
                        .border_color(card_border)
                        .bg(surface)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(self.render_plugin_banner(&id, &entry.icon, &entry.name, cx))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .gap_1p5()
                                                .items_center()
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
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(format!("by {} · v{}", entry.author, entry.version)),
                                        )
                                        .when(!entry.description.is_empty(), |d| {
                                            d.child(div().text_xs().text_color(muted).child(entry.description.clone()))
                                        })
                                        .when(!entry.permissions.is_empty(), |c| {
                                            c.child(h_flex().gap_1().flex_wrap().pt_1().children(
                                                entry
                                                    .permissions
                                                    .iter()
                                                    .map(|p| Tag::secondary().small().child(p.label())),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("install-plugin-{id}")))
                                .w_full()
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
                                    this.install_catalog_plugin(install_entry.clone(), cx);
                                })),
                        ),
                );
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Community Marketplace"))
                    .child(catalog_grid),
            );
        }

        col.child(
            div()
                .text_xs()
                .text_color(muted)
                .child("Drop any community plugin folder (plugin.json + main.js) into the plugins folder and click Refresh to load it immediately."),
        )
    }

    fn render_plugin_detail(&self, plugin_id: &str, cx: &mut Context<Self>) -> Div {
        let Some(plugin) = self.plugins.get(plugin_id) else {
            return div().child(
                Button::new("plugin-back-missing")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label("Marketplace")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.plugin_open = None;
                        cx.notify();
                    })),
            );
        };

        let manifest = plugin.manifest().clone();
        let status = plugin.status();
        let last_error = plugin.last_error();
        let detail_note = plugin.detail_note();
        let config = self.settings.plugin_config(plugin_id);
        let homepage = manifest
            .homepage
            .clone()
            .unwrap_or_else(|| SITE_URL.to_string());
        let homepage_label = homepage
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();

        let top = h_flex()
            .justify_between()
            .child(
                Button::new("plugin-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label("Marketplace")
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
                    .label(homepage_label)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&homepage))),
            );

        let enable_desc = match plugin_id {
            crate::plugins::PLUGIN_ID_OBS => "Serves an overlay page to OBS from this computer only (127.0.0.1).",
            crate::plugins::PLUGIN_ID_DISCORD => "Needs Discord running. Stays on, and connects the next time Discord starts.",
            _ => "Run this plugin in the background and react to device and game changes.",
        };
        let enable_icon = match plugin_id {
            crate::plugins::PLUGIN_ID_OBS => IconName::MonitorPlay,
            crate::plugins::PLUGIN_ID_DISCORD => IconName::MessageCircle,
            _ => plugin_icon(&manifest.icon),
        };
        let toggle_plugin_id = manifest.id.clone();

        let mut card = settings_card(cx)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(plugin_mark(&manifest.icon, cx))
                    .child(heading(manifest.name.clone(), manifest.description.clone(), cx))
                    .when(manifest.verified, |r| r.child(verified(cx))),
            )
            .child(settings_divider(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        super::settings_page::settings_row(enable_icon, "Enable", enable_desc, cx).child(
                            Switch::new(SharedString::from(format!("plugin-enable-{}", manifest.id)))
                                .checked(config.enabled)
                                .on_change(cx.listener(move |this, enabled: &bool, _, cx| {
                                    this.set_plugin_enabled(&toggle_plugin_id, *enabled, cx);
                                })),
                        ),
                    )
                    .children(last_error.map(|error| {
                        div()
                            .pl(px(ROW_INDENT))
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(error)
                    })),
            );

        let show_body = match plugin_id {
            crate::plugins::PLUGIN_ID_OBS => self.plugins.obs().is_some_and(|o| o.is_running()),
            _ => config.enabled,
        };

        if show_body {
            // 1. Plugin-specific top section (OBS Browser Source setup sits right under theme).
            let mut rendered_obs_setup = false;

            // 2. Declarative settings schema (works for built-in and community plugins alike!).
            if !manifest.settings.is_empty() {
                card = card.child(settings_divider(cx));
                let fg = cx.theme().foreground;
                let muted = cx.theme().muted_foreground;
                for setting in &manifest.settings {
                    match setting {
                        crate::plugins::PluginSettingDef::Select {
                            key,
                            title,
                            description,
                            options,
                            default,
                        } => {
                            let current = config.get_str(key, default).to_string();
                            let mut bar = segmented(cx);
                            for opt in options {
                                let pid = manifest.id.clone();
                                let skey = key.clone();
                                let opt_id = opt.id.clone();
                                bar = bar.child(self.chip(
                                    format!("plugin-opt-{}-{}-{}", manifest.id, key, opt.id),
                                    opt.label.clone(),
                                    current == opt.id,
                                    cx,
                                    move |this, cx| {
                                        this.set_plugin_setting(
                                            &pid,
                                            &skey,
                                            serde_json::Value::String(opt_id.clone()),
                                            cx,
                                        );
                                    },
                                ));
                            }
                            card = card
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(title.clone()))
                                .child(h_flex().child(bar))
                                .when(!description.is_empty(), |c| {
                                    c.child(div().text_xs().text_color(muted).child(description.clone()))
                                });

                            if plugin_id == crate::plugins::PLUGIN_ID_OBS && !rendered_obs_setup {
                                rendered_obs_setup = true;
                                card = self.append_obs_setup(card, &config, cx);
                            }
                            card = card.child(settings_divider(cx));
                        }
                        crate::plugins::PluginSettingDef::Toggle {
                            key,
                            title,
                            description,
                            default,
                            icon,
                        } => {
                            let checked = config.get_bool(key, *default);
                            let pid = manifest.id.clone();
                            let skey = key.clone();
                            let row_icon = plugin_icon(icon.as_deref().unwrap_or("plug"));
                            card = card.child(
                                super::settings_page::settings_row(row_icon, title.clone(), description.clone(), cx)
                                    .child(
                                        Switch::new(SharedString::from(format!("plugin-toggle-{}-{}", manifest.id, key)))
                                            .checked(checked)
                                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                                this.set_plugin_setting(
                                                    &pid,
                                                    &skey,
                                                    serde_json::Value::Bool(*on),
                                                    cx,
                                                );
                                            })),
                                    ),
                            );
                        }
                        crate::plugins::PluginSettingDef::Text {
                            key,
                            title,
                            description,
                            default,
                        } => {
                            let val = config.get_str(key, default).to_string();
                            card = card.child(
                                super::settings_page::settings_row(IconName::Tag, title.clone(), description.clone(), cx)
                                    .child(div().text_xs().text_color(muted).child(val)),
                            );
                        }
                    }
                }
            }

            // 3. Rich live preview / readout footer per plugin.
            if plugin_id == crate::plugins::PLUGIN_ID_OBS {
                card = self.append_obs_readout(card, &config, cx);
            } else if plugin_id == crate::plugins::PLUGIN_ID_DISCORD {
                card = card
                    .child(settings_divider(cx))
                    .child(self.discord_preview(&config, cx))
                    .child(div().pl(px(ROW_INDENT)).child(self.render_plugin_status(&status, cx)));
            } else {
                card = card
                    .child(settings_divider(cx))
                    .child(div().pl(px(ROW_INDENT)).child(self.render_plugin_status(&status, cx)))
                    .when_some(detail_note, |c, note| {
                        c.child(
                            div()
                                .pl(px(ROW_INDENT))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(note),
                        )
                    });
            }
        }

        div().child(top).child(card)
    }

    fn append_obs_setup(
        &self,
        card: Div,
        config: &crate::plugins::PluginConfig,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let note = |text: &str| div().pl(px(ROW_INDENT)).text_xs().text_color(muted).child(text.to_string());
        let url = crate::obs::url();
        let (copied, opened) = (url.clone(), format!("{url}?preview=1"));
        let (width, height) = self
            .plugins
            .obs()
            .map(|o| o.recommended_dimensions(config))
            .unwrap_or((900, 270));
        let address = h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .bg(Hsla { a: 0.06, ..fg })
                    .text_sm()
                    .truncate()
                    .child(url),
            )
            .child(Button::new("obs-copy").compact().icon(IconName::Copy).label("Copy").on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    this.show_toast("Overlay address copied.", false, cx);
                },
            )))
            .child(
                Button::new("obs-open")
                    .compact()
                    .icon(IconName::ExternalLink)
                    .label("Preview")
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&opened))),
            );
        card.child(settings_divider(cx))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Add it to OBS"))
            .child(address)
            .child(note("1. In your scene, add a source: + then Browser."))
            .child(note(&format!("2. Paste the address. For this theme, set the width to {width} and the height to {height}.")))
            .child(note("For the sharpest picture, resize it here with the width and height, in the same proportion, and leave it unscaled in the scene."))
            .child(note("3. Leave “Shutdown source when not visible” off, so it stays live."))
    }

    fn append_obs_readout(
        &self,
        card: Div,
        config: &crate::plugins::PluginConfig,
        cx: &App,
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let app_snap = self.plugin_snapshot();
        let preview = crate::plugins::obs::build_obs_snapshot(config, &app_snap);
        let readout: Vec<String> = [
            preview
                .dpi
                .filter(|_| config.get_bool(crate::plugins::obs::SETTING_SHOW_DPI, true))
                .map(|d| format!("{d:.0} DPI")),
            preview
                .polling_hz
                .filter(|_| config.get_bool(crate::plugins::obs::SETTING_SHOW_POLLING, true))
                .map(|hz| format!("{hz:.0} Hz")),
            preview
                .battery
                .filter(|_| config.get_bool(crate::plugins::obs::SETTING_SHOW_BATTERY, true))
                .map(|b| format!("{b:.0}% battery")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let waiting = if crate::active_mouse::SUPPORTED {
            "Move or click a mouse to show it in OBS"
        } else {
            "No mouse connected (the overlay stays hidden)"
        };
        card.child(settings_divider(cx)).child(
            settings_card(cx)
                .child(div().text_xs().text_color(muted).child("Showing now"))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(preview.name.clone().unwrap_or_else(|| waiting.to_string())),
                )
                .children((!readout.is_empty()).then(|| div().text_sm().text_color(fg).child(readout.join(" · ")))),
        )
    }

    /// The status as Discord lays it out.
    fn discord_preview(&self, config: &crate::plugins::PluginConfig, cx: &App) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let show_game = config.get_bool(crate::plugins::discord::SETTING_SHOW_GAME, true);
        let sample = show_game && !self.games.iter().any(|g| g.running);
        let app_snap = self.plugin_snapshot();
        let (details, state) = crate::plugins::discord::compose_presence_text(
            config,
            &app_snap,
            sample.then_some(SAMPLE_GAME),
        );
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_3()
            .rounded_lg()
            .bg(Hsla { a: 0.06, ..fg })
            .child(div().text_xs().text_color(muted).child("PLAYING A GAME"))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("OpenMouse Desktop"))
            .child(div().text_sm().text_color(fg).child(details))
            .children((!state.is_empty()).then(|| div().text_sm().text_color(fg).child(state)))
            .children(sample.then(|| {
                div().pt_1().text_xs().text_color(muted).child("An example game is shown. A running game replaces it.")
            }))
    }
}
