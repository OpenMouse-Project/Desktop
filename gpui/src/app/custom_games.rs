//! Adding, renaming and removing the user's own games and apps (stored by
//! `crate::games::custom`).

use super::*;
use crate::games::custom::{self, AddError};
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// The inline name editor for a custom entry's profile header.
pub(super) struct NameEditor {
    id: String,
    state: Entity<InputState>,
    editing: bool,
    _enter: Subscription,
}

impl AppView {
    pub(super) fn rebind_name_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.name_editor.take() else { return };
        let id = editor.id;
        let editing = editor.editing;
        let value = editor.state.read(cx).value().to_string();
        let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let enter = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.rename_custom_game(cx);
            }
        });
        self.name_editor = Some(NameEditor { id, state, editing, _enter: enter });
    }

    /// Asks for a program and adds it to the list.
    pub(super) fn choose_custom_game(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Add").into()),
        });
        cx.spawn(async move |view, cx| {
            // Cancelled, or the dialog could not open.
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = view.update(cx, |view: &mut Self, cx| view.add_custom_game(&path, None, cx));
        })
        .detach();
    }

    /// Adds the program at `path`, under `name` if it is known by a better one
    /// than its file's.
    pub(super) fn add_custom_game(&mut self, path: &std::path::Path, name: Option<&str>, cx: &mut Context<Self>) {
        match custom::entry_for(path, &self.games, cfg!(windows)) {
            Ok(mut entry) => {
                if let Some(name) = name.and_then(custom::clean_name) {
                    entry.name = name;
                }
                keep_icon(path, &entry.id);
                let mut entries = custom::load();
                entries.push(entry.clone());
                if !self.save_custom_games(&entries, cx) {
                    return;
                }
                self.games.push(entry.to_game());
                self.restart_game_watcher(cx);
                // Straight to its profile: that is why it was added.
                self.open_profile(&entry.id, cx);
            }
            Err(AddError::AlreadyListed(id)) => {
                self.show_toast(crate::i18n::tf("{name} is already in your list.", &[("name", &self.game_name(&id))]), false, cx);
                self.open_profile(&id, cx);
            }
            Err(AddError::NotAProgram) => {
                self.show_toast(
                    crate::i18n::t(if cfg!(windows) {
                        "Choose an .exe file."
                    } else {
                        "Choose an app."
                    }),
                    true,
                    cx,
                );
            }
        }
    }

    fn save_custom_games(&mut self, entries: &[custom::Entry], cx: &mut Context<Self>) -> bool {
        match custom::save(entries) {
            Ok(()) => true,
            Err(error) => {
                crate::logging::log(&format!("[games] could not save the custom list: {error}"));
                self.show_toast(crate::i18n::t("Couldn't save your games list."), true, cx);
                false
            }
        }
    }

    /// Push the updated list into the running-process watcher without
    /// restarting the install-scan loop.
    fn restart_game_watcher(&mut self, _cx: &mut Context<Self>) {
        if let Some(watcher) = &self._game_watcher {
            watcher.sync_catalog(self.games.clone());
        }
    }

    pub(super) fn open_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.profile_editor = Some(id.to_string());
        self.profile_device = None;
        self.profile_receiver = false;
        cx.notify();
    }

    pub(super) fn remove_custom_game(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut entries = custom::load();
        entries.retain(|entry| entry.id != id);
        if !self.save_custom_games(&entries, cx) {
            return;
        }
        // Put the mouse back first, as if the program had closed.
        self.on_game_closed(id, cx);
        self.games.retain(|game| game.id != id);
        if let Some(icon) = custom::icon_path(id) {
            let _ = std::fs::remove_file(icon);
        }
        self.profiles.remove_game(id);
        self.profiles.save();
        if self.profile_editor.as_deref() == Some(id) {
            self.profile_editor = None;
        }
        self.restart_game_watcher(cx);
        self.refresh_presence(cx);
        cx.notify();
    }

    fn rename_custom_game(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.name_editor else { return };
        let id = editor.id.clone();
        let Some(name) = custom::clean_name(&editor.state.read(cx).value()) else {
            self.show_toast(crate::i18n::t("Type a name first."), true, cx);
            return;
        };
        let mut entries = custom::load();
        let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) else { return };
        entry.name = name.clone();
        if !self.save_custom_games(&entries, cx) {
            return;
        }
        if let Some(game) = self.games.iter_mut().find(|game| game.id == id) {
            game.name = name;
        }
        if let Some(editor) = &mut self.name_editor {
            editor.editing = false;
        }
        self.restart_game_watcher(cx);
        self.refresh_presence(cx);
        self.show_toast(crate::i18n::t("Name saved."), false, cx);
    }

    /// Creates the name box when a custom entry's page opens (this needs the
    /// window, so it happens before drawing).
    pub(super) fn ensure_name_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .profile_editor
            .as_deref()
            .and_then(|id| self.games.iter().find(|g| g.id == id && g.custom));
        let Some(game) = open else {
            self.name_editor = None;
            return;
        };
        if self.name_editor.as_ref().is_some_and(|editor| editor.id == game.id) {
            return;
        }
        let (id, name) = (game.id.clone(), game.name.clone());
        let state = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let enter = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.rename_custom_game(cx);
            }
        });
        self.name_editor = Some(NameEditor { id, state, editing: false, _enter: enter });
    }

    /// Title row for the profile header: for custom entries, offers an inline
    /// Rename toggle so there is no separate Name card cluttering the page.
    pub(super) fn render_profile_title(&self, id: &str, name: String, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        if let Some(editor) = self.name_editor.as_ref().filter(|e| e.id == id) {
            if editor.editing {
                return h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(220.)).child(Input::new(&editor.state)))
                    .child(
                        Button::new("custom-rename-save")
                            .primary()
                            .compact()
                            .label(crate::i18n::t("Save"))
                            .on_click(cx.listener(|this, _, _, cx| this.rename_custom_game(cx))),
                    )
                    .child(
                        Button::new("custom-rename-cancel")
                            .compact()
                            .label(crate::i18n::t("Cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(editor) = &mut this.name_editor {
                                    editor.editing = false;
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element();
            }
            return h_flex()
                .gap_2()
                .items_center()
                .min_w_0()
                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(name))
                .child(
                    Button::new("custom-rename-open")
                        .compact()
                        .label(crate::i18n::t("Rename"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = &mut this.name_editor {
                                editor.editing = true;
                            }
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        div()
            .text_xl()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .truncate()
            .child(name)
            .into_any_element()
    }
}

/// Copies a program's icon next to the settings, so it stays when the program is
/// closed or the cache is cleared. A missing icon only means a letter tile.
fn keep_icon(program: &std::path::Path, id: &str) {
    let icon = crate::games::running_apps::icon_for(program);
    let (Some(from), Some(to)) = (icon, custom::icon_path(id)) else { return };
    let copied = to
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && std::fs::copy(from, &to).is_ok();
    if !copied {
        crate::logging::log("[games] could not keep an app icon");
    }
}
