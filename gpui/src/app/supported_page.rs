//! Supported devices page: the device types and models in the supported
//! catalog (`crate::supported_catalog`), with search and brand filters.

use super::*;
use crate::supported_catalog::Device;
use gpui_kit::component::button::ButtonCustomVariant;
use gpui_kit::component::input::{Input, InputEvent};

const SUPPORTED_URL: &str = "https://openmouse.app/supported";
/// Past this many brands (the VIA keyboards have ~640; mice have ~40, all shown),
/// only the [`TOP_BRANDS`] biggest get a button; search reaches the rest.
const MAX_BRAND_BUTTONS: usize = 50;
const TOP_BRANDS: usize = 12;
/// Models drawn at once: every one is redrawn per frame, and thousands make scrolling and typing lag.
const MAX_MODELS: usize = 300;

/// True when every one of `words` (already lowercase) appears in the device's
/// precomputed lowercase brand+model string.
fn matches(device: &Device, words: &[&str]) -> bool {
    words.is_empty() || words.iter().all(|word| device.search_text.contains(word))
}

/// A filter button: a real `Button` so it takes keyboard focus, styled like the
/// model chips (round, small medium-weight text, accent tint when picked).
pub(super) fn filter_button(id: String, label: String, selected: bool, cx: &App) -> Button {
    let fg = cx.theme().foreground;
    let accent = cx.theme().primary;
    let (text, fill, hover, edge) = if selected {
        (accent, Hsla { a: 0.16, ..accent }, Hsla { a: 0.22, ..accent }, accent)
    } else {
        (fg, Hsla { a: 0.04, ..fg }, Hsla { a: 0.10, ..fg }, Hsla { a: 0.45, ..cx.theme().border })
    };
    Button::new(SharedString::from(id))
        .small()
        .custom(ButtonCustomVariant::new(cx).color(fill).foreground(text).hover(hover).active(hover))
        .rounded(px(999.))
        // Set directly: the custom variant fades `color` toward transparent, which hides a faint fill.
        .bg(fill)
        .h_7()
        .px_3()
        .border_1()
        .border_color(edge)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .label(label)
}

