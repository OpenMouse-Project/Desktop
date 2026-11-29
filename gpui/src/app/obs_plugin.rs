//! The OBS overlay plugin: which mouse it shows, and its settings page. The
//! server and the page OBS loads are in `crate::obs`.

use super::*;
use super::settings_page::{settings_card, settings_divider, ROW_INDENT};

/// The page's themes: id, name, and the size each is drawn for (the page's
/// `SIZES`). The page scales to whatever size the source is.
pub(super) const THEMES: [(&str, &str, u32, u32); 5] = [
    ("card", "Card", 600, 180),
    ("light", "Light", 600, 180),
    ("minimal", "Minimal", 600, 110),
    ("compact", "Compact", 800, 80),
    ("stacked", "Stacked", 320, 410),
];

/// A saved theme, or the first if it is no longer offered.
fn theme(saved: &str) -> (&'static str, &'static str, u32, u32) {
    *THEMES.iter().find(|t| t.0 == saved).unwrap_or(&THEMES[0])
}

/// The tile the overlay shows, from each tile's key and whether it is a mouse
/// that has been read. Where the app can tell which mouse is in use, only that
/// one is shown, never a stand-in; elsewhere, the open one or else the first.
fn choose(tiles: &[(&str, bool)], active: Option<&str>, open: Option<&str>, follows: bool) -> Option<usize> {
    let ready = |wanted: Option<&str>| tiles.iter().position(|(key, ready)| *ready && Some(*key) == wanted);
    if follows {
        ready(active)
    } else {
        ready(open).or_else(|| tiles.iter().position(|(_, ready)| *ready))
    }
}

