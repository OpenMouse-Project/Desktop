//! Visual CSS Theme Studio: create, live-preview, edit, save, and publish
//! custom themes right inside the Marketplace page without touching raw files.

use super::*;
use crate::marketplace::{
    build_theme_css, hsla_to_hex, parse_css_color, parse_css_theme, sanitize_id, CssTheme,
    InstalledTheme,
};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};

/// Eight editable color tokens in display order: `(css_var, label, default_hex)`.
const COLOR_SLOTS: [(&str, &str, &str); 8] = [
    ("bg", "Background", "#111318"),
    ("sidebar", "Sidebar", "#0c0e12"),
    ("muted", "Card surface", "#1b1f27"),
    ("border", "Border", "#2a2f3a"),
    ("fg", "Text", "#f1f5f9"),
    ("muted-fg", "Muted text", "#94a3b8"),
    ("accent", "Accent", "#38bdf8"),
    ("danger", "Danger", "#f43f5e"),
];

/// Quick starting palettes users can click to seed all 8 color inputs.
const STUDIO_PRESETS: [(&str, bool, [&str; 8]); 6] = [
    (
        "Midnight",
        false,
        ["#111318", "#0c0e12", "#1b1f27", "#2a2f3a", "#f1f5f9", "#94a3b8", "#38bdf8", "#f43f5e"],
    ),
    (
        "Catppuccin",
        false,
        ["#1e1e2e", "#181825", "#313244", "#45475a", "#cdd6f4", "#a6adc8", "#cba6f7", "#f38ba8"],
    ),
    (
        "Dracula",
        false,
        ["#282a36", "#21222c", "#343746", "#44475a", "#f8f8f2", "#6272a4", "#bd93f9", "#ff5555"],
    ),
    (
        "Tokyo Night",
        false,
        ["#1a1b26", "#16161e", "#292e42", "#3b4261", "#c0caf5", "#787c99", "#7aa2f7", "#f7768e"],
    ),
    (
        "Nord",
        false,
        ["#2e3440", "#272c36", "#3b4252", "#4c566a", "#eceff4", "#9aa7bc", "#88c0d0", "#bf616a"],
    ),
    (
        "Rosé Pine",
        false,
        ["#191724", "#1f1d2e", "#26233a", "#403d52", "#e0def4", "#908caa", "#ebbcba", "#eb6f92"],
    ),
];

/// Live state for the open Theme Studio editor.
pub(super) struct ThemeStudio {
    /// Original file id when editing an existing local theme (`None` for a new theme).
    editing_id: Option<String>,
    name: Entity<InputState>,
    author: Entity<InputState>,
    description: Entity<InputState>,
    is_light: bool,
    /// One hex `InputState` per entry in [`COLOR_SLOTS`].
    colors: Vec<Entity<InputState>>,
    /// One clickable popover `ColorPickerState` per entry in [`COLOR_SLOTS`].
    pickers: Vec<Entity<ColorPickerState>>,
    /// Raw CSS code editor synced bidirectionally with the visual fields above.
    css_editor: Entity<EditorState>,
    /// Prevents recursive updates while syncing Visual ↔ CSS.
    syncing: bool,
    _subs: Vec<Subscription>,
}

