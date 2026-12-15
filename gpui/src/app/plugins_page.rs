//! Optional integrations: a tile for each, and its own page of settings.

use super::*;
use super::settings_page::{settings_card, settings_divider, ROW_INDENT};
use super::supported_page::filter_button;
use gpui_kit::component::input::{Input, InputEvent};

const SITE_URL: &str = "https://openmouse.app";
/// Stands in for a game in the preview while none is running.
const SAMPLE_GAME: &str = "Counter-Strike 2";

/// Translate dynamic UI text (plugin descriptions, tags, status) when a
/// translation exists; otherwise show it as supplied.
fn tr(text: &str) -> String {
    crate::i18n::lookup(text).map(str::to_string).unwrap_or_else(|| text.to_string())
}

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
pub(super) enum ThemeFilter {
    All,
    Installed,
    Official,
    MyThemes,
}

fn plugin_icon(icon: &str) -> IconName {
    match icon {
        "obs" => IconName::MonitorPlay,
        "mouse" => IconName::Mouse,
        "gamepad" => IconName::Gamepad2,
        "gauge" => IconName::Gauge,
        "clock" => IconName::Clock,
        "zap" => IconName::Zap,
        "battery" => IconName::BatteryMedium,
        "tag" => IconName::Tag,
        "globe" => IconName::Globe,
        "goxlr" => IconName::AudioLines,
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
    let title: SharedString = title.into();
    let title: SharedString = crate::i18n::lookup(&title)
        .map(SharedString::from)
        .unwrap_or(title);
    let description: SharedString = description.into();
    let description: SharedString = crate::i18n::lookup(&description)
        .map(SharedString::from)
        .unwrap_or(description);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(title))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(description))
}