impl AppView {
    fn obs_snapshot(&self) -> crate::obs::Snapshot {
        let s = &self.settings;
        let show = crate::obs::Show {
            art: s.obs_show_art,
            brand: s.obs_show_brand,
            dpi: s.obs_show_dpi,
            polling: s.obs_show_polling,
            battery: s.obs_show_battery,
            theme: theme(&s.obs_theme).0.to_string(),
        };
        let tiles: Vec<(&str, bool)> = self
            .devices
            .tiles
            .iter()
            .map(|t| {
                let ready = !t.keyboard && matches!(&t.status, TileStatus::Connected(r) if r.dpi.is_some_and(|d| d > 0.0));
                (t.key.as_str(), ready)
            })
            .collect();
        let active = crate::active_mouse::last_key();
        let chosen = choose(&tiles, active.as_deref(), self.devices.open.as_deref(), crate::active_mouse::SUPPORTED);
        let Some(Tile { name, display_brand, art, status: TileStatus::Connected(r), .. }) =
            chosen.map(|i| &self.devices.tiles[i])
        else {
            return crate::obs::Snapshot { show, ..Default::default() };
        };
        let art_path = art.as_ref().map(|a| a.path.clone());
        let art_version = art_path.as_ref().map(|path| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            path.hash(&mut hasher);
            // 53 bits, so the page's JavaScript number holds it exactly.
            hasher.finish() >> 11
        });
        crate::obs::Snapshot {
            name: Some(name.clone()),
            brand: (!display_brand.is_empty()).then(|| display_brand.clone()),
            dpi: r.dpi,
            polling_hz: if r.polling_read_only && r.polling_rates.is_empty() { None } else { r.polling_hz },
            battery: r.battery,
            charging: r.charging,
            connection: r.connection.clone(),
            art_version,
            art_path,
            show,
        }
    }

    /// Hands the overlay the current mouse (nothing to do while it is off).
    pub(super) fn refresh_obs(&self) {
        if self.obs.is_running() {
            self.obs.publish(self.obs_snapshot());
        }
    }

    /// Starts or stops the overlay's local server. A failure (the port is taken)
    /// is shown on the plugin's page and the setting stays on, so it is tried
    /// again at the next launch.
    pub(super) fn set_obs(&mut self, enabled: bool) {
        self.obs_error = None;
        if !enabled {
            self.obs.stop();
            return;
        }
        match self.obs.start() {
            Ok(()) => self.refresh_obs(),
            Err(error) => {
                self.obs_error = Some(format!(
                    "Could not start the overlay on port {}: {error}. Is another OpenMouse already running?",
                    crate::obs::PORT
                ));
            }
        }
    }

    /// Follows the mouse in use: shows it, connecting it first if it has not
    /// been read yet.
    pub(super) fn watch_active_mouse(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let mut previous = None;
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let active = crate::active_mouse::last_key();
                if active == previous {
                    continue;
                }
                previous = active.clone();
                let updated = view.update(cx, |v: &mut Self, cx| {
                    // Not while a device page is open: connecting moves the selection.
                    let unread = v.devices.open.is_none()
                        && v.devices.writing.is_none()
                        && v.devices.tiles.iter().any(|t| {
                            Some(&t.key) == active.as_ref()
                                && !t.keyboard
                                && matches!(t.status, TileStatus::Idle | TileStatus::Failed(_))
                        });
                    if let (true, Some(key)) = (unread, &active) {
                        v.connect_tile(key, false, cx);
                    }
                    v.refresh_tray_battery();
                    if v.obs.is_running() {
                        v.refresh_obs();
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn render_obs_plugin(&self, mut card: Div, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let s = &self.settings;
        let note = |text: &str| div().pl(px(ROW_INDENT)).text_xs().text_color(muted).child(text.to_string());
        card = card.child(self.render_switch_row(
            "obs-switch",
            IconName::MonitorPlay,
            "Enable",
            "Serves an overlay page to OBS from this computer only (127.0.0.1).",
            s.obs_overlay,
            cx,
        ));
        if !self.obs.is_running() {
            return card;
        }

        let preview = self.obs_snapshot();
        let readout: Vec<String> = [
            preview.dpi.filter(|_| s.obs_show_dpi).map(|d| format!("{d:.0} DPI")),
            preview.polling_hz.filter(|_| s.obs_show_polling).map(|hz| format!("{hz:.0} Hz")),
            preview.battery.filter(|_| s.obs_show_battery).map(|b| format!("{b:.0}% battery")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let waiting = if crate::active_mouse::SUPPORTED {
            "Move or click a mouse to show it in OBS"
        } else {
            "No mouse connected (the overlay stays hidden)"
        };
        let url = crate::obs::url();
        // The preview gets a backdrop, as a browser tab has nothing behind it.
        let (copied, opened) = (url.clone(), format!("{url}?preview=1"));
        let (current, _, width, height) = theme(&s.obs_theme);
        // Half again as large as drawn reads well on a 1080p canvas.
        let (width, height) = (width * 3 / 2, height * 3 / 2);
        let mut themes = segmented(cx);
        for (id, name, ..) in THEMES {
            themes = themes.child(self.chip(format!("obs-theme-{id}"), name.to_string(), current == id, cx, move |this, cx| {
                this.settings.obs_theme = id.to_string();
                this.settings.save();
                this.refresh_obs();
                cx.notify();
            }));
        }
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

        card = card
            .child(settings_divider(cx))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Theme"))
            .child(h_flex().child(themes))
            .child(div().text_xs().text_color(muted).child(
                "The overlay changes within a second. A source can have its own with ?theme=minimal on its address.",
            ))
            .child(settings_divider(cx))
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Add it to OBS"))
            .child(address)
            .child(note("1. In your scene, add a source: + then Browser."))
            .child(note(&format!("2. Paste the address. For this theme, set the width to {width} and the height to {height}.")))
            .child(note("For the sharpest picture, resize it here with the width and height, in the same proportion, and leave it unscaled in the scene."))
            .child(note("3. Leave “Shutdown source when not visible” off, so it stays live."))
            .child(settings_divider(cx));
        for (id, icon, title, description, on) in [
            ("obs-dpi", IconName::Gauge, "DPI", "The current sensitivity.", s.obs_show_dpi),
            ("obs-polling", IconName::Zap, "Polling rate", "How often the mouse reports.", s.obs_show_polling),
            ("obs-battery", IconName::BatteryMedium, "Battery", "Charge level, on wireless mice.", s.obs_show_battery),
            ("obs-art", IconName::Mouse, "Mouse picture", "The product image beside the name.", s.obs_show_art),
            ("obs-brand", IconName::Tag, "Brand", "The maker's name above the mouse's. Minimal and Compact leave it out.", s.obs_show_brand),
        ] {
            card = card.child(self.render_switch_row(id, icon, title, description, on, cx));
        }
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
}

#[cfg(test)]
mod tests {
    use super::{choose, THEMES};

    #[test]
    fn the_page_draws_every_theme_at_the_size_listed_here() {
        let page = include_str!("../../assets/obs-overlay.html");
        for (id, _, width, height) in THEMES {
            assert!(page.contains(&format!("{id}: [{width}, {height}]")), "{id}");
        }
    }

    #[test]
    fn the_page_styles_every_theme() {
        let page = include_str!("../../assets/obs-overlay.html");
        for (id, ..) in &THEMES[1..] {
            assert!(page.contains(&format!("[data-theme=\"{id}\"]")), "{id} has no style");
        }
    }

    const TILES: [(&str, bool); 3] = [("wired", true), ("wireless", true), ("asleep", false)];

    #[test]
    fn follows_the_mouse_in_use_and_never_a_stand_in() {
        assert_eq!(choose(&TILES, Some("wireless"), Some("wired"), true), Some(1));
        assert_eq!(choose(&TILES, Some("asleep"), Some("wired"), true), None);
        assert_eq!(choose(&TILES, None, Some("wired"), true), None);
    }

    #[test]
    fn without_activity_the_open_mouse_or_the_first_is_shown() {
        assert_eq!(choose(&TILES, None, Some("wireless"), false), Some(1));
        assert_eq!(choose(&TILES, None, Some("asleep"), false), Some(0));
        assert_eq!(choose(&TILES[2..], None, None, false), None);
    }
}