impl ThemeStudio {
    fn open(
        existing: Option<&InstalledTheme>,
        default_author: Option<String>,
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) -> Self {
        let (editing_id, name_v, author_v, desc_v, is_light, hexes, initial_raw_css) = match existing {
            Some(inst) => {
                let t = &inst.theme;
                let raw = std::fs::read_to_string(&inst.path).ok();
                (
                    Some(t.id.clone()),
                    t.name.clone(),
                    t.author.clone(),
                    t.description.clone(),
                    t.is_light,
                    [
                        hsla_to_hex(t.bg),
                        hsla_to_hex(t.sidebar),
                        hsla_to_hex(t.muted),
                        hsla_to_hex(t.border),
                        hsla_to_hex(t.fg),
                        hsla_to_hex(t.muted_fg),
                        hsla_to_hex(t.accent),
                        hsla_to_hex(t.danger.unwrap_or_else(|| parse_css_color("#f43f5e").unwrap())),
                    ],
                    raw,
                )
            }
            None => (
                None,
                "My Custom Theme".to_string(),
                default_author.unwrap_or_else(|| "Community".to_string()),
                "Custom CSS theme for OpenMouse Desktop.".to_string(),
                false,
                COLOR_SLOTS.map(|(_, _, hex)| hex.to_string()),
                None,
            ),
        };

        let initial_css = initial_raw_css.unwrap_or_else(|| {
            let pairs: Vec<(&str, &str)> = COLOR_SLOTS
                .iter()
                .zip(hexes.iter())
                .map(|((var, _, _), val)| (*var, val.as_str()))
                .collect();
            build_theme_css(&name_v, &author_v, "1.0.0", &desc_v, is_light, &pairs)
        });

        let name = cx.new(|cx| InputState::new(window, cx).default_value(name_v));
        let author = cx.new(|cx| InputState::new(window, cx).default_value(author_v));
        let description = cx.new(|cx| InputState::new(window, cx).default_value(desc_v));
        let colors: Vec<Entity<InputState>> = hexes
            .iter()
            .map(|hex| {
                let val = hex.clone();
                cx.new(|cx| InputState::new(window, cx).default_value(val))
            })
            .collect();
        let pickers: Vec<Entity<ColorPickerState>> = hexes
            .iter()
            .map(|hex| {
                let initial = parse_css_color(hex).unwrap_or_else(|| Hsla { h: 0.0, s: 0.0, l: 0.5, a: 1.0 });
                cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial))
            })
            .collect();
        let css_editor = cx.new(|cx| EditorState::new(window, cx).default_value(initial_css));

        let mut subs = Vec::new();
        for entity in [&name, &author, &description].into_iter().chain(colors.iter()) {
            subs.push(cx.subscribe_in(entity, window, |this: &mut AppView, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_studio_visual_to_css(window, cx);
                }
            }));
        }
        for (idx, picker) in pickers.iter().enumerate() {
            subs.push(cx.subscribe_in(
                picker,
                window,
                move |this: &mut AppView, _, event: &ColorPickerEvent, window, cx| {
                    if let ColorPickerEvent::Change(Some(color)) = event {
                        this.sync_studio_picker_to_fields(idx, *color, window, cx);
                    }
                },
            ));
        }
        subs.push(cx.subscribe_in(&css_editor, window, |this: &mut AppView, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_studio_css_to_visual(window, cx);
            }
        }));

        Self {
            editing_id,
            name,
            author,
            description,
            is_light,
            colors,
            pickers,
            css_editor,
            syncing: false,
            _subs: subs,
        }
    }

    fn draft_css(&self, cx: &App) -> (String, String) {
        let name = self.name.read(cx).value().trim().to_string();
        let name = if name.is_empty() { "Custom Theme".to_string() } else { name };
        let author = self.author.read(cx).value().trim().to_string();
        let author = if author.is_empty() { "Community".to_string() } else { author };
        let desc = self.description.read(cx).value().trim().to_string();
        let id = self.editing_id.clone().unwrap_or_else(|| sanitize_id(&name));

        let raw = self.css_editor.read(cx).value().to_string();
        let version = crate::marketplace::parse_metadata_comments(&raw)
            .remove("version")
            .unwrap_or_else(|| "1.0.0".to_string());
        let mut extras: Vec<(String, String)> = crate::marketplace::parse_css_variables(&raw)
            .into_iter()
            .filter(|(k, _)| !COLOR_SLOTS.iter().any(|(var, _, _)| var == k))
            .collect();
        extras.sort();

        let values: Vec<String> = self
            .colors
            .iter()
            .map(|e| e.read(cx).value().trim().to_string())
            .collect();
        let pairs: Vec<(&str, &str)> = COLOR_SLOTS
            .iter()
            .zip(values.iter())
            .map(|((var, _, _), val)| (*var, val.as_str()))
            .chain(extras.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .collect();
        let css = build_theme_css(&name, &author, &version, &desc, self.is_light, &pairs);
        (id, css)
    }

    fn current_css(&self, cx: &App) -> (String, String) {
        let raw = self.css_editor.read(cx).value().to_string();
        let name = self.name.read(cx).value().trim().to_string();
        let id = self.editing_id.clone().unwrap_or_else(|| sanitize_id(&name));
        (id, raw)
    }

    fn draft_theme(&self, cx: &App) -> Option<CssTheme> {
        let (id, css) = self.current_css(cx);
        parse_css_theme(&id, &css).ok()
    }
}