impl AppView {
    /// Ensures the Marketplace Themes search box exists while the Themes tab is open.
    pub(super) fn prepare_marketplace_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Plugins || self.marketplace_tab != MarketplaceTab::Themes {
            return;
        }
        if self.marketplace_search.is_none() {
            self.marketplace_search = Some(Self::new_marketplace_search(String::new(), window, cx));
            self.marketplace_search_language = crate::i18n::language();
        } else if self.marketplace_search_language != crate::i18n::language() {
            // Placeholder is baked into the cached InputState; refresh it in
            // place after a language switch, keeping the query untouched.
            self.marketplace_search_language = crate::i18n::language();
            if let Some((state, _)) = &self.marketplace_search {
                let placeholder = crate::i18n::t("Search themes or authors…");
                state.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
            }
        }
    }

    pub(super) fn rebind_marketplace_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((state, _)) = self.marketplace_search.take() {
            let query = state.read(cx).value().to_string();
            self.marketplace_search = Some(Self::new_marketplace_search(query, window, cx));
            self.marketplace_search_language = crate::i18n::language();
        }
    }

    fn new_marketplace_search(query: String, window: &mut Window, cx: &mut Context<Self>) -> (Entity<InputState>, Subscription) {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Search themes or authors…")).default_value(query));
        let changed = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        (state, changed)
    }

    pub(super) fn render_plugins(&self, view_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let sidebar = self.sidebar_width();
        let avail = (view_width - sidebar - 48.0).max(320.0);
        let cols = ((avail + 16.0) / 360.0).floor().clamp(1.0, 4.0);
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
                            .child(crate::i18n::t(
                                "Discord sign-in is required before publishing themes to prevent spam, abuse, and bot activity. We only read your Discord username and user ID to credit you as the author and let you update your own themes.",
                            )),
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
                                    .child(crate::i18n::t(if waiting {
                                        "Waiting for Discord…"
                                    } else {
                                        "Continue with Discord"
                                    }))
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

    fn install_or_update_catalog_plugin(
        &mut self,
        entry: crate::marketplace::MarketplacePlugin,
        cx: &mut Context<Self>,
    ) {
        if self.marketplace_busy_id.is_some() {
            return;
        }
        let id = entry.id.clone();
        let name = entry.name.clone();
        let version = entry.version.clone();
        let was_installed = self.plugins.is_installed(&id);
        let was_enabled = self.settings.is_plugin_enabled(&id);

        // Stop the running sidecar first so Windows releases the binary file lock before swapping.
        if was_enabled {
            let cfg = self.settings.plugin_config(&id);
            let snap = self.plugin_snapshot();
            let _ = self.plugins.set_enabled(&id, false, &cfg, &snap);
        }

        self.marketplace_busy_id = Some(id.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::marketplace::install_or_update_plugin(&entry) })
                .await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                this.marketplace_busy_id = None;
                match result {
                    Ok(dir) => match this.plugins.register_sidecar_dir(&dir) {
                        Ok(_) => {
                            if was_enabled {
                                let cfg = this.settings.plugin_config(&id);
                                let snap = this.plugin_snapshot();
                                let _ = this.plugins.set_enabled(&id, true, &cfg, &snap);
                            }
                            this.show_toast(
                                crate::i18n::tf(
                                    if was_installed {
                                        "Updated {name} v{version}"
                                    } else {
                                        "Installed {name} v{version}"
                                    },
                                    &[("name", &name), ("version", &version)],
                                ),
                                false,
                                cx,
                            );
                        }
                        Err(err) => {
                            this.show_toast(crate::i18n::tf("Couldn't load plugin: {err}", &[("err", &err)]), true, cx);
                        }
                    },
                    Err(err) => {
                        if was_enabled {
                            let cfg = this.settings.plugin_config(&id);
                            let snap = this.plugin_snapshot();
                            let _ = this.plugins.set_enabled(&id, true, &cfg, &snap);
                        }
                        this.show_toast(crate::i18n::tf("Plugin download failed: {err}", &[("err", &err)]), true, cx);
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
        self.show_toast(crate::i18n::tf("Removed plugin: {name}", &[("name", &name)]), false, cx);
        cx.notify();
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
                        this.show_toast(crate::i18n::tf("Applied theme: {name}", &[("name", &name)]), false, cx);
                    }
                    Err(err) => {
                        this.show_toast(crate::i18n::tf("Couldn't install theme: {err}", &[("err", &err)]), true, cx);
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
        self.show_toast(crate::i18n::t("Complete Discord sign-in in your browser…"), false, cx);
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
                            this.show_toast(crate::i18n::tf("Signed in as {name} - publishing theme…", &[("name", &name)]), false, cx);
                            this.upload_local_theme(pending, cx);
                        } else {
                            this.show_toast(crate::i18n::tf("Signed in as {name}", &[("name", &name)]), false, cx);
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
        self.show_toast(crate::i18n::t("Signed out of Marketplace"), false, cx);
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
                        let msg = crate::i18n::tf(
                            if status == "pending" {
                                "Submitted “{name}” for review!"
                            } else {
                                "Published “{name}” to Marketplace!"
                            },
                            &[("name", &name)],
                        );
                        this.show_toast(msg, false, cx);
                        this.refresh_marketplace(cx);
                    }
                    Err(err) => {
                        if err.contains("Sign in with Discord") {
                            this.settings.marketplace_session = None;
                            this.settings.save();
                        }
                        this.show_toast(crate::i18n::tf("Upload failed: {err}", &[("err", &err)]), true, cx);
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
                        this.show_toast(crate::i18n::tf("Couldn't preview theme: {err}", &[("err", &err)]), true, cx);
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
                    .child(div().text_sm().text_color(muted).child(crate::i18n::t(match self.marketplace_tab {
                        MarketplaceTab::Plugins => "Optional integrations and extensions. Choose one to set it up.",
                        MarketplaceTab::Themes => "Community CSS themes and your local themes folder.",
                    }))),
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
                .h(px(116.))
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
                            .tooltip(crate::i18n::t("Open local themes folder"))
                            .on_click(cx.listener(|_, _, _, _| {
                                crate::marketplace::open_themes_folder();
                            })),
                    )
                    .child(
                        Button::new("refresh-marketplace")
                            .compact()
                            .icon(IconName::RefreshCw)
                            .tooltip(crate::i18n::t(if self.marketplace_loading { "Refreshing…" } else { "Refresh themes" }))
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
                                        .label(crate::i18n::t(if self.marketplace_preview.is_some() {
                                            "Exit preview"
                                        } else {
                                            "Reset"
                                        }))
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
                            .child(crate::i18n::tf("Previewing “{name}” - not saved yet.", &[("name", &preview_name)])),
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

        // Build a single deduplicated theme list merging catalog entries with
        // installed local `.css` files by id so no theme renders twice.
        struct ThemeCard {
            id: String,
            name: String,
            author: String,
            version: String,
            description: String,
            verified: bool,
            swatches: Vec<Hsla>,
            installed: Option<crate::marketplace::InstalledTheme>,
            catalog: Option<crate::marketplace::MarketplaceTheme>,
            is_local_editable: bool,
            feature_tags: Vec<String>,
        }

        // Tags are translated here where built, except the raw font-family
        // name, so they render as-is (a font called "System" stays "System").
        let local_feature_tags = |item: &crate::marketplace::InstalledTheme| -> Vec<String> {
            let mut tags = Vec::new();
            if let Some(font) = &item.theme.typography.font_family {
                tags.push(font.clone());
            }
            if !item.theme.ascii.enabled {
                tags.push(crate::i18n::t("No ASCII").to_string());
            } else if item.theme.ascii.pattern != crate::marketplace::AsciiPattern::Clouds {
                tags.push(crate::i18n::tf("ASCII: {pattern}", &[("pattern", crate::i18n::t(item.theme.ascii.pattern.label()))]));
            }
            if item.theme.backdrop.gradient_from.is_some() || item.theme.backdrop.image.is_some() {
                tags.push(crate::i18n::t("Backdrop").to_string());
            }
            if let Some(r) = item.theme.layout.radius {
                if r <= 0.5 {
                    tags.push(crate::i18n::t("Sharp").to_string());
                }
            }
            tags.truncate(3);
            tags
        };

        let signed_in_user = self.settings.marketplace_session.as_ref().map(|s| s.username.as_str());
        let mut cards: Vec<ThemeCard> = Vec::new();
        let mut seen_ids = std::collections::HashSet::<String>::new();

        // Local-only / user-authored themes first so your own creations stay easy to find.
        for local in &self.installed_themes {
            let catalog_match = self.marketplace_catalog.themes.iter().find(|c| c.id == local.theme.id);
            let same_author_catalog = catalog_match.filter(|c| c.author == local.theme.author);
            let is_own = signed_in_user.is_some_and(|u| u == local.theme.author);
            let is_local_editable = catalog_match.is_none()
                || is_own
                || same_author_catalog.is_none();
            if !is_local_editable {
                continue;
            }
            if !seen_ids.insert(local.theme.id.clone()) {
                continue;
            }
            let swatches = local.theme.swatches.to_vec();
            let description = if !local.theme.description.is_empty() {
                local.theme.description.clone()
            } else {
                same_author_catalog.map(|c| c.description.clone()).unwrap_or_default()
            };
            cards.push(ThemeCard {
                id: local.theme.id.clone(),
                name: local.theme.name.clone(),
                author: local.theme.author.clone(),
                version: local.theme.version.clone(),
                description,
                verified: same_author_catalog.is_some_and(|c| c.verified),
                swatches,
                feature_tags: local_feature_tags(local),
                installed: Some(local.clone()),
                catalog: same_author_catalog.cloned(),
                is_local_editable: true,
            });
        }

        // Remaining Marketplace catalog entries.
        for entry in &self.marketplace_catalog.themes {
            if !seen_ids.insert(entry.id.clone()) {
                continue;
            }
            let installed = self.installed_themes.iter().find(|t| t.theme.id == entry.id).cloned();
            let swatches: Vec<Hsla> = entry
                .swatches
                .iter()
                .filter_map(|hex| crate::marketplace::parse_css_color(hex))
                .collect();
            let feature_tags = installed.as_ref().map(local_feature_tags).unwrap_or_default();
            cards.push(ThemeCard {
                id: entry.id.clone(),
                name: entry.name.clone(),
                author: entry.author.clone(),
                version: entry.version.clone(),
                description: entry.description.clone(),
                verified: entry.verified,
                swatches,
                installed,
                catalog: Some(entry.clone()),
                is_local_editable: false,
                feature_tags,
            });
        }

        let query = self
            .marketplace_search
            .as_ref()
            .map(|(state, _)| state.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let matches_query = |c: &ThemeCard| -> bool {
            if query.is_empty() {
                return true;
            }
            c.name.to_lowercase().contains(&query)
                || c.author.to_lowercase().contains(&query)
                || c.description.to_lowercase().contains(&query)
        };

        let all_count = cards.iter().filter(|c| matches_query(c)).count();
        let installed_count = cards.iter().filter(|c| matches_query(c) && c.installed.is_some()).count();
        let official_count = cards.iter().filter(|c| matches_query(c) && c.verified).count();
        let my_count = cards.iter().filter(|c| matches_query(c) && c.is_local_editable).count();

        let filter = if self.marketplace_theme_filter == ThemeFilter::MyThemes && my_count == 0 && query.is_empty() {
            ThemeFilter::All
        } else {
            self.marketplace_theme_filter
        };

        let mut filter_pills = h_flex()
            .flex_wrap()
            .gap_1p5()
            .items_center()
            .child(
                filter_button(
                    "theme-filter-all".into(),
                    crate::i18n::tf("All {n}", &[("n", &all_count.to_string())]),
                    filter == ThemeFilter::All,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.marketplace_theme_filter = ThemeFilter::All;
                    cx.notify();
                })),
            )
            .child(
                filter_button(
                    "theme-filter-installed".into(),
                    crate::i18n::tf("Installed {n}", &[("n", &installed_count.to_string())]),
                    filter == ThemeFilter::Installed,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.marketplace_theme_filter = ThemeFilter::Installed;
                    cx.notify();
                })),
            )
            .child(
                filter_button(
                    "theme-filter-official".into(),
                    crate::i18n::tf("Official {n}", &[("n", &official_count.to_string())]),
                    filter == ThemeFilter::Official,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.marketplace_theme_filter = ThemeFilter::Official;
                    cx.notify();
                })),
            );
        if my_count > 0 || filter == ThemeFilter::MyThemes {
            filter_pills = filter_pills.child(
                filter_button(
                    "theme-filter-mine".into(),
                    crate::i18n::tf("My themes {n}", &[("n", &my_count.to_string())]),
                    filter == ThemeFilter::MyThemes,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.marketplace_theme_filter = ThemeFilter::MyThemes;
                    cx.notify();
                })),
            );
        }

        let search_bar = h_flex()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .children(self.marketplace_search.as_ref().map(|(state, _)| {
                div().w(px(280.)).max_w_full().child(
                    Input::new(state)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted)),
                )
            }))
            .child(filter_pills);

        col = col.child(search_bar);

        let visible: Vec<ThemeCard> = cards
            .into_iter()
            .filter(|c| {
                matches_query(c)
                    && match filter {
                        ThemeFilter::All => true,
                        ThemeFilter::Installed => c.installed.is_some(),
                        ThemeFilter::Official => c.verified,
                        ThemeFilter::MyThemes => c.is_local_editable,
                    }
            })
            .collect();

        if visible.is_empty() {
            return col
                .child(
                    div()
                        .p_8()
                        .rounded_xl()
                        .border_1()
                        .border_color(Hsla { a: 0.35, ..border })
                        .bg(surface)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("No themes match this filter.")))
                        .child(
                            Button::new("clear-theme-filters")
                                .compact()
                                .label(crate::i18n::t("Show all themes"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.marketplace_theme_filter = ThemeFilter::All;
                                    if let Some((state, _)) = &this.marketplace_search {
                                        state.update(cx, |s, cx| s.set_value("", window, cx));
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(div().text_xs().text_color(muted).child(crate::i18n::t(
                    "Drop any custom .css theme into the themes folder and click Refresh to load it immediately.",
                )));
        }

        let mut grid = h_flex().flex_wrap().gap_4().items_stretch();
        for card in visible {
            let id = card.id.clone();
            let is_installed = card.installed.is_some();
            let is_active = self.settings.custom_theme.as_deref() == Some(id.as_str())
                && self.marketplace_preview.is_none();
            let is_previewing = self.marketplace_preview.as_ref().is_some_and(|p| p.id == id);
            let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
            let is_local_only = card.catalog.is_none();

            let apply_id = id.clone();
            let remove_id = id.clone();
            let remove_name = card.name.clone();
            let edit_item = card.installed.clone();
            let upload_item = card.installed.clone();
            let preview_entry = card.catalog.clone();
            let install_entry = card.catalog.clone();

            let remove_btn = |btn_id: String| {
                let remove_id = remove_id.clone();
                let remove_name = remove_name.clone();
                Button::new(SharedString::from(btn_id))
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
                        this.show_toast(crate::i18n::tf("Removed {name}", &[("name", &remove_name)]), false, cx);
                        cx.notify();
                    }))
            };

            let mut footer = h_flex().gap_2().items_center();
            if is_installed {
                if is_active {
                    footer = footer.child(
                        h_flex()
                            .flex_1()
                            .h(px(32.))
                            .gap_1p5()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .border_1()
                            .border_color(Hsla { a: 0.4, ..accent })
                            .bg(Hsla { a: 0.14, ..accent })
                            .child(Icon::new(IconName::Check).size(px(13.)).text_color(accent))
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Active"))),
                    );
                } else {
                    footer = footer.child(
                        Button::new(SharedString::from(format!("apply-theme-{id}")))
                            .flex_1()
                            .compact()
                            .primary()
                            .label(crate::i18n::t("Apply"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_custom_theme(Some(apply_id.clone()), window, cx);
                            })),
                    );
                }
                if card.is_local_editable {
                    if let Some(edit_item) = edit_item {
                        footer = footer.child(
                            Button::new(SharedString::from(format!("edit-theme-{id}")))
                                .compact()
                                .icon(IconName::Pencil)
                                .tooltip(crate::i18n::t("Edit in Theme Studio"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_theme_studio(Some(&edit_item), window, cx);
                                })),
                        );
                    }
                    if let Some(upload_item) = upload_item {
                        let upload_label = if is_busy {
                            "Uploading…"
                        } else if is_local_only {
                            "Upload"
                        } else {
                            "Update"
                        };
                        footer = footer.child(
                            Button::new(SharedString::from(format!("upload-theme-{id}")))
                                .compact()
                                .disabled(is_busy)
                                .label(crate::i18n::t(upload_label))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.upload_local_theme(upload_item.clone(), cx);
                                })),
                        );
                    }
                }
                footer = footer.child(remove_btn(format!("remove-theme-{id}")));
            } else if let (Some(preview_entry), Some(install_entry)) = (preview_entry, install_entry) {
                footer = footer
                    .child(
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
                            .child(crate::i18n::t(if is_previewing { "Stop preview" } else { "Preview" }))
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
                            .child(crate::i18n::t(if is_busy { "Installing…" } else { "Install" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.install_and_apply_theme(install_entry.clone(), cx);
                            })),
                    );
            }

            grid = grid.child(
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
                            .child(theme_preview_banner(&card.swatches))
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
                                                            .child(card.name.clone()),
                                                    )
                                                    .when(card.verified, |r| {
                                                        r.child(
                                                            Icon::new(IconName::BadgeCheck)
                                                                .size(px(14.))
                                                                .text_color(accent),
                                                        )
                                                    }),
                                            )
                                            .when(is_local_only, |r| r.child(Tag::secondary().small().child(crate::i18n::t("Local"))))
                                            .when(!is_local_only && !is_active && is_installed, |r| {
                                                r.child(Tag::secondary().small().child(crate::i18n::t("Installed")))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(crate::i18n::tf("by {author} · v{version}", &[("author", &card.author), ("version", &card.version)])),
                                    )
                                    .when(!card.description.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .max_h(px(34.))
                                                .overflow_hidden()
                                                .child(card.description.clone()),
                                        )
                                    })
                                    .when(!card.feature_tags.is_empty(), |d| {
                                        d.child(
                                            h_flex()
                                                .gap_1()
                                                .flex_wrap()
                                                .children(card.feature_tags.into_iter().map(|tag| Tag::secondary().small().child(tag))),
                                        )
                                    }),
                            ),
                    )
                    .child(footer),
            );
        }

        col.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(grid)
                .child(div().text_xs().text_color(muted).child(crate::i18n::t(
                    "Drop any custom .css theme into the themes folder and click Refresh to load it immediately.",
                ))),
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
            .child(div().text_xs().text_color(colour).child(tr(status.label())))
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
            crate::plugins::PLUGIN_ID_GOXLR => h_flex()
                .gap_4()
                .items_end()
                .children([false, true].map(|mini| {
                    let height = if mini { 72. } else { 88. };
                    match super::goxlr::model_picture(mini) {
                        Some(picture) => img(picture),
                        None => img(super::goxlr::art(mini)),
                    }
                    .h(px(height))
                    .w(px(if mini { 72. } else { 140. }))
                    .object_fit(ObjectFit::Contain)
                })),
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
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("OpenMouse Plugin"))),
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
        let style = crate::theme::active_style();
        let surface = style.card_surface(cx);
        let card_radius = style.radius_lg();
        let card_bw = px(style.border_width());
        let card_border = style.border_color(border, 0.55);

        let toolbar = h_flex()
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(crate::i18n::t("Installed plugins")),
            )
            .child(
                Button::new("refresh-plugins-catalog")
                    .compact()
                    .icon(IconName::RefreshCw)
                    .label(crate::i18n::t(if self.marketplace_loading { "Checking…" } else { "Check for updates" }))
                    .disabled(self.marketplace_loading)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_marketplace(cx))),
            );

        let mut grid = h_flex().flex_wrap().gap_4().items_stretch();
        for plugin in self.plugins.list() {
            let m = plugin.manifest();
            let id = m.id.clone();
            let name = m.name.clone();
            let status = plugin.status();
            let active = status.is_running();
            let is_enabled = self.settings.is_plugin_enabled(&id);
            let is_builtin = m.builtin;
            let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
            let open_id = id.clone();
            let open_id_btn = id.clone();
            let toggle_id = id.clone();
            let remove_id = id.clone();
            let remove_name = name.clone();

            // Check if a newer release-free update is available in the remote catalog.
            let update_entry = if is_builtin {
                None
            } else {
                self.marketplace_catalog
                    .plugins
                    .iter()
                    .find(|c| {
                        c.id == id
                            && c.current_platform_binary().is_some()
                            && crate::update_check::is_newer(&m.version, &c.version)
                    })
                    .cloned()
            };

            let meta_line = if is_builtin {
                crate::i18n::tf("by {author} · Official", &[("author", &m.author)])
            } else {
                crate::i18n::tf("by {author} · v{version}", &[("author", &m.author), ("version", &m.version)])
            };

            grid = grid.child(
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
                                        d.child(div().text_xs().text_color(muted).child(tr(&m.description)))
                                    })
                                    .when(!m.permissions.is_empty(), |col| {
                                        col.child(h_flex().gap_1().flex_wrap().pt_1().children(
                                            m.permissions
                                                .iter()
                                                .map(|p| Tag::secondary().small().child(crate::i18n::t(p.label()))),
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
                                    .label(crate::i18n::t("Configure"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.plugin_open = Some(open_id_btn.clone());
                                        cx.notify();
                                    })),
                            )
                            .when_some(update_entry, |row, entry| {
                                let label = if is_busy {
                                    crate::i18n::t("Updating…").to_string()
                                } else {
                                    crate::i18n::tf("Update v{version}", &[("version", &entry.version)])
                                };
                                row.child(
                                    Button::new(SharedString::from(format!("update-plugin-{id}")))
                                        .compact()
                                        .primary()
                                        .disabled(is_busy)
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.install_or_update_catalog_plugin(entry.clone(), cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new(SharedString::from(format!("toggle-plugin-{id}")))
                                    .compact()
                                    .disabled(is_busy)
                                    .label(crate::i18n::t(if is_enabled { "Disable" } else { "Enable" }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_plugin_enabled(&toggle_id, !is_enabled, cx);
                                    })),
                            )
                            .when(!is_builtin, |row| {
                                row.child(
                                    Button::new(SharedString::from(format!("remove-plugin-{id}")))
                                        .compact()
                                        .disabled(is_busy)
                                        .label(crate::i18n::t("Remove"))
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

        let mut col = div().flex().flex_col().gap_6().child(
            div().flex().flex_col().gap_3().child(toolbar).child(grid),
        );

        let available_catalog: Vec<&crate::marketplace::MarketplacePlugin> = self
            .marketplace_catalog
            .plugins
            .iter()
            .filter(|entry| !self.plugins.is_installed(&entry.id))
            .collect();

        if !available_catalog.is_empty() {
            let mut catalog_grid = h_flex().flex_wrap().gap_4().items_stretch();
            for entry in available_catalog {
                let id = entry.id.clone();
                let is_busy = self.marketplace_busy_id.as_deref() == Some(id.as_str());
                let supported_here = entry.current_platform_binary().is_some();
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
                                                .child(crate::i18n::tf("by {author} · v{version}", &[("author", &entry.author), ("version", &entry.version)])),
                                        )
                                        .when(!entry.description.is_empty(), |d| {
                                            d.child(div().text_xs().text_color(muted).child(tr(&entry.description)))
                                        })
                                        .when(!entry.permissions.is_empty(), |c| {
                                            c.child(h_flex().gap_1().flex_wrap().pt_1().children(
                                                entry
                                                    .permissions
                                                    .iter()
                                                    .map(|p| Tag::secondary().small().child(crate::i18n::t(p.label()))),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("install-plugin-{id}")))
                                .w_full()
                                .compact()
                                .when(supported_here, |b| b.primary())
                                .disabled(is_busy || !supported_here)
                                .label(crate::i18n::t(if is_busy {
                                    "Downloading…"
                                } else if !supported_here {
                                    "Unavailable on this OS"
                                } else {
                                    "Install"
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.install_or_update_catalog_plugin(install_entry.clone(), cx);
                                })),
                        ),
                );
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Available on Marketplace")))
                    .child(catalog_grid),
            );
        }

        col
    }

    fn render_plugin_detail(&self, plugin_id: &str, cx: &mut Context<Self>) -> Div {
        let Some(plugin) = self.plugins.get(plugin_id) else {
            return div().child(
                Button::new("plugin-back-missing")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label(crate::i18n::t("Marketplace"))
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
                    .label(homepage_label)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&homepage))),
            );

        let enable_desc = match plugin_id {
            crate::plugins::PLUGIN_ID_OBS => "Serves an overlay page to OBS from this computer only (127.0.0.1).",
            crate::plugins::PLUGIN_ID_DISCORD => "Needs Discord running. Stays on, and connects the next time Discord starts.",
            crate::plugins::PLUGIN_ID_GOXLR => "OpenMouse drives the GoXLR itself, so GoXLR Utility and the GoXLR App must be closed. Windows needs TC-Helicon's driver. A connected GoXLR then shows on the Overview like your other devices.",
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
                            .child(tr(&error))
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
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(tr(&title)))
                                .child(h_flex().child(bar))
                                .when(!description.is_empty(), |c| {
                                    c.child(div().text_xs().text_color(muted).child(tr(&description)))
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
            } else if plugin_id == crate::plugins::PLUGIN_ID_GOXLR {
                let first = super::goxlr::connected().into_iter().next().map(|(serial, ..)| serial);
                card = card.child(settings_divider(cx)).child(
                    h_flex()
                        .pl(px(ROW_INDENT))
                        .gap_3()
                        .items_center()
                        .child(self.render_plugin_status(&status, cx))
                        .when_some(first, |row, serial| {
                            row.child(Button::new("goxlr-open").compact().primary().label(crate::i18n::t("Open GoXLR")).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.goxlr_device = Some(serial.clone());
                                    this.close_goxlr_panel(window, cx);
                                    this.devices.open = None;
                                    this.set_page(Page::Overview, cx);
                                },
                            )))
                        })
                        .when(openmouse_goxlr::driver_missing(), |row| {
                            row.child(
                                Button::new("goxlr-get-driver")
                                    .compact()
                                    .label(crate::i18n::t("Get the driver"))
                                    .on_click(|_, _, cx| cx.open_url(super::goxlr::DRIVER_URL)),
                            )
                        }),
                );
            } else {
                let plugin_devs = self
                    .plugins
                    .get(plugin_id)
                    .map(|p| p.devices())
                    .unwrap_or_default();
                let custom_ui = self.plugins.get(plugin_id).and_then(|p| p.ui_page(None));
                let meters = self
                    .plugins
                    .get(plugin_id)
                    .map(|p| p.meters())
                    .unwrap_or_default();
                card = card
                    .child(settings_divider(cx))
                    .child(div().pl(px(ROW_INDENT)).child(self.render_plugin_status(&status, cx)))
                    .when_some(detail_note, |c, note| {
                        c.child(
                            div()
                                .pl(px(ROW_INDENT))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(&note)),
                        )
                    })
                    .when(!plugin_devs.is_empty(), |mut c| {
                        let mut row = h_flex().pl(px(ROW_INDENT)).gap_2().flex_wrap();
                        for dev in plugin_devs {
                            let pid = plugin_id.to_string();
                            let did = dev.id.clone();
                            row = row.child(
                                Button::new(SharedString::from(format!("open-cfg-dev-{plugin_id}-{}", dev.id)))
                                    .compact()
                                    .primary()
                                    .label(crate::i18n::tf("Open {name}", &[("name", &dev.name)]))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_plugin_device(pid.clone(), did.clone(), cx);
                                    })),
                            );
                        }
                        c = c.child(row);
                        c
                    });
                if let Some(ui_page) = custom_ui {
                    card = card.child(settings_divider(cx)).child(
                        self.render_declarative_ui_page(plugin_id, None, &ui_page, &meters, cx),
                    );
                }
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
        let note = |text: &str| div().pl(px(ROW_INDENT)).text_xs().text_color(muted).child(tr(text));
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
            .child(Button::new("obs-copy").compact().icon(IconName::Copy).label(crate::i18n::t("Copy")).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    this.show_toast(crate::i18n::t("Overlay address copied."), false, cx);
                },
            )))
            .child(
                Button::new("obs-open")
                    .compact()
                    .icon(IconName::ExternalLink)
                    .label(crate::i18n::t("Preview"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&opened))),
            );
        card.child(settings_divider(cx))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Add it to OBS")))
            .child(address)
            .child(note("1. In your scene, add a source: + then Browser."))
            .child(note(&crate::i18n::tf("2. Paste the address. For this theme, set the width to {width} and the height to {height}.", &[("width", &width.to_string()), ("height", &height.to_string())])))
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
                .map(|b| crate::i18n::tf("{percent}% battery", &[("percent", &format!("{b:.0}"))])),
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
                .child(div().text_xs().text_color(muted).child(crate::i18n::t("Showing now")))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(preview.name.clone().unwrap_or_else(|| crate::i18n::t(waiting).to_string())),
                )
                .children((!readout.is_empty()).then(|| div().text_sm().text_color(fg).child(readout.join(" · ")))),
        )
    }

    /// The status as Discord lays it out.
    fn discord_preview(&self, config: &crate::plugins::PluginConfig, cx: &App) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let show_game = config.get_bool(crate::plugins::discord::SETTING_SHOW_GAME, true);
        let show_timestamp = config.get_bool(crate::plugins::discord::SETTING_SHOW_TIMESTAMP, true);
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
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("PLAYING A GAME")))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("OpenMouse Desktop"))
            .child(div().text_sm().text_color(fg).child(details))
            .children((!state.is_empty()).then(|| div().text_sm().text_color(fg).child(state)))
            .children(show_timestamp.then(|| div().text_xs().text_color(muted).child(crate::i18n::tf("{time} elapsed", &[("time", "00:12")]))))
            .children(sample.then(|| {
                div().pt_1().text_xs().text_color(muted).child(crate::i18n::t("An example game is shown. A running game replaces it."))
            }))
    }
}
