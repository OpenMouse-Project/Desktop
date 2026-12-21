//! Theme and accent colour.

use super::*;

/// Theme swatches in Settings, in display order. Narrows the web app's seven
/// presets to the five in scope: System follow + Matt dark + OLED dark +
/// Matt light + Dynamic. (Emerald/Violet/Ice/Mono + custom CSS stay web-only
/// for now.)
pub(super) const THEME_CHOICES: [ThemeChoice; 5] = [
    ThemeChoice::System,
    ThemeChoice::Dark,
    ThemeChoice::Oled,
    ThemeChoice::Light,
    ThemeChoice::Dynamic,
];

/// Accent swatches in Settings: (label, hue in degrees).
pub(super) const ACCENT_SWATCHES: [(&str, f32); 8] = [
    ("Red", 0.0),
    ("Orange", 25.0),
    ("Yellow", 48.0),
    ("Green", 130.0),
    ("Teal", 175.0),
    ("Blue", 215.0),
    ("Purple", 265.0),
    ("Pink", 330.0),
];

pub(super) const ACCENT_SWATCH_SIZE: f32 = 28.0;

impl AppView {
    /// Switch theme; mirrors the Settings theme switcher. Paints through
    /// [`crate::theme::apply_choice`] so every window refreshes. Switching
    /// to Dynamic resamples the wallpaper immediately (mirrors Settings'
    /// `force` refresh) instead of showing the fallback until the 2s watcher
    /// tick lands.
    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        // Palette before the switch, for the crossfade below.
        let previous = cx.theme().colors;
        self.settings.theme = theme;
        self.settings.custom_theme = None;
        self.marketplace_preview = None;
        self.settings.save();
        if theme == ThemeChoice::Dynamic {
            let vibrancy = self.settings.dynamic_vibrancy;
            // Instant path: paint the cached hex synchronously (no I/O -
            // mirrors the web app reading `DYNAMIC_HEX_KEY`), then verify
            // the signature off-thread and correct only if the wallpaper
            // actually changed. Same wallpaper → instant, zero subprocess.
            if let Some(accent) = crate::theme::cached_dynamic_accent() {
                crate::theme::apply_choice(
                    ThemeChoice::Dynamic,
                    Some(accent),
                    vibrancy,
                    self.settings.window_opacity / 100.0,
                    self.settings.accent,
                    Some(window),
                    cx,
                );
            }
            cx.spawn({
                async move |view, cx| {
                    let accent = cx
                        .background_executor()
                        .spawn(async { crate::theme::dynamic_accent() })
                        .await;
                    let _ = view.update(cx, |view: &mut Self, cx| {
                        if view.settings.theme != ThemeChoice::Dynamic
                            || view.settings.custom_theme.is_some()
                            || view.marketplace_preview.is_some()
                        {
                            return;
                        }
                        if accent.is_some() {
                            view.settings.dynamic_hex = accent;
                            view.settings.save();
                        }
                        view.repaint_theme(None, cx);
                        cx.notify();
                    });
                }
            })
            .detach();
        } else {
            self.repaint_theme(Some(window), cx);
        }
        // The new palette is live; fade into it, and replay the art's
        // entrance so the field slides back in from the side.
        self.theme_seq += 1;
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Set (or clear) the user's accent override. The palette fades to it and
    /// the ASCII field replays its entrance, exactly like a theme switch.
    pub fn set_accent(
        &mut self,
        accent: Option<(u8, u8, u8)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.accent = accent;
        self.settings.save();
        let previous = cx.theme().colors;
        self.repaint_theme(Some(window), cx);
        self.theme_seq += 1;
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Wallpaper watcher callback: a fresh sample landed. Repaints only
    /// when Dynamic is the live choice (mirrors `refreshDynamicAccent`'s
    /// signature-moved path); other choices keep their palette.
    pub fn note_wallpaper_sample(
        &mut self,
        accent: (u8, u8, u8),
        cx: &mut Context<Self>,
    ) {
        if self.settings.theme != ThemeChoice::Dynamic || self.settings.custom_theme.is_some() || self.marketplace_preview.is_some() {
            return;
        }
        // Persist the sample so the next launch repaints it instantly
        // instead of flashing fallback green (mirrors DYNAMIC_HEX_KEY).
        self.settings.dynamic_hex = Some(accent);
        self.settings.save();
        let previous = cx.theme().colors;
        crate::theme::apply_choice(
            ThemeChoice::Dynamic,
            Some(accent),
            self.settings.dynamic_vibrancy,
            self.settings.window_opacity / 100.0,
            self.settings.accent,
            None,
            cx,
        );
        // A new wallpaper is a new palette: fade it in, and replay the art's
        // entrance like a theme switch.
        self.theme_seq += 1;
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Apply an installed CSS custom theme by id, or pass `None` to return to
    /// the built-in `self.settings.theme` preset.
    pub fn set_custom_theme(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = cx.theme().colors;
        self.marketplace_preview = None;
        self.settings.custom_theme = id;
        self.settings.save();
        self.repaint_theme(Some(window), cx);
        self.theme_seq += 1;
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Reload the active CSS theme from disk (`--apply-theme`), crossfading
    /// only if the painted palette changed; other installed themes keep
    /// their cached copies. No custom theme selected means nothing to reload.
    pub fn reload_custom_theme(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.settings.custom_theme.as_deref() else {
            return;
        };
        // Load via the cached entry's actual path when available: the
        // filename may differ from the sanitized id (e.g. `My Theme.css`).
        let fresh = {
            let slot = self.installed_themes.iter().find(|t| t.theme.id == id);
            match slot {
                Some(entry) => crate::marketplace::load_installed_entry_at(&entry.path),
                None => crate::marketplace::load_installed_entry(id),
            }
        };
        let Some(fresh) = fresh else {
            crate::logging::log(&format!(
                "[theme] --apply-theme: could not load active theme {id} (missing or invalid)"
            ));
            return;
        };
        // A cache miss is not fatal: `repaint_theme` loads from disk itself.
        if let Some(slot) = self.installed_themes.iter_mut().find(|t| t.theme.id == id) {
            *slot = fresh;
        }
        // A marketplace preview paints over the custom theme; the new theme
        // is picked up when it clears.
        if self.marketplace_preview.is_some() {
            cx.notify();
            return;
        }
        let previous = cx.theme().colors;
        self.repaint_theme(None, cx);
        // Compare against what is painted, not the cached slot: a
        // marketplace refresh may already have updated the slot from disk
        // without repainting, leaving the old palette on screen.
        if cx.theme().colors != previous {
            self.theme_seq += 1;
        }
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Temporarily preview a CSS theme without persisting it to settings.
    pub fn set_preview_theme(
        &mut self,
        preview: Option<crate::marketplace::CssTheme>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = cx.theme().colors;
        self.marketplace_preview = preview;
        self.repaint_theme(Some(window), cx);
        self.theme_seq += 1;
        crate::theme::crossfade_colors(previous, cx.theme().colors, cx);
        cx.notify();
    }

    /// Repaint the active theme from current settings (preview → custom CSS → preset).
    pub(super) fn repaint_theme(&self, window: Option<&mut Window>, cx: &mut App) {
        if let Some(css) = &self.marketplace_preview {
            crate::theme::apply_custom_theme(css, self.settings.window_opacity / 100.0, window, cx);
            return;
        }
        if let Some(id) = self.settings.custom_theme.as_deref() {
            if let Some(css) = self
                .installed_themes
                .iter()
                .find(|t| t.theme.id == id)
                .map(|t| t.theme.clone())
                .or_else(|| crate::marketplace::load_installed_theme(id))
            {
                crate::theme::apply_custom_theme(&css, self.settings.window_opacity / 100.0, window, cx);
                return;
            }
        }
        // Dynamic repaints from the cached sample - passing None would reset
        // the shell to the fallback green on every vibrancy tick.
        let wallpaper = if self.settings.theme == ThemeChoice::Dynamic {
            crate::theme::cached_dynamic_accent()
        } else {
            None
        };
        crate::theme::apply_choice(
            self.settings.theme,
            wallpaper,
            self.settings.dynamic_vibrancy,
            self.settings.window_opacity / 100.0,
            self.settings.accent,
            window,
            cx,
        );
    }

    /// Accent selector: a row of basic color swatches. Each swatch is its own
    /// hit target; the one matching the stored accent gets a ring.
    pub(super) fn render_accent_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected_accent = self.settings.accent;
        h_flex()
            .items_center()
            .gap_2()
            .children(ACCENT_SWATCHES.iter().enumerate().map(|(index, (_, hue))| {
                let hue = *hue;
                let value = crate::theme::picked_accent(hue);
                let selected = selected_accent == Some(value);
                div()
                    .id(("accent-swatch", index))
                    .flex_none()
                    .size(px(ACCENT_SWATCH_SIZE))
                    .rounded_full()
                    .bg(crate::theme::picked_accent_hsla(hue))
                    .border_2()
                    .border_color(if selected {
                        cx.theme().foreground
                    } else {
                        Hsla { a: 0.0, ..cx.theme().foreground }
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_accent(Some(value), window, cx);
                    }))
            }))
            .into_any_element()
    }
}