impl AppView {
    pub(super) fn open_theme_studio(
        &mut self,
        existing: Option<&InstalledTheme>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_author = self
            .settings
            .marketplace_session
            .as_ref()
            .map(|s| s.username.clone());
        self.theme_studio = Some(ThemeStudio::open(existing, default_author, window, cx));
        cx.notify();
    }

    pub(super) fn close_theme_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_studio = None;
        if self.marketplace_preview.is_some() {
            self.set_preview_theme(None, window, cx);
        } else {
            cx.notify();
        }
    }

    fn sync_studio_picker_to_fields(
        &mut self,
        idx: usize,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let Some(input) = studio.colors.get(idx).cloned() else { return };
        studio.syncing = true;
        let hex = hsla_to_hex(color);
        input.update(cx, |state, cx| state.set_value(hex, window, cx));
        let (_, css) = studio.draft_css(cx);
        let editor = studio.css_editor.clone();
        editor.update(cx, |state, cx| state.set_value(css, window, cx));
        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = false;
        }
        if self.marketplace_preview.is_some() {
            if let Some(draft) = self.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
                self.marketplace_preview = Some(draft);
                self.repaint_theme(Some(window), cx);
            }
        }
        cx.notify();
    }

    fn sync_studio_visual_to_css(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        studio.syncing = true;
        let color_pairs: Vec<(Entity<ColorPickerState>, Option<Hsla>)> = studio
            .colors
            .iter()
            .zip(studio.pickers.iter())
            .map(|(input, picker)| {
                let parsed = parse_css_color(input.read(cx).value().as_ref());
                (picker.clone(), parsed)
            })
            .collect();
        for (picker, parsed) in color_pairs {
            if let Some(c) = parsed {
                picker.update(cx, |state, cx| state.set_value(c, window, cx));
            }
        }
        let (_, css) = studio.draft_css(cx);
        let editor = studio.css_editor.clone();
        editor.update(cx, |state, cx| state.set_value(css, window, cx));
        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = false;
        }
        if self.marketplace_preview.is_some() {
            if let Some(draft) = self.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
                self.marketplace_preview = Some(draft);
                self.repaint_theme(Some(window), cx);
            }
        }
        cx.notify();
    }

    fn sync_studio_css_to_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &mut self.theme_studio else { return };
        if studio.syncing {
            return;
        }
        let (id, raw_css) = studio.current_css(cx);
        let Ok(parsed) = parse_css_theme(&id, &raw_css) else {
            cx.notify();
            return;
        };
        studio.syncing = true;
        studio.is_light = parsed.is_light;
        let name_ent = studio.name.clone();
        let author_ent = studio.author.clone();
        let desc_ent = studio.description.clone();
        let color_ents = studio.colors.clone();
        let picker_ents = studio.pickers.clone();
        let hsla_vals = [
            parsed.bg,
            parsed.sidebar,
            parsed.muted,
            parsed.border,
            parsed.fg,
            parsed.muted_fg,
            parsed.accent,
            parsed.danger.unwrap_or_else(|| parse_css_color("#f43f5e").unwrap()),
        ];
        let hexes = hsla_vals.map(hsla_to_hex);
        if name_ent.read(cx).value().as_ref() != parsed.name {
            let v = parsed.name.clone();
            name_ent.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if author_ent.read(cx).value().as_ref() != parsed.author {
            let v = parsed.author.clone();
            author_ent.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        if desc_ent.read(cx).value().as_ref() != parsed.description {
            let v = parsed.description.clone();
            desc_ent.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        for ((ent, picker), (hex, hsla)) in color_ents
            .iter()
            .zip(picker_ents.iter())
            .zip(hexes.into_iter().zip(hsla_vals.into_iter()))
        {
            if !ent.read(cx).value().trim().eq_ignore_ascii_case(&hex) {
                ent.update(cx, |s, cx| s.set_value(hex, window, cx));
            }
            picker.update(cx, |s, cx| s.set_value(hsla, window, cx));
        }
        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = false;
        }
        if self.marketplace_preview.is_some() {
            self.marketplace_preview = Some(parsed);
            self.repaint_theme(Some(window), cx);
        }
        cx.notify();
    }

    fn apply_studio_preset(
        &mut self,
        is_light: bool,
        hexes: [&str; 8],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(studio) = &mut self.theme_studio {
            studio.syncing = true;
            studio.is_light = is_light;
            for ((input, picker), hex) in studio.colors.iter().zip(studio.pickers.iter()).zip(hexes.iter()) {
                let value = (*hex).to_string();
                input.update(cx, |state, cx| state.set_value(value, window, cx));
                if let Some(c) = parse_css_color(hex) {
                    picker.update(cx, |state, cx| state.set_value(c, window, cx));
                }
            }
            let (_, css) = studio.draft_css(cx);
            let editor = studio.css_editor.clone();
            editor.update(cx, |state, cx| state.set_value(css, window, cx));
            studio.syncing = false;
        }
        if let Some(draft) = self.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
            self.set_preview_theme(Some(draft), window, cx);
        }
        cx.notify();
    }

    fn save_studio_theme(&mut self, also_upload: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(studio) = &self.theme_studio else { return };
        let (mut id, css) = studio.current_css(cx);
        if studio.editing_id.is_none() {
            if let Some(dir) = crate::marketplace::themes_dir() {
                let base = id.clone();
                let mut n = 2;
                while dir.join(format!("{id}.css")).exists() {
                    id = format!("{base}-{n}");
                    n += 1;
                }
            }
        }
        let missing = crate::marketplace::missing_theme_fields(&css);
        if !missing.is_empty() {
            self.show_toast(
                format!("Complete all fields first - missing or invalid: {}", missing.join(", ")),
                true,
                cx,
            );
            return;
        }
        match crate::marketplace::install_theme_css(&id, &css) {
            Ok(installed) => {
                let name = installed.theme.name.clone();
                let saved_id = installed.theme.id.clone();
                self.installed_themes = crate::marketplace::list_installed_themes();
                self.theme_studio = None;
                self.set_custom_theme(Some(saved_id), window, cx);
                if also_upload {
                    self.upload_local_theme(installed, cx);
                } else {
                    self.show_toast(format!("Saved & applied “{name}”"), false, cx);
                }
            }
            Err(err) => {
                self.show_toast(format!("Couldn't save theme: {err}"), true, cx);
            }
        }
    }

    pub(super) fn render_theme_studio(&self, cx: &mut Context<Self>) -> Div {
        let Some(studio) = &self.theme_studio else {
            return div();
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let border = cx.theme().border;
        let surface = Hsla { a: 0.82, ..cx.theme().sidebar };
        let draft = studio.draft_theme(cx);
        let is_previewing = self.marketplace_preview.is_some();

        // Top bar: back + title + live preview toggle.
        let top = h_flex()
            .justify_between()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("studio-back")
                            .ghost()
                            .compact()
                            .icon(IconName::ArrowLeft)
                            .label("Marketplace")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_theme_studio(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(if studio.editing_id.is_some() {
                                "Edit Theme"
                            } else {
                                "Theme Studio"
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("studio-preview-live")
                            .compact()
                            .label(if is_previewing { "Exit live preview" } else { "Preview on app" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.marketplace_preview.is_some() {
                                    this.set_preview_theme(None, window, cx);
                                } else if let Some(d) = this.theme_studio.as_ref().and_then(|s| s.draft_theme(cx)) {
                                    this.set_preview_theme(Some(d), window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("studio-copy-css")
                            .compact()
                            .ghost()
                            .icon(IconName::Copy)
                            .label("Copy CSS")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(studio) = &this.theme_studio {
                                    let (_, css) = studio.current_css(cx);
                                    cx.write_to_clipboard(ClipboardItem::new_string(css));
                                    this.show_toast("Copied theme CSS to clipboard", false, cx);
                                }
                            })),
                    ),
            );

        // Quick preset strip.
        let presets = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(div().text_xs().text_color(muted).child("Start from:"))
            .children(STUDIO_PRESETS.iter().map(|&(label, is_light, hexes)| {
                let swatch_bg = parse_css_color(hexes[0]).unwrap_or(surface);
                let swatch_accent = parse_css_color(hexes[6]).unwrap_or(accent);
                h_flex()
                    .id(SharedString::from(format!("studio-preset-{label}")))
                    .cursor_pointer()
                    .gap_1p5()
                    .items_center()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..border })
                    .bg(Hsla { a: 0.05, ..fg })
                    .hover(move |p| p.border_color(accent).bg(Hsla { a: 0.12, ..fg }))
                    .child(
                        div()
                            .size(px(12.))
                            .rounded_full()
                            .bg(swatch_bg)
                            .border_2()
                            .border_color(swatch_accent),
                    )
                    .child(div().text_xs().text_color(fg).child(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_studio_preset(is_light, hexes, window, cx);
                    }))
            }));

        // Details card (Name, Author, Description, Mode).
        let mode_toggle = h_flex()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(Hsla { a: 0.08, ..fg })
            .child(
                div()
                    .id("studio-mode-dark")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(!studio.is_light, |c| c.bg(Hsla { a: 0.22, ..accent }).font_weight(FontWeight::MEDIUM).text_color(fg))
                    .when(studio.is_light, |c| c.text_color(muted))
                    .child("Dark")
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(s) = &mut this.theme_studio {
                            s.is_light = false;
                        }
                        this.sync_studio_visual_to_css(window, cx);
                    })),
            )
            .child(
                div()
                    .id("studio-mode-light")
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(studio.is_light, |c| c.bg(Hsla { a: 0.22, ..accent }).font_weight(FontWeight::MEDIUM).text_color(fg))
                    .when(!studio.is_light, |c| c.text_color(muted))
                    .child("Light")
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(s) = &mut this.theme_studio {
                            s.is_light = true;
                        }
                        this.sync_studio_visual_to_css(window, cx);
                    })),
            );

        let field = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w(px(180.))
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(label))
                .child(Input::new(input))
        };

        let details_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(Hsla { a: 0.55, ..border })
            .bg(surface)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Theme details"))
                    .child(mode_toggle),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(field("Name", &studio.name))
                    .child(field("Author", &studio.author)),
            )
            .child(field("Description", &studio.description));

        // 2-column visual color token grid.
        let mut color_grid = div().grid().grid_cols(2).gap_3().w_full();
        for (idx, &(var, label, _)) in COLOR_SLOTS.iter().enumerate() {
            let input = &studio.colors[idx];
            let picker = &studio.pickers[idx];
            let raw = input.read(cx).value().to_string();
            let parsed = parse_css_color(&raw);
            color_grid = color_grid.child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .p_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(if parsed.is_some() {
                        Hsla { a: 0.35, ..border }
                    } else {
                        cx.theme().danger
                    })
                    .bg(Hsla { a: 0.04, ..fg })
                    .child(ColorPicker::new(picker))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(label))
                                    .child(div().text_xs().text_color(muted).child(format!("--{var}"))),
                            )
                            .child(Input::new(input)),
                    ),
            );
        }

        let colors_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(Hsla { a: 0.55, ..border })
            .bg(surface)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Palette"))
                    .child(div().text_xs().text_color(muted).child("Enter any hex (#1e1e2e), rgb(), or hsl() color.")),
            )
            .child(color_grid);

        // Live preview card on the right.
        let p_bg = draft.as_ref().map(|t| t.bg).unwrap_or(cx.theme().background);
        let p_sidebar = draft.as_ref().map(|t| t.sidebar).unwrap_or(surface);
        let p_card = draft.as_ref().map(|t| t.muted).unwrap_or(surface);
        let p_border = draft.as_ref().map(|t| t.border).unwrap_or(border);
        let p_fg = draft.as_ref().map(|t| t.fg).unwrap_or(fg);
        let p_muted = draft.as_ref().map(|t| t.muted_fg).unwrap_or(muted);
        let p_accent = draft.as_ref().map(|t| t.accent).unwrap_or(accent);
        let p_danger = draft.as_ref().and_then(|t| t.danger).unwrap_or(cx.theme().danger);
        let preview_title = studio.name.read(cx).value().to_string();

        let live_mockup = h_flex()
            .w_full()
            .h(px(230.))
            .rounded_xl()
            .overflow_hidden()
            .border_1()
            .border_color(p_border)
            .bg(p_bg)
            .child(
                div()
                    .w(px(116.))
                    .h_full()
                    .bg(p_sidebar)
                    .border_r_1()
                    .border_color(p_border)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p_fg).child("OpenMouse"))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(Hsla { a: 0.18, ..p_accent })
                            .child(div().size(px(6.)).rounded_full().bg(p_accent))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(p_fg).child("Overview")),
                    )
                    .child(div().px_2().text_xs().text_color(p_muted).child("Games"))
                    .child(div().px_2().text_xs().text_color(p_muted).child("Marketplace"))
                    .child(div().flex_1())
                    .child(div().px_2().text_xs().text_color(p_muted).child("Settings")),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p_fg)
                                    .truncate()
                                    .child(if preview_title.trim().is_empty() {
                                        "Live Preview".to_string()
                                    } else {
                                        preview_title
                                    }),
                            )
                            .child(div().text_xs().text_color(p_muted).child("How your theme looks across the app")),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .bg(p_card)
                            .border_1()
                            .border_color(p_border)
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p_fg).child("Superlight 2"))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(Hsla { a: 0.16, ..p_accent })
                                            .text_xs()
                                            .text_color(p_accent)
                                            .child("84%"),
                                    ),
                            )
                            .child(div().text_xs().text_color(p_muted).child("800 DPI · 1000 Hz · Wireless"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(26.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(Hsla { a: 0.45, ..p_accent })
                                            .bg(Hsla { a: 0.20, ..p_accent })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p_fg)
                                            .child("Configure"),
                                    )
                                    .child(
                                        div()
                                            .px_2p5()
                                            .h(px(26.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(Hsla { a: 0.45, ..p_danger })
                                            .bg(Hsla { a: 0.14, ..p_danger })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(p_danger)
                                            .child("Reset"),
                                    ),
                            ),
                    ),
            );

        let actions = h_flex()
            .gap_2()
            .child(
                div()
                    .id("studio-save-local")
                    .flex_1()
                    .h(px(36.))
                    .rounded_lg()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..border })
                    .bg(Hsla { a: 0.06, ..fg })
                    .hover(move |b| b.bg(Hsla { a: 0.12, ..fg }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child("Save & Apply")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_studio_theme(false, window, cx);
                    })),
            )
            .child(
                div()
                    .id("studio-save-publish")
                    .flex_1()
                    .h(px(36.))
                    .rounded_lg()
                    .border_1()
                    .border_color(Hsla { a: 0.50, ..accent })
                    .bg(Hsla { a: 0.20, ..accent })
                    .hover(move |b| b.bg(Hsla { a: 0.30, ..accent }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child("Save & Publish")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_studio_theme(true, window, cx);
                    })),
            );

        let (_, current_css) = studio.current_css(cx);
        let missing_fields = crate::marketplace::missing_theme_fields(&current_css);
        let is_complete = missing_fields.is_empty();
        let css_valid = draft.is_some() && is_complete;
        let css_card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(if css_valid { Hsla { a: 0.55, ..border } } else { cx.theme().danger })
            .bg(surface)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("CSS editor"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if css_valid { muted } else { cx.theme().danger })
                            .child(if css_valid {
                                "Complete & synced"
                            } else {
                                "Missing or invalid fields"
                            }),
                    ),
            )
            .child(Editor::new(&studio.css_editor).h(px(240.)));

        let right_col = div()
            .flex()
            .flex_col()
            .gap_4()
            .w(px(420.))
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .border_1()
                    .border_color(Hsla { a: 0.55, ..border })
                    .bg(surface)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Live preview"))
                    .child(live_mockup)
                    .when(!is_complete, |card| {
                        card.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(format!("Missing or invalid: {}", missing_fields.join(", "))),
                        )
                    })
                    .child(actions)
                    .child(div().text_xs().text_color(muted).child(
                        match &self.settings.marketplace_session {
                            Some(s) => format!("Publishing as {} (Discord verified).", s.username),
                            None => "Publishing requires Discord sign-in to prevent spam and bot activity.".to_string(),
                        },
                    )),
            )
            .child(css_card);

        let left_col = div()
            .flex()
            .flex_col()
            .gap_4()
            .flex_1()
            .min_w(px(380.))
            .child(details_card)
            .child(colors_card);

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(top)
            .child(presets)
            .child(h_flex().gap_5().items_start().flex_wrap().child(left_col).child(right_col))
    }
}
