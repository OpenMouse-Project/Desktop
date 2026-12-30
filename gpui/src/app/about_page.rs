//! About, Sponsors and Credits page.

use super::*;

static APP_LOGO: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("../../assets/logo.png");
    std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
});

static HYPERTUNE_LOGO: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("../../assets/sponsors/hypertune-logo.svg");
    std::sync::Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
});

static HONE_LOGO: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("../../assets/sponsors/hone-logo.svg");
    std::sync::Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
});

static EXM_LOGO: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("../../assets/sponsors/exm-logo.svg");
    std::sync::Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
});

/// Bundled sponsor logo + display dimensions (matching openmouse-landing-page proportions).
fn sponsor_logo(key: &str) -> Option<(std::sync::Arc<Image>, f32, f32)> {
    match key {
        "hypertune" => Some((HYPERTUNE_LOGO.clone(), 196.0, 20.0)),
        "hone" => Some((HONE_LOGO.clone(), 110.0, 42.0)),
        "exm" => Some((EXM_LOGO.clone(), 120.0, 29.0)),
        _ => None,
    }
}

fn section_header(icon: IconName, title: &'static str, subtitle: &'static str, cx: &App) -> Div {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let accent = cx.theme().primary;
    h_flex()
        .gap_3()
        .items_center()
        .child(
            div()
                .size(px(34.))
                .flex_none()
                .rounded_lg()
                .bg(Hsla { a: 0.14, ..accent })
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).size(px(17.)).text_color(accent)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t(title)))
                .child(div().text_xs().text_color(muted).child(crate::i18n::t(subtitle))),
        )
}

fn link_row(
    id: String,
    title: String,
    subtitle: Option<String>,
    url: Option<String>,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    // Bundled credit notes translate; names and remote text fall back as-is.
    let title = crate::i18n::lookup(&title).map(str::to_string).unwrap_or(title);
    let subtitle = subtitle.map(|s| crate::i18n::lookup(&s).map(str::to_string).unwrap_or(s));
    let row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3()
        .py_2p5()
        .rounded_lg()
        .border_1()
        .border_color(Hsla { a: 0.45, ..border })
        .bg(Hsla { a: 0.04, ..fg })
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(title))
                .children(
                    subtitle.map(|s| div().text_xs().text_color(muted).truncate().child(s)),
                ),
        );
    match url.filter(|u| !u.is_empty()) {
        Some(target) => row
            .cursor_pointer()
            .hover(move |h| h.bg(Hsla { a: 0.08, ..fg }))
            .child(Icon::new(IconName::ExternalLink).size(px(14.)).text_color(muted))
            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&target)))
            .into_any_element(),
        None => row.into_any_element(),
    }
}

