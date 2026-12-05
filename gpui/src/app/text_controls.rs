//! Controls that take typing: a name in a box, or a keyboard shortcut heard
//! from a key press.

use super::receiver_panel::combination;
use super::*;
use crate::hid::ControlSpec;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputState};
use serde_json::json;
use std::collections::HashMap;

const PICKED: &str = "picked";

/// What the boxes of the open device page hold, by `<device>/<control id>`.
#[derive(Default)]
pub(super) struct TextControls {
    /// A name box, and the value it was made with.
    pub(super) names: HashMap<String, (String, Entity<InputState>)>,
    pub(super) colours: HashMap<String, (String, Entity<ColorPickerState>, Subscription)>,
    /// Boxes that listen for a key press.
    pub(super) listening: HashMap<String, FocusHandle>,
    /// The press heard but not yet assigned.
    heard: Option<(String, String)>,
}

impl AppView {
    /// Makes the boxes the open page needs; rendering has no window to do it.
    pub(super) fn ensure_text_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.devices.open.is_none() && self.profile_editor.is_none() {
            return;
        }
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let TileStatus::Connected(r) = &tile.status else { return };
        let device = tile.key.as_str();
        let needs_work = r.tabs.controls().any(|c| {
            if c.kind != "text" && c.kind != "shortcut" && c.kind != "color" {
                return false;
            }
            let matches_key = |k: &String| {
                k.len() == device.len() + 1 + c.id.len()
                    && k.starts_with(device)
                    && k.as_bytes()[device.len()] == b'/'
                    && k.ends_with(&c.id)
            };
            if c.kind == "shortcut" {
                !self.text_controls.listening.keys().any(matches_key)
            } else if c.kind == "color" {
                let current = c.current.as_str().unwrap_or_default();
                !self
                    .text_controls
                    .colours
                    .iter()
                    .any(|(k, (made_with, _, _))| matches_key(k) && (made_with == PICKED || made_with.eq_ignore_ascii_case(current)))
            } else {
                let current = c.current.as_str().unwrap_or_default();
                !self
                    .text_controls
                    .names
                    .iter()
                    .any(|(k, (made_with, _))| matches_key(k) && made_with == current)
            }
        });
        if !needs_work {
            return;
        }
        let wanted: Vec<(String, String, String, String)> = r
            .tabs
            .controls()
            .filter(|c| c.kind == "text" || c.kind == "shortcut" || c.kind == "color")
            .map(|c| (format!("{}/{}", tile.key, c.id), c.id.clone(), c.kind.clone(), c.current.as_str().unwrap_or_default().to_string()))
            .collect();
        for (key, id, kind, current) in wanted {
            if kind == "color" {
                if let Some((made_with, state, _)) = self.text_controls.colours.get_mut(&key) {
                    if made_with != PICKED && !made_with.eq_ignore_ascii_case(&current) {
                        *made_with = current.clone();
                        let colour = super::controls::hex_color(&current);
                        state.update(cx, |s, cx| s.set_value(colour, window, cx));
                    }
                    continue;
                }
                let start = super::controls::hex_color(&current);
                let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(start));
                let held = key.clone();
                let changed = cx.subscribe(&state, move |this: &mut Self, _, event: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(colour)) = event else { return };
                    let rgb = Rgba::from(*colour);
                    let part = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                    let hex = format!("#{:02x}{:02x}{:02x}", part(rgb.r), part(rgb.g), part(rgb.b));
                    if let Some(entry) = this.text_controls.colours.get_mut(&held) {
                        entry.0 = PICKED.to_string();
                    }
                    this.set_control(id.clone(), json!(hex), cx);
                });
                self.text_controls.colours.insert(key, (current, state, changed));
            } else if kind == "shortcut" {
                self.text_controls.listening.entry(key).or_insert_with(|| cx.focus_handle());
            } else if self.text_controls.names.get(&key).is_none_or(|(made_with, _)| *made_with != current) {
                let value = current.clone();
                let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
                self.text_controls.names.insert(key, (current, state));
            }
        }
    }

    fn text_key(&self, c: &ControlSpec) -> Option<String> {
        self.devices.tiles.get(self.devices.selected).map(|t| format!("{}/{}", t.key, c.id))
    }

    /// A box and its Save button.
    pub(super) fn render_text_control(&self, c: &ControlSpec, cx: &mut Context<Self>) -> AnyElement {
        let Some((_, state)) = self.text_key(c).and_then(|k| self.text_controls.names.get(&k)) else {
            return div().into_any_element();
        };
        let state = state.clone();
        let (id, most) = (c.id.clone(), c.max.map(|m| m as usize));
        let save = Button::new(SharedString::from(format!("save-{id}"))).compact().label("Save").on_click(cx.listener({
            let state = state.clone();
            move |this, _, _, cx| {
                let text = state.read(cx).value().trim().to_string();
                if text.is_empty() {
                    this.show_toast("Type a name first.", true, cx);
                } else if most.is_some_and(|most| text.chars().count() > most) {
                    this.show_toast(format!("Use at most {} characters.", most.unwrap_or_default()), true, cx);
                } else {
                    this.set_control(id.clone(), json!(text), cx);
                }
            }
        }));
        h_flex().gap_2().items_center().child(div().w(px(220.)).child(Input::new(&state))).child(save).into_any_element()
    }

    pub(super) fn render_color_control(&self, c: &ControlSpec) -> AnyElement {
        match self.text_key(c).and_then(|k| self.text_controls.colours.get(&k)) {
            Some((_, state, _)) => ColorPicker::new(state).into_any_element(),
            None => div().into_any_element(),
        }
    }

    pub(super) fn save_control_file(&mut self, id: String, suggested: String, cx: &mut Context<Self>) {
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let (key, brand) = (tile.key.clone(), tile.brand.clone());
        let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
        let picked = cx.prompt_for_new_path(&dir, Some(&suggested));
        let service = self.hid_service();
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let outcome = match service.write(&key, &brand, &format!("control:{id}"), json!(null)).await {
                Ok(Ok(serde_json::Value::String(text))) => std::fs::write(&path, text).map_err(|_| "Couldn't write that file.".to_string()),
                Ok(Ok(_)) => Err("The keyboard sent nothing to save.".to_string()),
                Ok(Err(error)) => Err(error),
                Err(_) => Err("device runtime stopped".to_string()),
            };
            let _ = view.update(cx, |v: &mut Self, cx| match outcome {
                Ok(()) => v.show_toast("Saved the layout file.", false, cx),
                Err(error) => v.show_toast(error, true, cx),
            });
        })
        .detach();
    }

    pub(super) fn open_control_file(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(key) = self.devices.tiles.get(self.devices.selected).map(|t| t.key.clone()) else { return };
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Load".into()) });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let text = cx.background_executor().spawn(async move { std::fs::read_to_string(path) }).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                let same = v.devices.tiles.get(v.devices.selected).is_some_and(|t| t.key == key) && v.editing_profile().is_none();
                match text {
                    Ok(_) if !same => v.show_toast("The keyboard changed while the file was open. Nothing was loaded.", true, cx),
                    Ok(text) => v.set_control(id, json!(text), cx),
                    Err(_) => v.show_toast("Couldn't read that file.", true, cx),
                }
            });
        })
        .detach();
    }

    /// Picks 1–6 images or GIFs for a dongle screen (320×170), keeping GIFs
    /// verbatim and converting static images to big-endian RGB565.
    pub(super) fn open_control_image(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(key) = self.devices.tiles.get(self.devices.selected).map(|t| t.key.clone()) else { return };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Upload".into()),
        });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            if paths.is_empty() {
                return;
            }
            let encoded = cx
                .background_executor()
                .spawn(async move { encode_dongle_images(paths) })
                .await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                let same = v.devices.tiles.get(v.devices.selected).is_some_and(|t| t.key == key) && v.editing_profile().is_none();
                match encoded {
                    Ok(_) if !same => v.show_toast("The device changed while picking images. Nothing was uploaded.", true, cx),
                    Ok(images) => v.set_control(id, images, cx),
                    Err(err) => v.show_toast(err, true, cx),
                }
            });
        })
        .detach();
    }

    /// Click, press a key or combination, then Assign.
    pub(super) fn render_shortcut_control(&self, c: &ControlSpec, cx: &mut Context<Self>) -> AnyElement {
        let Some((key, handle)) = self.text_key(c).and_then(|k| self.text_controls.listening.get(&k).map(|h| (k, h.clone())))
        else {
            return div().into_any_element();
        };
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let heard = self.text_controls.heard.as_ref().filter(|(at, _)| *at == key).map(|(_, text)| text.clone());
        let shown = heard.as_deref().or(c.current.as_str()).unwrap_or("Click, then press keys").to_string();
        let focus = handle.clone();
        let boxed = div()
            .id(SharedString::from(format!("listen-{key}")))
            .track_focus(&handle)
            .w(px(220.))
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .focus(move |style| style.border_color(accent))
            .cursor_pointer()
            .text_sm()
            .text_color(if heard.is_some() { fg } else { muted })
            .child(shown)
            .on_click(cx.listener(move |_, _, window, cx| window.focus(&focus, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                // The press is the value, not a shortcut for the app.
                cx.stop_propagation();
                if let Some(text) = combination(&event.keystroke) {
                    this.text_controls.heard = Some((key.clone(), text));
                    cx.notify();
                }
            }));
        let id = c.id.clone();
        let assign = Button::new(SharedString::from(format!("assign-{id}")))
            .compact()
            .label("Assign")
            .disabled(heard.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some((_, text)) = this.text_controls.heard.take() {
                    this.set_control(id.clone(), json!(text), cx);
                }
            }));
        h_flex().gap_2().items_center().child(boxed).child(assign).into_any_element()
    }
}

