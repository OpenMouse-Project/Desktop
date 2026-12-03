//! Supported mice page: the devices marked "supported" in the openmouse.app
//! table.

use super::*;
use gpui_kit::component::input::{Input, InputEvent};

/// (brand, model), grouped by brand. Copied from `SUPPORTED_DEVICES` (status
/// "supported") in OpenMouse-Project/openmouse
/// src/features/hardware-test/supported-devices-data.ts.
// shortcut: hand-copied snapshot, re-copy when that table changes or fetch it at runtime if it changes often.
const SUPPORTED_MICE: &[(&str, &str)] = &[
    ("Logitech", "G502 (all variants)"),
    ("Logitech", "G203 LIGHTSYNC"),
    ("Logitech", "G203 PRODIGY"),
    ("Logitech", "G102 LIGHTSYNC"),
    ("Logitech", "G402 Hyperion Fury"),
    ("Logitech", "G303 Daedalus Apex"),
    ("Logitech", "G303 Shroud Edition"),
    ("Logitech", "G Pro (2017)"),
    ("Logitech", "G502 HERO (wired)"),
    ("Logitech", "G Pro Hero"),
    ("Logitech", "MX518 (Legendary)"),
    ("Logitech", "G903 Lightspeed"),
    ("Logitech", "G403 HERO (wired)"),
    ("Logitech", "G703 (wired)"),
    ("Logitech", "G703 Lightspeed"),
    ("Logitech", "G Pro X Superlight"),
    ("Logitech", "PRO X SUPERLIGHT 2"),
    ("Logitech", "PRO X SUPERLIGHT 2 SE"),
    ("Logitech", "PRO X SUPERLIGHT 2 DEX"),
    ("Logitech", "PRO X2 SUPERSTRIKE"),
    ("Logitech", "PRO X3 SUPERSTRIKE"),
    ("Logitech", "G305"),
    ("Logitech", "MX Master 3S"),
    ("Logitech", "G502 X (wired)"),
    ("Logitech", "G502 X PLUS (wireless)"),
    ("Logitech", "G502 X LIGHTSPEED"),
    ("Logitech", "MX Master 4"),
    ("Logitech", "G304"),
    ("Logitech", "G Pro Wireless"),
    ("Logitech", "G603 LIGHTSPEED"),
    ("Logitech", "G604 LIGHTSPEED"),
    ("Logitech", "G Pro 2 Lightspeed"),
    ("Logitech", "G502 Lightspeed"),
    ("Logitech", "MX Anywhere 3"),
    ("Logitech", "MX Anywhere 3S"),
    ("Logitech", "G309 Lightspeed"),
    ("Logitech", "MX Ergo S"),
    ("Redragon", "PREDATOR M612"),
    ("Redragon", "M724 K1NG 1K"),
    ("Redragon", "M719 Invader Pro"),
    ("Ryunix", "KYU Pro MX1"),
    ("Delux", "M800 Mini"),
    ("Dareu", "A950 PRO Mg"),
    ("Attack Shark", "R5 Ultra"),
    ("Attack Shark", "R2"),
    ("Lingbao", "M5 Pro"),
    ("Razer", "DeathAdder V3 (wired)"),
    ("Razer", "DeathAdder V2 (wired)"),
    ("Razer", "DeathAdder V2 Pro"),
    ("Razer", "Cobra"),
    ("Razer", "Viper V3 Pro"),
    ("Razer", "Viper V2 Pro"),
    ("Razer", "DeathAdder Essential"),
    ("Razer", "Viper Mini"),
    ("Razer", "Viper V3 HyperSpeed"),
    ("Razer", "Viper V4 Pro"),
    ("Razer", "DeathAdder V3 Pro"),
    ("Razer", "DeathAdder V4 Pro"),
    ("Razer", "DeathAdder V4 Pro Carbon Fiber Edition"),
    ("Razer", "Diamondback Chroma"),
    ("SteelSeries", "Aerox 9 Wireless"),
    ("SteelSeries", "Sensei Ten"),
    ("SteelSeries", "Aerox 5"),
    ("SteelSeries", "Rival 3 Wireless"),
    ("SteelSeries", "Rival 3 (wired)"),
    ("SteelSeries", "Rival 650 Wireless"),
    ("SteelSeries", "Aerox 3"),
    ("SteelSeries", "Aerox 3 Wireless"),
    ("SteelSeries", "Aerox 3 Wireless Gen 2"),
    ("SteelSeries", "Prime+"),
    ("SteelSeries", "Rival 310"),
    ("SteelSeries", "Prime Mini Wireless"),
    ("Corsair", "NIGHTSWORD RGB"),
    ("Glorious", "Model O 2 PRO"),
    ("Glorious", "Model O"),
    ("Glorious", "Model D Wireless"),
    ("Glorious", "Model D"),
    ("Glorious", "Model O Pro"),
    ("Endgame Gear", "OP1"),
    ("Endgame Gear", "OP1 RGB"),
    ("Endgame Gear", "XM1r"),
    ("Endgame Gear", "OP1 8K"),
    ("Endgame Gear", "OP1 8K Purple Frost"),
    ("Endgame Gear", "OP1 8K v2"),
    ("Endgame Gear", "OP1w 4K"),
    ("Endgame Gear", "OP1w 4K v2"),
    ("Endgame Gear", "OP1we"),
    ("Endgame Gear", "XM2 8K"),
    ("Endgame Gear", "XM2 8K v2"),
    ("Endgame Gear", "XM2w 4K"),
    ("Endgame Gear", "XM2w 4K v2"),
    ("Endgame Gear", "XM2we"),
    ("ATK", "F1 V2 Ultra Max"),
    ("ATK", "A9 Plus"),
    ("ATK", "ZERO"),
    ("VXE", "R1 Pro Max"),
    ("VXE", "R1 SE+"),
    ("VGN", "Dragonfly F2 Master+"),
    ("WLMouse", "Beast X"),
    ("WLMouse", "Beast Mini"),
    ("WLMouse", "Beast X Pro"),
    ("WLMouse", "Sword X"),
    ("WLMouse", "Beast Max"),
    ("Pulsar", "Tenz Signature"),
    ("Pulsar", "X2h"),
    ("Pulsar", "X2 V3 ES Mini"),
    ("Pulsar", "X3 Medium"),
    ("Pulsar", "X2F"),
    ("VAXEE", "XE Wireless"),
    ("VAXEE", "NP-01S Wireless"),
    ("VAXEE", "AX Wireless"),
    ("VAXEE", "NP-01 Wireless"),
    ("VAXEE", "XE-S Wireless"),
    ("VAXEE", "XE-S-L Wireless"),
    ("VAXEE", "VAXEE x Ninjutso Sora"),
    ("VAXEE", "E1 Wireless"),
    ("VAXEE", "NP-01S V2 Wireless"),
    ("VAXEE", "XE V2 Wireless"),
    ("VAXEE", "NP-01S Ergo Wireless"),
    ("VAXEE", "NP-01S V3 Wireless"),
    ("VAXEE", "NP-01 Ergo Wireless"),
    ("Lamzu", "Maya X"),
    ("Lamzu", "Inca"),
    ("CRDRAKO", "KO-ONE"),
    ("LunaFury", "LUNA33"),
    ("Ninjutso", "Sora V2"),
    ("Ninjutso", "Sora V3"),
    ("Ninjutso", "TEN"),
    ("Teevolution", "Terra Pro"),
    ("WALLHACK", "M-001"),
    ("Finalmouse", "Starlight-12 / ULX"),
    ("Zaunkoenig", "M3K"),
    ("Zaunkoenig", "M2K"),
    ("moddoMOUSE", "moddoMOUSE"),
    ("Orbital", "Ghost / Pathfinder V2"),
    ("Microsoft", "Pro Intellimouse"),
    ("Microsoft", "Classic Intellimouse"),
    ("Keychron", "Nape Pro"),
    ("Keychron", "M6"),
    ("Asus", "ROG Gladius II P502"),
    ("Incott", "G23 V2 (SE / Pro)"),
    ("RAWM", "Blade 1"),
    ("RAWM", "ML01"),
    ("RAWM", "MH01"),
    ("RAWM", "SL01"),
    ("RAWM", "SH01"),
    ("RAWM", "SH01 Pro"),
    ("RAWM", "MH01 Pro"),
    ("RAWM", "ES21"),
    ("RAWM", "ES21 Pro"),
    ("RAWM", "ES21M"),
    ("RAWM", "ER21 Pro"),
    ("RAWM", "ER21M"),
    ("K-snake", "X11"),
    ("Noir Gear", "M2-NEX"),
    ("Mchose", "A7 V2 Ultra+"),
    ("Mchose", "MagDock (charging base)"),
    ("Mchose", "A5 Pro Max"),
    ("Scyrox", "V8S"),
    ("Rapoo", "VT9 Pro"),
    ("Redgear", "X13 Pro"),
];