impl AppView {
    /// Runs before each render while the page is open: refreshes the catalog
    /// once per session and makes the search box. Creating an `InputState`
    /// needs `&mut self` and a `Window`, which `render_page` does not have.
    pub(super) fn prepare_supported_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Supported {
            return;
        }
        self.refresh_supported_once(cx);
        if self.supported_search.is_none() {
            self.supported_search = Some(Self::new_supported_search(String::new(), window, cx));
            self.supported_search_language = crate::i18n::language();
        } else if self.supported_search_language != crate::i18n::language() {
            // The placeholder is baked into the cached InputState at creation;
            // refresh it in place after a language switch, keeping the
            // current query untouched.
            self.supported_search_language = crate::i18n::language();
            if let Some((state, _)) = &self.supported_search {
                let placeholder = crate::i18n::t("Search brand or model");
                state.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
            }
        }
    }

    /// An input owns a focus handle from the window it was made in, so
    /// `bind_window` remakes the search box for a new window, keeping the query.
    pub(super) fn rebind_supported_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((state, _)) = self.supported_search.take() {
            let query = state.read(cx).value().to_string();
            self.supported_search = Some(Self::new_supported_search(query, window, cx));
            self.supported_search_language = crate::i18n::language();
        }
    }

    fn new_supported_search(query: String, window: &mut Window, cx: &mut Context<Self>) -> (Entity<InputState>, Subscription) {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("Search brand or model")).default_value(query));
        let changed = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        (state, changed)
    }

    fn refresh_supported_once(&mut self, cx: &mut Context<Self>) {
        if self.supported_refreshed {
            return;
        }
        self.supported_refreshed = true;
        cx.spawn(async move |view, cx| {
            let fetched = cx.background_executor().spawn(async { crate::supported_catalog::fetch_remote() }).await;
            if let Some(catalog) = fetched {
                let _ = view.update(cx, |v: &mut Self, cx| {
                    v.supported_catalog = catalog;
                    // A brand the new list no longer has (for the type on screen) would filter to nothing.
                    let catalog = &v.supported_catalog;
                    let kind = catalog.types.iter().find(|k| k.id == v.supported_kind).or(catalog.types.first());
                    let still_listed = |brand: &String| {
                        kind.is_some_and(|k| catalog.devices.iter().any(|d| d.kind == k.id && d.brand == *brand))
                    };
                    if !v.supported_brand.as_ref().is_some_and(still_listed) {
                        v.supported_brand = None;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Switches the device type; a picked brand belongs to one type only.
    fn show_supported_kind(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.supported_kind = kind.to_string();
        self.supported_brand = None;
        cx.notify();
    }

    pub(super) fn render_supported(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let catalog = &self.supported_catalog;
        // The picked type, or the first one until something is picked (or after a refresh dropped it).
        let kind = catalog.types.iter().find(|k| k.id == self.supported_kind).or(catalog.types.first());
        let (kind_id, label) = kind.map_or(("", "devices".to_string()), |k| (k.id.as_str(), k.label.clone()));
        let noun = label.to_lowercase();
        let noun = crate::i18n::lookup(&noun).map(str::to_string).unwrap_or(noun);
        let list: Vec<&Device> = catalog.devices.iter().filter(|d| d.kind == kind_id).collect();

        let query = self.supported_search.as_ref().map(|(state, _)| state.read(cx).value().to_lowercase()).unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let picked = self.supported_brand.as_deref();
        // Search hits across all brands drive the brand counts; `shown` adds the brand filter.
        let hits: Vec<&Device> = list.iter().copied().filter(|d| matches(d, &words)).collect();
        let shown: Vec<&Device> = hits.iter().copied().filter(|d| picked.is_none_or(|p| p == d.brand)).collect();
        let filtering = picked.is_some() || !words.is_empty();

        let brands = list.chunk_by(|a, b| a.brand == b.brand).count();
        let confirmed = list.iter().filter(|d| d.confirmed()).count();
        let summary = if confirmed == list.len() {
            crate::i18n::tf(
                "{n} {noun} from {brands} brands work with OpenMouse. Plug one in and it shows up on Overview.",
                &[("n", &list.len().to_string()), ("noun", &noun), ("brands", &brands.to_string())],
            )
        } else {
            crate::i18n::tf(
                "{n} {noun} from {brands} brands. {confirmed} are confirmed on real hardware; the rest have a driver that still needs a hardware test.",
                &[
                    ("n", &list.len().to_string()),
                    ("noun", &noun),
                    ("brands", &brands.to_string()),
                    ("confirmed", &confirmed.to_string()),
                ],
            )
        };
        let header = h_flex()
            .w_full()
            .justify_between()
            .items_start()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Supported devices")))
                    .child(div().text_sm().text_color(muted).child(summary)),
            )
            .child(
                Button::new("supported-site")
                    .flex_none()
                    .ghost()
                    .small()
                    .icon(IconName::Globe)
                    .label(crate::i18n::t("Full list & progress"))
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SUPPORTED_URL))),
            );

        // Same segmented switch as the Marketplace's Plugins / Themes tabs.
        let mut kinds = h_flex().flex_none().gap_1().p_1().rounded_lg().bg(Hsla { a: 0.08, ..fg });
        for k in &catalog.types {
            let id = k.id.clone();
            kinds = kinds.child(self.chip(format!("supported-kind-{id}"), k.label.clone(), k.id == kind_id, cx, move |this, cx| {
                this.show_supported_kind(&id, cx)
            }));
        }
        let search_row = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .children(self.supported_search.as_ref().map(|(state, _)| {
                div().flex_1().min_w_0().child(
                    Input::new(state).cleanable(true).prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted)),
                )
            }))
            .child(kinds);

        let mut brand_row = h_flex().w_full().flex_wrap().gap_2().child(
            filter_button("brand-all".into(), crate::i18n::tf("All {n}", &[("n", &hits.len().to_string())]), picked.is_none(), cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                },
            )),
        );
        let mut groups: Vec<&[&Device]> = hits.chunk_by(|a, b| a.brand == b.brand).collect();
        let all_brands = groups.len();
        if all_brands > MAX_BRAND_BUTTONS {
            // The biggest brands get buttons (stable sort keeps ties in list order),
            // and a picked brand outside them is added after them.
            groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
            let picked_group = groups.iter().position(|g| Some(g[0].brand.as_str()) == picked);
            let extra = picked_group.filter(|at| *at >= TOP_BRANDS).map(|at| groups[at]);
            groups.truncate(TOP_BRANDS);
            groups.extend(extra);
        }
        let hidden_brands = all_brands - groups.len();
        for group in groups {
            let brand = group[0].brand.clone();
            brand_row = brand_row.child(
                filter_button(format!("brand-{brand}"), format!("{brand} {}", group.len()), picked == Some(brand.as_str()), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Clicking the picked brand again goes back to all.
                        this.supported_brand =
                            if this.supported_brand.as_deref() == Some(brand.as_str()) { None } else { Some(brand.clone()) };
                        cx.notify();
                    })),
            );
        }
        // A picked brand with no search hits keeps its button, so it can still be unpicked.
        if let Some(brand) = picked.filter(|p| !hits.iter().any(|d| d.brand == *p)) {
            brand_row = brand_row.child(filter_button(format!("brand-{brand}"), format!("{brand} 0"), true, cx).on_click(
                cx.listener(|this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                }),
            ));
        }
        if hidden_brands > 0 {
            brand_row = brand_row.child(
                div().text_xs().text_color(muted).child(crate::i18n::tf("and {n} more brands, search to find them", &[("n", &hidden_brands.to_string())])),
            );
        }

        let clear =|cx: &mut Context<Self>| {
            Button::new("supported-clear").ghost().small().label(crate::i18n::t("Clear filters")).on_click(cx.listener(
                |this, _, window, cx| {
                    this.supported_brand = None;
                    if let Some((state, _)) = &this.supported_search {
                        state.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                },
            ))
        };

        let mut results = div().w_full().flex().flex_col().gap_4();
        if shown.is_empty() {
            results = results.child(
                panel(cx)
                    .w_full()
                    .items_center()
                    .gap_2()
                    .py_8()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::tf("No supported {noun} match", &[("noun", &noun)])))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(crate::i18n::t("It may still be in progress. Check the full list, or ask on Discord.")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(clear(cx))
                            .child(
                                Button::new("supported-empty-site")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Globe)
                                    .label("openmouse.app/supported")
                                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SUPPORTED_URL))),
                            ),
                    ),
            );
        } else {
            let visible = &shown[..shown.len().min(MAX_MODELS)];
            if filtering || visible.len() < shown.len() {
                let note = if visible.len() < shown.len() {
                    crate::i18n::tf(
                        "Showing the first {shown} of {total} {noun}. Search or pick a brand to see the rest.",
                        &[("shown", &visible.len().to_string()), ("total", &shown.len().to_string()), ("noun", &noun)],
                    )
                } else {
                    crate::i18n::tf(
                        "Showing {shown} of {total}",
                        &[("shown", &shown.len().to_string()), ("total", &list.len().to_string())],
                    )
                };
                results = results.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(muted).child(note))
                        .when(filtering, |row| row.child(clear(cx))),
                );
            }
            let chips = |models: Vec<String>, color: Hsla| {
                h_flex().w_full().flex_wrap().gap_2().children(models.into_iter().map(move |model| {
                    div()
                        .whitespace_nowrap()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .border_color(Hsla { a: 0.45, ..border })
                        .bg(Hsla { a: 0.04, ..fg })
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .child(model)
                }))
            };
            for group in visible.chunk_by(|a, b| a.brand == b.brand) {
                let (ready, untested): (Vec<&Device>, Vec<&Device>) = group.iter().partition(|d| d.confirmed());
                let mut card = panel(cx).w_full().gap_3().child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(group[0].brand.clone()))
                        .child(div().text_xs().text_color(muted).child(group.len().to_string())),
                );
                if !ready.is_empty() {
                    card = card.child(chips(ready.iter().map(|d| d.model.clone()).collect(), fg));
                }
                if !untested.is_empty() {
                    card = card
                        .child(div().text_xs().text_color(muted).child(crate::i18n::t("Driver ready, not yet confirmed on hardware")))
                        .child(chips(untested.iter().map(|d| d.model.clone()).collect(), muted));
                }
                results = results.child(card);
            }
        }

        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(header)
                    .child(search_row)
                    .child(brand_row)
                    .child(results),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{matches, Device};

    #[test]
    fn search_matches_every_word_in_any_order() {
        let mouse = Device {
            kind: "mouse".into(),
            brand: "Logitech".into(),
            model: "PRO X SUPERLIGHT 2".into(),
            status: "supported".into(),
            search_text: "logitech pro x superlight 2".into(),
        };
        assert!(matches(&mouse, &["superlight", "2"]));
        assert!(matches(&mouse, &["logi", "superlight"]));
        assert!(matches(&mouse, &[]));
        assert!(!matches(&mouse, &["razer", "superlight"]));
    }
}