fn encode_dongle_images(paths: Vec<std::path::PathBuf>) -> Result<serde_json::Value, String> {
    use std::io::Read;

    const MAX_SLOTS: usize = 6;
    const MAX_BYTES: usize = 13 * 1024 * 1024;
    const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
    const WIDTH: u32 = 320;
    const HEIGHT: u32 = 170;

    if paths.len() > MAX_SLOTS {
        return Err(format!("Pick at most {MAX_SLOTS} images (1 Main + up to 5 Random)."));
    }

    let mut total_bytes = 0usize;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let file = std::fs::File::open(&path).map_err(|_| format!("Couldn't open {}.", path.display()))?;
        let mut raw = Vec::new();
        file.take((MAX_INPUT_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| format!("Couldn't read {}.", path.display()))?;
        if raw.len() > MAX_INPUT_BYTES {
            return Err(format!("{} is too large (max 32 MB per file).", path.display()));
        }
        let is_gif = raw.len() >= 10 && (&raw[..6] == b"GIF87a" || &raw[..6] == b"GIF89a");
        let (width, height, format, payload) = if is_gif {
            let w = u16::from_le_bytes([raw[6], raw[7]]) as u32;
            let h = u16::from_le_bytes([raw[8], raw[9]]) as u32;
            (if w > 0 { w } else { WIDTH }, if h > 0 { h } else { HEIGHT }, "gif", raw)
        } else {
            let img = image::load_from_memory(&raw)
                .map_err(|_| format!("Couldn't decode {} as an image or GIF.", path.display()))?;
            // Crop to target aspect ratio before resizing so extreme aspect ratios
            // (e.g. 1x65535) never allocate a giant intermediate buffer.
            let (src_w, src_h) = (img.width().max(1), img.height().max(1));
            let (crop_w, crop_h) = if u64::from(src_w) * u64::from(HEIGHT) > u64::from(src_h) * u64::from(WIDTH) {
                (((u64::from(src_h) * u64::from(WIDTH)) / u64::from(HEIGHT)).max(1) as u32, src_h)
            } else {
                (src_w, ((u64::from(src_w) * u64::from(HEIGHT)) / u64::from(WIDTH)).max(1) as u32)
            };
            let cropped = img.crop_imm((src_w - crop_w) / 2, (src_h - crop_h) / 2, crop_w, crop_h);
            let resized = cropped.resize_exact(WIDTH, HEIGHT, image::imageops::FilterType::Lanczos3).to_rgb8();
            let mut rgb565 = Vec::with_capacity((WIDTH * HEIGHT * 2) as usize);
            for pixel in resized.pixels() {
                let [r, g, b] = pixel.0;
                let value = (((r as u16) & 0xf8) << 8) | (((g as u16) & 0xfc) << 3) | ((b as u16) >> 3);
                rgb565.push((value >> 8) as u8);
                rgb565.push((value & 0xff) as u8);
            }
            (WIDTH, HEIGHT, "rgb565", rgb565)
        };
        total_bytes += payload.len();
        if total_bytes > MAX_BYTES {
            return Err("Selected images exceed the dongle's 13 MB limit.".to_string());
        }
        out.push(json!({
            "width": width,
            "height": height,
            "format": format,
            "base64": base64_encode(&payload),
        }));
    }
    Ok(serde_json::Value::Array(out))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}
