//! The Games page.

use super::*;

const CARD_W: f32 = 148.;
const ART_H: f32 = 200.;
/// The name strip under a card's art.
const FOOTER_H: f32 = 32.;

/// A small label readable over any cover art.
fn badge(text: &'static str, accent: Hsla, cx: &App) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(Hsla { a: 0.6, ..accent })
        .bg(Hsla { a: 0.92, ..cx.theme().sidebar })
        .text_xs()
        .text_color(cx.theme().foreground)
        .child(crate::i18n::t(text))
}

impl AppView {
    /// Re-read the launcher manifests right now. The scan is blocking, so it
    /// runs on the background executor; back on the UI thread installed flags
    /// and newly discovered Steam/Epic games are reconciled, leaving running
    /// games, profiles and the periodic watchers untouched. One scan at a time,
    /// like device rescan.
    pub(super) fn rescan_games(&mut self, cx: &mut Context<Self>) {
        if self.games_scanning {
            return;
        }
        crate::logging::log("[games] manual rescan requested");
        self.games_scanning = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let scan = cx
                .background_executor()
                .spawn(async move { crate::game_watcher::scan_installed() })
                .await;
            let _ = view.update(cx, |this, cx| {
                this.games_scanning = false;
                let message = match this.apply_install_scan(scan, true, cx) {
                    None => crate::i18n::t("Games rescanned — already up to date").to_string(),
                    Some(0) => crate::i18n::t("Games rescanned — no changes found").to_string(),
                    Some(changed) => crate::i18n::tf(
                        if changed == 1 {
                            "Games rescanned — {n} game updated"
                        } else {
                            "Games rescanned — {n} games updated"
                        },
                        &[("n", &changed.to_string())],
                    ),
                };
                this.show_toast(message, false, cx);
            });
        })
        .detach();
    }

    /// Games page: a header with live counts, then the installed/running
    /// games and the rest of the catalog as grids of poster cards. Cached art
    /// falls back to a name-initial tile until prefetch completes.
    pub(super) fn render_games(&self, cx: &mut Context<Self>) -> AnyElement {
        let (installed, rest): (Vec<&Game>, Vec<&Game>) =
            self.games.iter().partition(|g| g.installed || g.running);
        let running = self.games.iter().filter(|g| g.running).count();
        let profiles = self.games.iter().filter(|g| self.profiles.has_any(&g.id)).count();
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let subtitle = {
            let mut parts = vec![crate::i18n::tf(
                "{n} installed",
                &[("n", &installed.len().to_string())],
            )];
            if running > 0 {
                parts.push(crate::i18n::tf(
                    "{n} running",
                    &[("n", &running.to_string())],
                ));
            }
            parts.push(crate::i18n::tf(
                "{n} with a profile",
                &[("n", &profiles.to_string())],
            ));
            parts.join(" · ")
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .px_6()
            .py_5()
            .gap_6()
            .overflow_y_scrollbar()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Games")))
                            .child(div().text_sm().text_color(muted).child(subtitle)),
                    )
                    .child(
                        Button::new("rescan-games")
                            .compact()
                            .icon(IconName::RefreshCw)
                            .label(crate::i18n::t(if self.games_scanning {
                                "Scanning…"
                            } else {
                                "Rescan"
                            }))
                            .loading(self.games_scanning)
                            .disabled(self.games_scanning)
                            .tooltip(crate::i18n::t("Look for newly installed games again"))
                            .on_click(cx.listener(|this, _, _, cx| this.rescan_games(cx))),
                    ),
            )
            .child(self.render_game_section(cx, "Installed & running", "Pick a game or app to give it its own mouse profile.", &installed, false))
            .child(self.render_game_section(cx, "More games", "Not found on this PC. Profiles you set up still apply once they are installed.", &rest, true))
            .into_any_element()
    }

    pub(super) fn render_game_section(
        &self,
        cx: &mut Context<Self>,
        title: &str,
        blurb: &str,
        games: &[&Game],
        muted: bool,
    ) -> AnyElement {
        // The first section stays when empty: it holds the "add" tile.
        if games.is_empty() && muted {
            return div().into_any_element();
        }
        let fg = cx.theme().foreground;
        let subtle = cx.theme().muted_foreground;
        let border = cx.theme().border;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap_2()
                            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::lookup(title).unwrap_or(title).to_string()))
                            .child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(Hsla { a: 0.08, ..fg })
                                    .text_color(subtle)
                                    .child(games.len().to_string()),
                            ),
                    )
                    .child(div().text_sm().text_color(subtle).child(crate::i18n::lookup(blurb).unwrap_or(blurb).to_string())),
            )
            .child(div().h(px(1.)).w_full().bg(Hsla { a: 0.7, ..border }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_4()
                    .children(games.iter().map(|game| self.render_game_card(cx, game, muted)))
                    .children((!muted).then(|| self.render_add_card(cx))),
            )
            .into_any_element()
    }

    /// The tile after the last installed game that adds one of your own.
    fn render_add_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let accent = cx.theme().primary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        div()
            .id("add-custom-game")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.open_app_picker(cx)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .w(px(CARD_W))
            .h(px(ART_H + FOOTER_H))
            .flex_shrink_0()
            .rounded_xl()
            .border_1()
            .border_dashed()
            .border_color(cx.theme().border)
            .bg(Hsla { a: 0.03, ..fg })
            .hover(move |card| card.bg(Hsla { a: 0.08, ..fg }).border_color(Hsla { a: 0.55, ..accent }))
            .child(
                div()
                    .size(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(Hsla { a: 0.14, ..accent })
                    .child(Icon::new(IconName::Plus).size(px(20.)).text_color(accent)),
            )
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Add game or app")))
            .into_any_element()
    }

    /// One poster card: art on top, then the name and status badges. A running
    /// game gets an accent outline; games not installed are dimmed.
    pub(super) fn render_game_card(&self, cx: &mut Context<Self>, game: &Game, muted: bool) -> AnyElement {
        let fg = cx.theme().foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let art_radius = (cx.theme().font_size * 0.75 - px(1.)).max(px(0.));
        // Cached file art when prefetched, else the name-initial tile.
        // Remote `img(url)` is not used: desktop GPUI ships no HTTP client
        // (`with_http_client` is web-backend-only), so URLs would stay blank.
        // `card_art_path` prefers the 400 px copy prefetch caches: GPUI never
        // evicts decoded images, so full-size covers cost ~58 MB for the page.
        // A custom entry shows its program's icon instead of cover art.
        let icon = game
            .custom
            .then(|| crate::games::custom::icon_path(&game.id))
            .flatten()
            .filter(|path| path.is_file());
        let art = match crate::games::card_art_path(game) {
            _ if icon.is_some() => div()
                .w_full()
                .h(px(ART_H))
                .flex()
                .items_center()
                .justify_center()
                .rounded_t(art_radius)
                .bg(Hsla { a: 0.10, ..accent })
                .children(icon.map(|path| img(path).size(px(72.))))
                .into_any_element(),
            Some(path) => div()
                .w_full()
                .h(px(ART_H))
                .overflow_hidden()
                .child(
                    // PathBuf (not String): String routes to the embedded
                    // asset bundle and misses; PathBuf reads the file.
                    img(path).w_full().h_full().rounded_t(art_radius).object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(ART_H))
                .flex()
                .items_center()
                .justify_center()
                .rounded_t(art_radius)
                .bg(Hsla { a: 0.10, ..accent })
                .text_size(px(40.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Hsla { a: 0.7, ..accent })
                .child(game.mark().to_string())
                .into_any_element(),
        };
        let game_id = game.id.clone();
        let has_profile = self.profiles.has_any(&game.id);
        div()
            .id(SharedString::from(format!("game-{}", game.id)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.profile_editor = Some(game_id.clone());
                this.profile_device = None;
                cx.notify();
            }))
            .flex()
            .flex_col()
            .w(px(CARD_W))
            .flex_shrink_0()
            .rounded_xl()
            .overflow_hidden()
            .border_1()
            .border_color(if game.running { Hsla { a: 0.8, ..accent } } else { Hsla { a: 0.7, ..border } })
            .bg(Hsla { a: 0.04, ..fg })
            .hover(move |card| card.bg(Hsla { a: 0.08, ..fg }).border_color(Hsla { a: 0.55, ..accent }))
            .opacity(if muted && !game.running { 0.6 } else { 1.0 })
            // State sits on the art, so every card is the same simple shape.
            .child(
                div().relative().child(art).child(
                    h_flex()
                        .absolute()
                        .top(px(6.))
                        .left(px(6.))
                        .gap_1()
                        .when(game.running, |row| row.child(badge("Running", accent, cx)))
                        .when(has_profile, |row| row.child(badge("Profile", accent, cx))),
                ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .truncate()
                    .child(game.name.clone()),
            )
            .into_any_element()
    }
}