const SUPPORTED_URL: &str = "https://openmouse.app/supported";

/// True when every one of `words` (already lowercase) appears in the brand or
/// model, so "logi superlight" and "superlight 2" both work.
fn matches(brand: &str, model: &str, words: &[&str]) -> bool {
    words.is_empty() || {
        let haystack = format!("{brand} {model}").to_lowercase();
        words.iter().all(|word| haystack.contains(word))
    }
}

/// A brand filter button: a real `Button` so it takes keyboard focus.
fn brand_button(id: String, label: String, selected: bool) -> Button {
    let button = Button::new(SharedString::from(id)).small().label(label);
    if selected { button.primary() } else { button.outline() }
}

impl AppView {
    /// Creating an `InputState` needs `&mut self` and a `Window`; `render_page`
    /// only has `&self`, so `Render::render` calls this first.
    pub(super) fn ensure_supported_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Supported || self.supported_search.is_some() {
            return;
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder("Search brand or model, e.g. superlight"));
        let changed = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.supported_search = Some((state, changed));
    }

    pub(super) fn render_supported(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let query = self.supported_search.as_ref().map(|(state, _)| state.read(cx).value().to_lowercase()).unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let picked = self.supported_brand;
        // Search hits across all brands drive the brand counts; `shown` adds the brand filter.
        let hits: Vec<(&str, &str)> =
            SUPPORTED_MICE.iter().copied().filter(|(brand, model)| matches(brand, model, &words)).collect();
        let shown: Vec<(&str, &str)> = hits.iter().copied().filter(|(brand, _)| picked.is_none_or(|p| p == *brand)).collect();
        let filtering = picked.is_some() || !words.is_empty();

        let header = h_flex()
            .justify_between()
            .items_start()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Supported mice"))
                    .child(div().text_sm().text_color(muted).child(format!(
                        "{} mice from {} brands work with OpenMouse. Plug one in and it shows up on Overview.",
                        SUPPORTED_MICE.len(),
                        SUPPORTED_MICE.chunk_by(|a, b| a.0 == b.0).count()
                    ))),
            )
            .child(
                Button::new("supported-site")
                    .ghost()
                    .small()
                    .icon(IconName::Globe)
                    .label("Full list & progress")
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(SUPPORTED_URL))),
            );

        let search = self.supported_search.as_ref().map(|(state, _)| {
            Input::new(state).cleanable(true).prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted))
        });

        let mut brand_row = h_flex().flex_wrap().gap_2().child(
            brand_button("brand-all".into(), format!("All {}", hits.len()), picked.is_none()).on_click(cx.listener(
                |this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                },
            )),
        );
        for group in hits.chunk_by(|a, b| a.0 == b.0) {
            let brand = group[0].0;
            brand_row = brand_row.child(
                brand_button(format!("brand-{brand}"), format!("{brand} {}", group.len()), picked == Some(brand))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Clicking the picked brand again goes back to all.
                        this.supported_brand = if this.supported_brand == Some(brand) { None } else { Some(brand) };
                        cx.notify();
                    })),
            );
        }
        // A picked brand with no search hits keeps its button, so it can still be unpicked.
        if let Some(brand) = picked.filter(|p| !hits.iter().any(|(b, _)| b == p)) {
            brand_row = brand_row.child(brand_button(format!("brand-{brand}"), format!("{brand} 0"), true).on_click(
                cx.listener(|this, _, _, cx| {
                    this.supported_brand = None;
                    cx.notify();
                }),
            ));
        }

        let clear = |cx: &mut Context<Self>| {
            Button::new("supported-clear").ghost().small().label("Clear filters").on_click(cx.listener(
                |this, _, window, cx| {
                    this.supported_brand = None;
                    if let Some((state, _)) = &this.supported_search {
                        state.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                },
            ))
        };

        let mut results = div().flex().flex_col().gap_4();
        if shown.is_empty() {
            results = results.child(
                panel(cx)
                    .items_center()
                    .gap_2()
                    .py_8()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("No supported mice match"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("It may still be in progress. Check the full list, or ask on Discord."),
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
            if filtering {
                results = results.child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().text_color(muted).child(format!("Showing {} of {}", shown.len(), SUPPORTED_MICE.len())))
                        .child(clear(cx)),
                );
            }
            for group in shown.chunk_by(|a, b| a.0 == b.0) {
                let mut models = h_flex().flex_wrap().gap_2();
                for (_, model) in group {
                    models = models.child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .border_color(Hsla { a: 0.45, ..border })
                            .bg(Hsla { a: 0.04, ..fg })
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(*model),
                    );
                }
                results = results.child(
                    panel(cx)
                        .gap_3()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_baseline()
                                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(group[0].0))
                                .child(div().text_xs().text_color(muted).child(group.len().to_string())),
                        )
                        .child(models),
                );
            }
        }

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
                    .gap_4()
                    .child(header)
                    .children(search)
                    .child(brand_row)
                    .child(results),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{matches, SUPPORTED_MICE};

    #[test]
    fn each_brand_is_one_group() {
        let mut seen = Vec::new();
        for group in SUPPORTED_MICE.chunk_by(|a, b| a.0 == b.0) {
            assert!(!seen.contains(&group[0].0), "{} appears in two groups", group[0].0);
            seen.push(group[0].0);
        }
    }

    #[test]
    fn search_matches_every_word_in_any_order() {
        let mouse = ("Logitech", "PRO X SUPERLIGHT 2");
        assert!(matches(mouse.0, mouse.1, &["superlight", "2"]));
        assert!(matches(mouse.0, mouse.1, &["logi", "superlight"]));
        assert!(matches(mouse.0, mouse.1, &[]));
        assert!(!matches(mouse.0, mouse.1, &["razer", "superlight"]));
    }
}
