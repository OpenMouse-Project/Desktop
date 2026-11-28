//! Adding, renaming and removing the user's own games and apps (stored by
//! `crate::games::custom`).

use super::*;
use crate::games::custom::{self, AddError};
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// The name box of the custom entry whose profile page is open.
pub(super) struct NameEditor {
    id: String,
    state: Entity<InputState>,
    _enter: Subscription,
}

impl AppView {
    /// Asks for a program and adds it to the list.
    pub(super) fn choose_custom_game(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add".into()),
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
                self.show_toast(format!("{} is already in your list.", self.game_name(&id)), false, cx);
                self.open_profile(&id, cx);
            }
            Err(AddError::NotAProgram) => {
                let wanted = if cfg!(windows) { "an .exe file" } else { "an app" };
                self.show_toast(format!("Choose {wanted}."), true, cx);
            }
        }
    }

    fn save_custom_games(&mut self, entries: &[custom::Entry], cx: &mut Context<Self>) -> bool {
        match custom::save(entries) {
            Ok(()) => true,
            Err(error) => {
                crate::logging::log(&format!("[games] could not save the custom list: {error}"));
                self.show_toast("Couldn't save your games list.", true, cx);
                false
            }
        }
    }

    /// The watchers hold their own copy of the list. The new ones start from
    /// what is known now, so nothing already running looks newly started.
    fn restart_game_watcher(&mut self, cx: &mut Context<Self>) {
        if self._game_watcher.is_some() {
            self._game_watcher = Some(crate::game_watcher::GameWatcher::start(self.games.clone(), cx));
        }
    }

    pub(super) fn open_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        self.profile_editor = Some(id.to_string());
        self.profile_device = None;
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
            self.show_toast("Type a name first.", true, cx);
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
        self.restart_game_watcher(cx);
        self.refresh_presence(cx);
        self.show_toast("Name saved.", false, cx);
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
        self.name_editor = Some(NameEditor { id, state, _enter: enter });
    }

    /// The buttons under a profile: what to do with it, and for the user's own
    /// entries, removing them (kept apart on the right).
    pub(super) fn render_profile_actions(
        &self,
        actions: Vec<AnyElement>,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let custom = self.games.iter().any(|g| g.id == id && g.custom);
        if actions.is_empty() && !custom {
            return None;
        }
        let remove = custom.then(|| {
            let id = id.to_string();
            Button::new("custom-remove")
                .ghost()
                .label("Remove from list")
                .on_click(cx.listener(move |this, _, _, cx| this.ask_before_removing_game(&id, cx)))
        });
        Some(
            h_flex()
                .gap_2()
                .max_w(px(720.))
                .children(actions)
                .child(div().flex_1())
                .children(remove)
                .into_any_element(),
        )
    }

    /// Name and program, on a custom entry's profile page.
    pub(super) fn render_custom_details(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let game = self.games.iter().find(|g| g.id == id && g.custom)?;
        let editor = self.name_editor.as_ref().filter(|editor| editor.id == id)?;
        let muted = cx.theme().muted_foreground;
        let program = game.executables.first().cloned().unwrap_or_default();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .max_w(px(720.))
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Name"))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(Input::new(&editor.state)))
                        .child(
                            Button::new("custom-rename")
                                .compact()
                                .label("Save name")
                                .on_click(cx.listener(|this, _, _, cx| this.rename_custom_game(cx))),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("The profile applies while {program} is running.")),
                )
                .into_any_element(),
        )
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
