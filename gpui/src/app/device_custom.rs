//! Custom names and artwork for connected devices.
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};

pub(super) struct DeviceNameEditor {
    key: String,
    state: Entity<InputState>,
    _enter: Subscription,
}

impl AppView {
    pub(super) fn rebind_device_name_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.device_name_editor.take() else {
            return;
        };
        let key = editor.key;
        let value = editor.state.read(cx).value().to_string();
        let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let enter = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_device_name(cx);
            }
        });
        self.device_name_editor = Some(DeviceNameEditor {
            key,
            state,
            _enter: enter,
        });
    }

    pub(super) fn ensure_device_name_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.devices.open.clone() else {
            self.device_name_editor = None;
            return;
        };
        if self
            .device_name_editor
            .as_ref()
            .is_some_and(|e| e.key == key)
        {
            return;
        }
        let Some(tile) = self.devices.tiles.iter().find(|t| t.key == key) else {
            return;
        };
        let value = tile.name.clone();
        let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let enter = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_device_name(cx);
            }
        });
        self.device_name_editor = Some(DeviceNameEditor {
            key,
            state,
            _enter: enter,
        });
    }

    fn save_device_name(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.device_name_editor else {
            return;
        };
        let key = editor.key.clone();
        let name = editor.state.read(cx).value().trim().to_string();
        if name.is_empty() || name.chars().count() > 60 {
            self.show_toast("Use a name from 1 to 60 characters.", true, cx);
            return;
        }
        self.settings
            .device_overrides
            .entry(key.clone())
            .or_default()
            .name = Some(name.clone());
        self.settings.save();
        if let Some(tile) = self.devices.tiles.iter_mut().find(|t| t.key == key) {
            tile.name = name;
        }
        self.refresh_presence(cx);
        self.refresh_tray_battery();
        self.show_toast("Device name saved.", false, cx);
        cx.notify();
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
            prompt: Some("Choose image".into()),
        });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(source) = paths.into_iter().next() else {
                return;
            };
            let fail = |view: &WeakEntity<Self>, cx: &mut AsyncApp, text: &str| {
                let text = text.to_string();
                let _ = view.update(cx, |this: &mut Self, cx| this.show_toast(text, true, cx));
            };
            let Some(ext) = source.extension().and_then(|e| e.to_str()).filter(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "bmp"
                )
            }) else {
                fail(&view, cx, "Pick a PNG, JPG, WebP or BMP image.");
                return;
            };
            if image::ImageReader::open(&source)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.into_dimensions().ok())
                .is_none()
            {
                fail(&view, cx, "That file isn't an image OpenMouse can read.");
                return;
            }
            let Some(root) =
                dirs::config_dir().map(|d| d.join("openmouse").join("device-art-overrides"))
            else {
                return;
            };
            if std::fs::create_dir_all(&root).is_err() {
                return;
            }
            // A new name per pick: GPUI caches images by path, so reusing one
            // would keep showing the previous picture until a restart.
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let filename = format!(
                "{}-{stamp}.{}",
                key.chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect::<String>(),
                ext.to_ascii_lowercase()
            );
            let target = root.join(filename);
            if std::fs::copy(source, &target).is_err() {
                fail(&view, cx, "Couldn't save the picture.");
                return;
            }
            let _ = view.update(cx, |this: &mut Self, cx| {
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
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_device_image(&mut self, key: &str, cx: &mut Context<Self>) {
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

    pub(super) fn render_device_custom_controls(
        &self,
        tile: &Tile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = tile.key.clone();
        let reset_name_key = key.clone();
        let image_key = key.clone();
        let reset_image_key = key.clone();
        let Some(editor) = self.device_name_editor.as_ref().filter(|e| e.key == key) else {
            return div().into_any_element();
        };
        let has_name = self
            .settings
            .device_overrides
            .get(&key)
            .is_some_and(|o| o.name.is_some());
        let has_image = self
            .settings
            .device_overrides
            .get(&key)
            .is_some_and(|o| o.image_path.is_some());
        h_flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(div().w(px(220.)).child(Input::new(&editor.state)))
            .child(
                Button::new("device-name-save")
                    .compact()
                    .label("Save name")
                    .on_click(cx.listener(|this, _, _, cx| this.save_device_name(cx))),
            )
            .when(has_name, |row| {
                row.child(
                    Button::new("device-name-reset")
                        .compact()
                        .label("Reset name")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.reset_device_name(&reset_name_key, cx)),
                        ),
                )
            })
            .child(
                Button::new("device-image-pick")
                    .compact()
                    .label(if has_image {
                        "Change picture"
                    } else {
                        "Choose picture"
                    })
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_device_image(image_key.clone(), cx)),
                    ),
            )
            .when(has_image, |row| {
                row.child(
                    Button::new("device-image-reset")
                        .compact()
                        .label("Reset picture")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.reset_device_image(&reset_image_key, cx)),
                        ),
                )
            })
            .into_any_element()
    }
}