impl AppView {
    /// Refreshes `public/credits.json` once per session when the About page is opened.
    pub(super) fn refresh_credits_once(&mut self, cx: &mut Context<Self>) {
        if self.credits_refreshed {
            return;
        }
        self.credits_refreshed = true;
        cx.spawn(async move |view, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async { crate::credits::fetch_remote() })
                .await;
            if let Some(updated) = fetched {
                let _ = view.update(cx, |v: &mut Self, cx| {
                    v.credits = updated;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn render_about(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let credits = &self.credits;

        // 1. Hero card
        let mut quick_links = h_flex().flex_wrap().gap_2();
        if !credits.links.github.is_empty() {
            let url = credits.links.github.clone();
            quick_links = quick_links.child(
                Button::new("about-github")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .label("GitHub")
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        if !credits.links.website.is_empty() {
            let url = credits.links.website.clone();
            quick_links = quick_links.child(
                Button::new("about-website")
                    .ghost()
                    .small()
                    .icon(IconName::Globe)
                    .label("openmouse.app")
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        quick_links = quick_links.child(
            Button::new("about-discord")
                .ghost()
                .small()
                .icon(IconName::MessageCircle)
                .label("Discord")
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(DISCORD_INVITE_URL))),
        );

        let hero = panel(cx)
            .w_full()
            .p_5()
            .gap_4()
            .child(
                h_flex()
                    .gap_4()
                    .items_center()
                    .child(
                        div()
                            .size(px(52.))
                            .flex_none()
                            .rounded_xl()
                            .border_1()
                            .border_color(Hsla { a: 0.5, ..border })
                            .bg(Hsla { a: 0.06, ..fg })
                            .p_2()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(img(APP_LOGO.clone()).size_full().object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child("OpenMouse Desktop"),
                                    )
                                    .child(accent_badge(format!("v{}", crate::channel::display_version(APP_VERSION)), accent, fg))
                                    .when(crate::channel::is_nightly(), |row| {
                                        row.child(accent_badge("Nightly", nightly_tone(), fg)).children(
                                            crate::channel::short_commit()
                                                .map(|sha| div().text_xs().text_color(muted).child(format!("· {sha}"))),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(crate::i18n::t("Open-source, driverless desktop configuration for gaming mice and keyboards - no bloat, no accounts, no telemetry.")),
                            ),
                    ),
            )
            .child(quick_links);

        // 2. Sponsors section - logo tiles matching openmouse.app, plus a subtle header link.
        let sponsor_url = credits.links.sponsor.clone();
        let sponsors_header = h_flex()
            .justify_between()
            .items_center()
            .gap_3()
            .child(section_header(
                IconName::Sparkles,
                "Our sponsors",
                "OpenMouse stays free and independent thanks to the people and companies backing it.",
                cx,
            ))
            .when(!sponsor_url.is_empty(), |row| {
                row.child(
                    div()
                        .id("about-sponsor-pill")
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(Hsla { a: 0.45, ..accent })
                        .bg(Hsla { a: 0.14, ..accent })
                        .hover(move |h| h.bg(Hsla { a: 0.22, ..accent }))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .child(Icon::new(IconName::Sparkles).size(px(13.)).text_color(accent))
                        .child(crate::i18n::t("Become a sponsor"))
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&sponsor_url))),
                )
            });

        let mut sponsors_grid = div().flex().flex_row().flex_wrap().gap_3();
        for (i, sponsor) in credits.sponsors.iter().enumerate() {
            let tile_content: AnyElement = match sponsor.logo.as_deref().and_then(sponsor_logo) {
                Some((logo, w, h)) => img(logo)
                    .w(px(w))
                    .h(px(h))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(sponsor.name.clone())
                    .into_any_element(),
            };
            let tile = div()
                .id(SharedString::from(format!("sponsor-{i}")))
                .min_w(px(210.))
                .flex_1()
                .h(px(92.))
                .px_5()
                .rounded_xl()
                .border_1()
                .border_color(Hsla { a: 0.5, ..border })
                .bg(Hsla { a: 0.05, ..fg })
                .flex()
                .items_center()
                .justify_center()
                .child(tile_content);
            let tile = match sponsor.url.clone().filter(|u| !u.is_empty()) {
                Some(url) => tile
                    .cursor_pointer()
                    .hover(move |h| {
                        h.bg(Hsla { a: 0.09, ..fg })
                            .border_color(Hsla { a: 0.85, ..border })
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                    .into_any_element(),
                None => tile.into_any_element(),
            };
            sponsors_grid = sponsors_grid.child(tile);
        }

        let sponsors_card = panel(cx)
            .w_full()
            .gap_4()
            .child(sponsors_header)
            .when(!credits.sponsors.is_empty(), |card| card.child(sponsors_grid));

        // 3. Contributors & Protocol Credits
        let mut contributors_card = panel(cx).w_full().gap_3().child(section_header(
            IconName::BadgeCheck,
            "Contributors & Protocol Credits",
            "The people and open-source projects behind OpenMouse and its device protocols.",
            cx,
        ));
        if !credits.contributors.is_empty() {
            let mut chips = h_flex().w_full().flex_wrap().gap_2();
            for (i, c) in credits.contributors.iter().enumerate() {
                let chip = div()
                    .id(SharedString::from(format!("contrib-{i}")))
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..border })
                    .bg(Hsla { a: 0.04, ..fg })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(c.name.clone());
                let chip = match c.url.clone().filter(|u| !u.is_empty()) {
                    Some(url) => chip
                        .cursor_pointer()
                        .hover(move |h| h.bg(Hsla { a: 0.10, ..fg }))
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                        .into_any_element(),
                    None => chip.into_any_element(),
                };
                chips = chips.child(chip);
            }
            contributors_card = contributors_card.child(chips);
        }
        let mut upstream_list = div().w_full().flex().flex_col().gap_2();
        for (i, u) in credits.upstream.iter().enumerate() {
            upstream_list = upstream_list.child(link_row(
                format!("upstream-{i}"),
                u.name.clone(),
                u.note.clone(),
                u.url.clone(),
                cx,
            ));
        }
        contributors_card = contributors_card.child(upstream_list);

        // 4. Open-source stack & license
        let mut stack_card = panel(cx).w_full().gap_3().child(section_header(
            IconName::Blocks,
            "Built With",
            "Open-source libraries and protocols powering OpenMouse Desktop.",
            cx,
        ));
        let mut stack_grid = div().w_full().flex().flex_row().flex_wrap().gap_2();
        for (i, item) in credits.stack.iter().enumerate() {
            stack_grid = stack_grid.child(
                div().min_w(px(240.)).flex_1().child(link_row(
                    format!("stack-{i}"),
                    item.name.clone(),
                    item.note.clone(),
                    item.url.clone(),
                    cx,
                )),
            );
        }
        let license_url = credits.links.license.clone();
        stack_card = stack_card.child(stack_grid).child(
            h_flex()
                .justify_between()
                .items_center()
                .pt_2()
                .border_t_1()
                .border_color(Hsla { a: 0.4, ..border })
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(crate::i18n::t("Licensed under GNU AGPL-3.0-or-later")),
                )
                .when(!license_url.is_empty(), |row| {
                    row.child(
                        Button::new("about-license")
                            .ghost()
                            .compact()
                            .icon(IconName::ExternalLink)
                            .label(crate::i18n::t("View license"))
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&license_url))),
                    )
                }),
        );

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
                    .child(hero)
                    .child(sponsors_card)
                    .child(contributors_card)
                    .child(stack_card),
            )
            .into_any_element()
    }
}
