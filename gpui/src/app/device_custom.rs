//! Custom names and artwork for connected devices.
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};

pub(super) struct DeviceNameEditor {
    key: String,
    state: Entity<InputState>,
    editing: bool,
    _events: Subscription,
}

impl AppView {
    fn new_device_name_editor(&mut self, key: String, value: String, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let events = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.save_device_name(cx);
            }
        });
        self.device_name_editor = Some(DeviceNameEditor { key, state, editing, _events: events });
    }

    pub(super) fn rebind_device_name_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.device_name_editor.take() else {
            return;
        };
        let value = editor.state.read(cx).value().to_string();
        self.new_device_name_editor(editor.key, value, editor.editing, window, cx);
    }

    pub(super) fn ensure_device_name_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.devices.open.clone() else {
            self.device_name_editor = None;
            return;
        };
        if self.device_name_editor.as_ref().is_some_and(|e| e.key == key) {
            return;
        }
        let Some(tile) = self.devices.tiles.iter().find(|t| t.key == key) else {
            return;
        };
        let value = tile.name.clone();
        self.new_device_name_editor(key, value, false, window, cx);
    }

    fn start_device_name_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.devices.open.clone() else {
            return;
        };
        let Some(tile) = self.devices.tiles.iter().find(|t| t.key == key) else {
            return;
        };
        let value = tile.name.clone();
        self.new_device_name_editor(key, value, true, window, cx);
        if let Some(editor) = &self.device_name_editor {
            editor.state.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn cancel_device_name_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.device_name_editor {
            editor.editing = false;
        }
        cx.notify();
    }

    fn save_device_name(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.device_name_editor.as_mut().filter(|e| e.editing) else {
            return;
        };
        editor.editing = false;
        let key = editor.key.clone();
        let name = editor.state.read(cx).value().trim().to_string();
        cx.notify();
        if name.is_empty() || name.chars().count() > 60 {
            self.show_toast("Use a name from 1 to 60 characters.", true, cx);
            return;
        }
        let Some(tile) = self.devices.tiles.iter().find(|t| t.key == key) else {
            return;
        };
        if name == tile.default_name {
            self.reset_device_name(&key, cx);
            return;
        }
        if name == tile.name {
            return;
        }
        self.settings.device_overrides.entry(key.clone()).or_default().name = Some(name.clone());
        self.settings.save();
        if let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) {
            tile.name = name;
        }
        self.refresh_presence(cx);
        self.refresh_tray_battery();
        self.show_toast("Device name saved.", false, cx);
    }

    pub(super) fn reset_device_name(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(override_) = self.settings.device_overrides.get_mut(key) {
            override_.name = None;
        }
        self.prune_device_override(key);
        self.settings.save();
        if let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) {
            tile.name = tile.default_name.clone();
        }
        self.device_name_editor = None;
        self.refresh_presence(cx);
        self.refresh_tray_battery();
        cx.notify();
    }

    fn prune_device_override(&mut self, key: &str) {
        if self
            .settings
            .device_overrides
            .get(key)
            .is_some_and(|o| o.name.is_none() && o.image_path.is_none())
        {
            self.settings.device_overrides.remove(key);
        }
    }

    pub(super) fn choose_device_image(&mut self, key: String, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Choose image").into()),
        });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(source) = paths.into_iter().next() else {
                return;
            };
            let Ok(generation) = view.update(cx, |this: &mut Self, _| this.bump_device_image_import(&key)) else {
                return;
            };
            let import_key = key.clone();
            let imported = cx
                .background_executor()
                .spawn(async move {
                    let ext = source
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp"))
                        .ok_or("Pick a PNG, JPG, WebP or BMP image.")?;
                    image::ImageReader::open(&source)
                        .ok()
                        .and_then(|r| r.with_guessed_format().ok())
                        .and_then(|r| r.into_dimensions().ok())
                        .ok_or("That file isn't an image OpenMouse can read.")?;
                    let root = dirs::config_dir()
                        .map(|d| d.join("openmouse").join("device-art-overrides"))
                        .ok_or("Couldn't save the picture.")?;
                    std::fs::create_dir_all(&root).map_err(|_| "Couldn't save the picture.")?;
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis());
                    let safe_key: String = import_key
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    let target = root.join(format!("{safe_key}-{stamp}.{ext}"));
                    std::fs::copy(&source, &target).map_err(|_| "Couldn't save the picture.")?;
                    Ok::<_, &str>(target)
                })
                .await;
            let target = match imported {
                Ok(target) => target,
                Err(text) => {
                    let _ = view.update(cx, |this: &mut Self, cx| this.show_toast(text, true, cx));
                    return;
                }
            };
            let _ = view.update(cx, |this: &mut Self, cx| {
                if this.device_image_imports.get(&key) != Some(&generation) {
                    let _ = std::fs::remove_file(&target);
                    return;
                }
                let old = this
                    .settings
                    .device_overrides
                    .get(&key)
                    .and_then(|o| o.image_path.clone());
                if let Some(old) = old {
                    if old != target.to_string_lossy() {
                        let _ = std::fs::remove_file(old);
                    }
                }
                this.settings
                    .device_overrides
                    .entry(key.clone())
                    .or_default()
                    .image_path = Some(target.to_string_lossy().into_owned());
                this.settings.save();
                if let Some(tile) = this.devices.tiles.iter_mut().find(|t| t.key == key) {
                    tile.art = Some(LoadedArt {
                        path: target.clone(),
                        placement: None,
                    });
                }
                this.notify_plugins();
                cx.notify();
            });
        })
        .detach();
    }

    fn bump_device_image_import(&mut self, key: &str) -> u64 {
        let generation = self.device_image_imports.entry(key.to_string()).or_default();
        *generation += 1;
        *generation
    }

    pub(super) fn reset_device_image(&mut self, key: &str, cx: &mut Context<Self>) {
        self.bump_device_image_import(key);
        if let Some(override_) = self.settings.device_overrides.get_mut(key) {
            if let Some(path) = override_.image_path.take() {
                let _ = std::fs::remove_file(path);
            }
        }
        self.prune_device_override(key);
        self.settings.save();
        if let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) {
            tile.art = None;
        }
        self.scan_devices(cx);
    }

    pub(super) fn render_device_name(&self, tile: &Tile, cx: &mut Context<Self>) -> AnyElement {
        if let Some(editor) = self.device_name_editor.as_ref().filter(|e| e.key == tile.key && e.editing) {
            return div()
                .w(px(260.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.save_device_name(cx)))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_device_name_edit(cx);
                    }
                }))
                .child(Input::new(&editor.state))
                .into_any_element();
        }
        let has_name = self.settings.device_overrides.get(&tile.key).is_some_and(|o| o.name.is_some());
        let reset_key = tile.key.clone();
        h_flex()
            .group("device-name")
            .gap_1()
            .items_center()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(if tile.name.is_empty() { crate::i18n::t("Unknown device").to_string() } else { tile.name.clone() }),
            )
            .child(
                h_flex()
                    .opacity(0.)
                    .group_hover("device-name", |style| style.opacity(1.))
                    .child(
                        Button::new("device-name-edit")
                            .ghost()
                            .compact()
                            .icon(IconName::Pencil)
                            .tooltip(crate::i18n::t("Rename"))
                            .accessibility_label(crate::i18n::t("Rename device"))
                            .on_click(cx.listener(|this, _, window, cx| this.start_device_name_edit(window, cx))),
                    )
                    .when(has_name, |row| {
                        row.child(
                            Button::new("device-name-reset")
                                .ghost()
                                .compact()
                                .icon(IconName::RotateCcw)
                                .tooltip(crate::i18n::t("Reset name"))
                                .accessibility_label(crate::i18n::t("Reset name"))
                                .on_click(cx.listener(move |this, _, _, cx| this.reset_device_name(&reset_key, cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_device_art_editable(&self, tile: &Tile, side: f32, zoom: f32, cx: &mut Context<Self>) -> AnyElement {
        let has_image = self.settings.device_overrides.get(&tile.key).is_some_and(|o| o.image_path.is_some());
        let pick_key = tile.key.clone();
        let reset_key = tile.key.clone();
        div()
            .id("device-art")
            .group("device-art")
            .relative()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.choose_device_image(pick_key.clone(), cx)))
            .child(self.device_art(tile, side, zoom))
            .child(
                div().flex().flex_col()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_xl()
                    .bg(Hsla { a: 0.55, ..cx.theme().background })
                    .text_color(cx.theme().foreground)
                    .text_sm()
                    .opacity(0.)
                    .group_hover("device-art", |style| style.opacity(1.))
                    .child(Icon::new(IconName::Image).size(px(32.)))
                    .child(crate::i18n::t("Change picture")),
            )
            .child(
                h_flex()
                    .absolute()
                    .top_2()
                    .right_2()
                    .gap_1()
                    .opacity(0.)
                    .group_hover("device-art", |style| style.opacity(1.))
                    .when(has_image, |row| {
                        row.child(
                            Button::new("device-image-reset")
                                .ghost()
                                .compact()
                                .icon(IconName::RotateCcw)
                                .tooltip(crate::i18n::t("Reset picture"))
                                .accessibility_label(crate::i18n::t("Reset picture"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.reset_device_image(&reset_key, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
