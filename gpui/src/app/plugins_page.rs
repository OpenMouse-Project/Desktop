//! Optional integrations: a tile for each, and its own page of settings.

use super::*;
use super::settings_page::{settings_card, settings_divider, ROW_INDENT};
use super::widgets::panel;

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
pub(super) enum Plugin {
    Obs,
    Discord,
    Goxlr,
}

impl Plugin {
    const ALL: [Plugin; 3] = [Plugin::Obs, Plugin::Discord, Plugin::Goxlr];

    fn name(self) -> &'static str {
        match self {
            Plugin::Obs => "OBS overlay",
            Plugin::Discord => "Discord Rich Presence",
            Plugin::Goxlr => "GoXLR",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Plugin::Obs => "Show the mouse you're using on stream, with its DPI, polling rate and battery.",
            Plugin::Discord => "Show your mouse and current game in your Discord status.",
            Plugin::Goxlr => "Control a TC-Helicon GoXLR or GoXLR Mini: mixer, mic, effects, sampler and lighting.",
        }
    }

    fn mark(self, cx: &App) -> Div {
        let accent = cx.theme().primary;
        let glyph = match self {
            Plugin::Obs => Icon::new(IconName::MonitorPlay).size(px(22.)).text_color(accent).into_any_element(),
            Plugin::Discord => img(super::chrome::themed_discord(accent)).w(px(24.)).h(px(18.)).into_any_element(),
            Plugin::Goxlr => Icon::new(IconName::AudioLines).size(px(22.)).text_color(accent).into_any_element(),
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
        .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(title))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(description))
}

impl AppView {
    pub(super) fn render_plugins(&self, cx: &mut Context<Self>) -> AnyElement {
        let body = match self.plugin_open {
            Some(plugin) => self.render_plugin(plugin, cx),
            None => self.render_plugin_tiles(cx),
        };
        let width = rems(48.);
        div()
            .size_full()
            .overflow_y_scrollbar()
            .child(body.w_full().max_w(width).p_6().flex().flex_col().gap_6())
            .into_any_element()
    }

    /// Off, trying, or working.
    fn plugin_state(&self, plugin: Plugin, cx: &App) -> Div {
        let (on, working) = match plugin {
            Plugin::Obs => (self.settings.obs_overlay, self.obs.is_running()),
            Plugin::Discord => (self.settings.discord_presence, self.presence.is_connected()),
            Plugin::Goxlr => (
                self.settings.goxlr_plugin,
                openmouse_goxlr::snapshot().status.is_some_and(|s| !s.mixers.is_empty()),
            ),
        };
        let (text, colour) = match (on, working, plugin) {
            (false, ..) => ("Off", cx.theme().muted_foreground),
            (true, true, Plugin::Obs) => ("Running", cx.theme().primary),
            (true, true, Plugin::Discord) => ("Connected", cx.theme().primary),
            (true, false, Plugin::Obs) => ("Couldn't start", cx.theme().danger),
            (true, false, Plugin::Discord) => ("Waiting for Discord", cx.theme().muted_foreground),
            (true, true, Plugin::Goxlr) => ("Connected", cx.theme().primary),
            (true, false, Plugin::Goxlr) => ("Waiting for a GoXLR", cx.theme().muted_foreground),
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded_full().bg(colour))
            .child(div().text_xs().text_color(colour).child(text))
    }

    fn render_plugin_tiles(&self, cx: &mut Context<Self>) -> Div {
        let accent = cx.theme().primary;
        let mut tiles = h_flex().flex_wrap().gap_4().items_stretch();
        for plugin in Plugin::ALL {
            tiles = tiles.child(
                panel(cx)
                    .w(px(340.))
                    .justify_between()
                    .child(h_flex().gap_3().items_start().child(plugin.mark(cx)).child(heading(plugin.name(), plugin.about(), cx)))
                    .child(h_flex().items_center().justify_between().child(verified(cx)).child(self.plugin_state(plugin, cx)))
                    .id(plugin.name())
                    .cursor_pointer()
                    .hover(move |tile| tile.border_color(accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.plugin_open = Some(plugin);
                        cx.notify();
                    })),
            );
        }
        div()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Plugins"))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child("Optional integrations. Choose one to set it up.")),
            )
            .child(tiles)
    }

    fn render_plugin(&self, plugin: Plugin, cx: &mut Context<Self>) -> Div {
        let top = h_flex()
            .justify_between()
            .child(
                Button::new("plugin-back")
                    .ghost()
                    .compact()
                    .icon(IconName::ArrowLeft)
                    .label("Plugins")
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
            Plugin::Goxlr => self.render_goxlr_plugin(card, cx),
        };
        div().child(top).child(card)
    }

    fn render_goxlr_plugin(&self, card: Div, cx: &mut Context<Self>) -> Div {
        card.child(self.render_switch_row(
            "goxlr-switch",
            IconName::AudioLines,
            "Enable",
            "OpenMouse drives the GoXLR itself, so GoXLR Utility and the GoXLR App must be closed. Windows needs TC-Helicon's driver. A connected GoXLR then shows on the Overview like your other devices.",
            self.settings.goxlr_plugin,
            cx,
        ))
        .child(div().pl(px(ROW_INDENT)).child(self.plugin_state(Plugin::Goxlr, cx)))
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
            .child(div().text_xs().text_color(muted).child("PLAYING A GAME"))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("OpenMouse Desktop"))
            .child(div().text_sm().text_color(fg).child(details))
            .children((!state.is_empty()).then(|| div().text_sm().text_color(fg).child(state)))
            .children(sample.then(|| {
                div().pt_1().text_xs().text_color(muted).child("An example game is shown. A running game replaces it.")
            }))
    }
}
