//! Controls that take typing: a name in a box, or a keyboard shortcut heard
//! from a key press.

use super::receiver_panel::combination;
use super::*;
use crate::hid::ControlSpec;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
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
    /// Staged dongle visual slots (0 = Main, 1..6 = Random 1..5), by `<device>/<control id>`.
    pub(super) image_slots: HashMap<String, [Option<std::path::PathBuf>; 6]>,
    /// Editable numeric DPI inputs for stage X/Y sliders, by `<device>/<control id>`.
    pub(super) dpi_inputs: HashMap<String, (String, Entity<InputState>, Subscription)>,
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
        let profile_controls = self
            .editing_profile()
            .and_then(|(gid, dev)| self.profile_for(&gid, &dev))
            .map(|p| p.controls);
        let needs_work = r.tabs.controls().any(|c| {
            let is_stage_dpi = c.id.starts_with("perf.stage.x.") || c.id.starts_with("perf.stage.y.");
            if c.kind != "text" && c.kind != "shortcut" && c.kind != "color" && !is_stage_dpi {
                return false;
            }
            let matches_key = |k: &String| {
                k.len() == device.len() + 1 + c.id.len()
                    && k.starts_with(device)
                    && k.as_bytes()[device.len()] == b'/'
                    && k.ends_with(&c.id)
            };
            if is_stage_dpi {
                let live_val = self
                    .slider_live
                    .get(&format!("{device}/{}", c.id))
                    .copied()
                    .or_else(|| profile_controls.as_ref().and_then(|pc| pc.get(&c.id).and_then(|v| v.as_f64())))
                    .or(c.current.as_f64())
                    .unwrap_or(0.0);
                let current = format!("{live_val:.0}");
                !self.text_controls.dpi_inputs.iter().any(|(k, (made_with, _, _))| matches_key(k) && *made_with == current)
            } else if c.kind == "shortcut" {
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
        let stage_specs: Vec<_> = r
            .tabs
            .controls()
            .filter(|c| c.id.starts_with("perf.stage.x.") || c.id.starts_with("perf.stage.y."))
            .map(|c| {
                let live = self
                    .slider_live
                    .get(&format!("{device}/{}", c.id))
                    .copied()
                    .or_else(|| profile_controls.as_ref().and_then(|pc| pc.get(&c.id).and_then(|v| v.as_f64())))
                    .or(c.current.as_f64())
                    .unwrap_or(c.min.unwrap_or(0.0));
                (c.id.clone(), format!("{live:.0}"), c.min.unwrap_or(0.0), c.max.unwrap_or(f64::MAX), c.step.unwrap_or(1.0))
            })
            .collect();
        for (id, current, least, most, step) in stage_specs {
            let key = format!("{device}/{id}");
            if self.text_controls.dpi_inputs.get(&key).is_some_and(|(made_with, _, _)| *made_with == current) {
                continue;
            }
            let value = current.clone();
            let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
            let live_key = key.clone();
            let id_sub = id.clone();
            let current_for_sub = current.clone();
            let page = self.shown_page();
            let sub = cx.subscribe_in(&state, window, move |this: &mut Self, state, event: &InputEvent, window, cx| {
                let done = match event {
                    InputEvent::PressEnter { .. } => true,
                    InputEvent::Blur => window.is_window_active(),
                    _ => false,
                };
                if done && this.shown_page() == page {
                    let raw = state.read(cx).value().trim().to_string();
                    if raw == current_for_sub {
                        return;
                    }
                    let parsed = raw.parse::<f64>().ok().filter(|v| v.is_finite());
                    if let Some(val) = parsed {
                        let clamped = val.clamp(least, most);
                        let snapped = this
                            .dpi_bounds()
                            .and_then(|b| b.snap(clamped, None))
                            .unwrap_or_else(|| ((clamped / step).round() * step).clamp(least, most));
                        let snapped_str = format!("{snapped:.0}");
                        if snapped_str == current_for_sub {
                            state.update(cx, |s, cx| s.set_value(current_for_sub.clone(), window, cx));
                            return;
                        }
                        *this.slider_seqs.entry(live_key.clone()).or_insert(0) += 1;
                        this.slider_live.insert(live_key.clone(), snapped);
                        if let Some(slider) = this.control_sliders.get(&live_key).cloned() {
                            slider.update(cx, |s, cx| s.set_value(snapped as f32, window, cx));
                        }
                        this.set_control(id_sub.clone(), json!(snapped), cx);
                    } else {
                        state.update(cx, |s, cx| s.set_value(current_for_sub.clone(), window, cx));
                    }
                }
            });
            self.text_controls.dpi_inputs.insert(key, (current, state, sub));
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
        let (id, most, optional) = (c.id.clone(), c.max.map(|m| m as usize), c.optional);
        let save = Button::new(SharedString::from(format!("save-{id}"))).compact().label(crate::i18n::t("Save")).on_click(cx.listener({
            let state = state.clone();
            move |this, _, _, cx| {
                let text = state.read(cx).value().trim().to_string();
                if text.is_empty() && !optional {
                    this.show_toast("Type a name first.", true, cx);
                } else if most.is_some_and(|most| text.chars().count() > most) {
                    this.show_toast(crate::i18n::tf("Use at most {n} characters.", &[("n", &most.unwrap_or_default().to_string())]), true, cx);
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
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(crate::i18n::t("Load").into()) });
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

    /// Picks one image or GIF for a specific dongle screen slot (0 = Main, 1..5 = Random).
    pub(super) fn pick_dongle_slot(&mut self, slot_key: String, slot: usize, cx: &mut Context<Self>) {
        if slot >= 6 {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Select image or GIF").into()),
        });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(path) = paths.drain(..).next() else { return };
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.text_controls.image_slots.entry(slot_key).or_default()[slot] = Some(path);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn clear_dongle_slot(&mut self, slot_key: &str, slot: usize, cx: &mut Context<Self>) {
        if let Some(slots) = self.text_controls.image_slots.get_mut(slot_key) {
            if slot < slots.len() {
                slots[slot] = None;
                cx.notify();
            }
        }
    }

    /// Encodes and uploads the staged Main + Random dongle slots in order.
    pub(super) fn upload_dongle_slots(&mut self, id: String, slot_key: String, cx: &mut Context<Self>) {
        let Some(key) = self.devices.tiles.get(self.devices.selected).map(|t| t.key.clone()) else { return };
        let slots = self.text_controls.image_slots.get(&slot_key).cloned().unwrap_or_default();
        if slots[0].is_none() {
            self.show_toast("Pick a Main image or GIF first.", true, cx);
            return;
        }
        let paths: Vec<std::path::PathBuf> = slots.into_iter().flatten().collect();
        let count = paths.len();
        self.show_toast(
            if count == 1 { crate::i18n::tf("Encoding and uploading {count} visual to dongle…", &[("count", &count.to_string())]) } else { crate::i18n::tf("Encoding and uploading {count} visuals to dongle…", &[("count", &count.to_string())]) },
            false,
            cx,
        );
        cx.spawn(async move |view, cx| {
            let encoded = cx
                .background_executor()
                .spawn(async move { encode_dongle_images(paths) })
                .await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                let same = v.devices.tiles.get(v.devices.selected).is_some_and(|t| t.key == key) && v.editing_profile().is_none();
                match encoded {
                    Ok(_) if !same => v.show_toast("The device changed while encoding images. Nothing was uploaded.", true, cx),
                    Ok(images) => v.set_control(id, images, cx),
                    Err(err) => v.show_toast(err, true, cx),
                }
            });
        })
        .detach();
    }

    /// Renders the 1 Main + 5 Random visual slot picker for `openImage` controls.
    pub(super) fn render_dongle_slots(&self, c: &ControlSpec, disabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(slot_key) = self.text_key(c) else {
            return div().into_any_element();
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = Hsla { a: 0.4, ..cx.theme().border };
        let slots = self.text_controls.image_slots.get(&slot_key);
        let mut list = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(border);

        for slot in 0..6 {
            let title = if slot == 0 { crate::i18n::t("Main").to_string() } else { crate::i18n::tf("Random {slot}", &[("slot", &slot.to_string())]) };
            let picked = slots.and_then(|s| s[slot].as_ref());
            let file_label = picked
                .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                .unwrap_or_else(|| crate::i18n::t(if slot == 0 { "Required" } else { "Optional" }).to_string());
            let has_file = picked.is_some();
            let preview = div()
                .w(px(64.))
                .h(px(34.))
                .flex_none()
                .rounded_sm()
                .overflow_hidden()
                .border_1()
                .border_color(border)
                .bg(Hsla { a: 0.35, ..cx.theme().background })
                .flex()
                .items_center()
                .justify_center()
                .children(picked.map(|path| {
                    img(path.clone())
                        .w_full()
                        .h_full()
                        .object_fit(ObjectFit::Cover)
                }));
            let pick_key = slot_key.clone();
            let clear_key = slot_key.clone();
            let row = h_flex()
                .justify_between()
                .items_center()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .child(preview)
                        .child(
                            div()
                                .w(px(68.))
                                .text_xs()
                                .font_weight(if slot == 0 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(if slot == 0 { fg } else { muted })
                                .child(title),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(if has_file { fg } else { muted })
                                .child(file_label),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .children(has_file.then(|| {
                            Button::new(SharedString::from(format!("clear-img-{slot_key}-{slot}")))
                                .compact()
                                .ghost()
                                .label(crate::i18n::t("Clear"))
                                .disabled(disabled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.clear_dongle_slot(&clear_key, slot, cx);
                                }))
                        }))
                        .child(
                            Button::new(SharedString::from(format!("pick-img-{slot_key}-{slot}")))
                                .compact()
                                .label(crate::i18n::t(if has_file { "Change" } else { "Pick" }))
                                .disabled(disabled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick_dongle_slot(pick_key.clone(), slot, cx);
                                })),
                        ),
                );
            list = list.child(row);
        }
        list.into_any_element()
    }

    /// Click, press a key or combination, then Assign.
    pub(super) fn render_shortcut_control(&self, c: &ControlSpec, cx: &mut Context<Self>) -> AnyElement {
        let Some((key, handle)) = self.text_key(c).and_then(|k| self.text_controls.listening.get(&k).map(|h| (k, h.clone())))
        else {
            return div().into_any_element();
        };
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let heard = self.text_controls.heard.as_ref().filter(|(at, _)| *at == key).map(|(_, text)| text.clone());
        let shown = heard.as_deref().or(c.current.as_str()).map(|s| crate::i18n::lookup(s).map(str::to_string).unwrap_or_else(|| crate::macro_runner::keymap::shortcut_label(s))).unwrap_or_else(|| crate::i18n::t("Click, then press keys").to_string());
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
            .label(crate::i18n::t("Assign"))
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
        return Err(crate::i18n::tf("Pick at most {n} images (1 Main + up to 5 Random).", &[("n", &MAX_SLOTS.to_string())]));
    }

    let mut total_bytes = 0usize;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let file = std::fs::File::open(&path).map_err(|_| crate::i18n::tf("Couldn't open {path}.", &[("path", &path.display().to_string())]))?;
        let mut raw = Vec::new();
        file.take((MAX_INPUT_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| crate::i18n::tf("Couldn't read {path}.", &[("path", &path.display().to_string())]))?;
        if raw.len() > MAX_INPUT_BYTES {
            return Err(crate::i18n::tf("{path} is too large (max 32 MB per file).", &[("path", &path.display().to_string())]));
        }
        let is_gif = raw.len() >= 10 && (&raw[..6] == b"GIF87a" || &raw[..6] == b"GIF89a");
        let (width, height, format, payload) = if is_gif {
            let w = u16::from_le_bytes([raw[6], raw[7]]) as u32;
            let h = u16::from_le_bytes([raw[8], raw[9]]) as u32;
            if w > 0 && h > 0 && w <= WIDTH && h <= HEIGHT {
                (w, h, "gif", raw)
            } else {
                let resized_gif = resize_gif_to_dongle(&raw, WIDTH, HEIGHT)
                    .map_err(|e| crate::i18n::tf("Couldn't resize GIF {path}: {error}", &[("path", &path.display().to_string()), ("error", &e.to_string())]))?;
                (WIDTH, HEIGHT, "gif", resized_gif)
            }
        } else {
            let img = image::load_from_memory(&raw)
                .map_err(|_| crate::i18n::tf("Couldn't decode {path} as an image or GIF.", &[("path", &path.display().to_string())]))?;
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

fn resize_gif_to_dongle(raw: &[u8], target_w: u32, target_h: u32) -> Result<Vec<u8>, String> {
    use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
    use image::AnimationDecoder;
    use std::io::Cursor;

    let decoder = GifDecoder::new(Cursor::new(raw)).map_err(|e| e.to_string())?;
    let frames = decoder.into_frames().collect_frames().map_err(|e| e.to_string())?;
    if frames.is_empty() {
        return Err("GIF has no frames".into());
    }
    let mut out_frames = Vec::with_capacity(frames.len());
    for frame in frames {
        let delay = frame.delay();
        let rgba = frame.into_buffer();
        let (src_w, src_h) = (rgba.width().max(1), rgba.height().max(1));
        let (crop_w, crop_h) = if u64::from(src_w) * u64::from(target_h) > u64::from(src_h) * u64::from(target_w) {
            (((u64::from(src_h) * u64::from(target_w)) / u64::from(target_h)).max(1) as u32, src_h)
        } else {
            (src_w, ((u64::from(src_w) * u64::from(target_h)) / u64::from(target_w)).max(1) as u32)
        };
        let cropped = image::imageops::crop_imm(&rgba, (src_w - crop_w) / 2, (src_h - crop_h) / 2, crop_w, crop_h).to_image();
        let resized = image::imageops::resize(&cropped, target_w, target_h, image::imageops::FilterType::Triangle);
        out_frames.push(image::Frame::from_parts(resized, 0, 0, delay));
    }
    let mut buf = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut buf, 10);
        encoder.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        encoder.encode_frames(out_frames).map_err(|e| e.to_string())?;
    }
    Ok(buf)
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

#[cfg(test)]
mod tests {
    use super::resize_gif_to_dongle;
    use image::codecs::gif::{GifDecoder, GifEncoder};
    use image::{AnimationDecoder, Delay, Frame, Rgba, RgbaImage};
    use std::io::Cursor;

    #[test]
    fn oversized_gif_is_cropped_and_resized_to_dongle_dimensions() {
        let mut src = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut src);
            let f1 = Frame::from_parts(RgbaImage::from_pixel(640, 480, Rgba([255, 0, 0, 255])), 0, 0, Delay::from_numer_denom_ms(100, 1));
            let f2 = Frame::from_parts(RgbaImage::from_pixel(640, 480, Rgba([0, 0, 255, 255])), 0, 0, Delay::from_numer_denom_ms(100, 1));
            enc.encode_frames([f1, f2]).unwrap();
        }
        let out = resize_gif_to_dongle(&src, 320, 170).unwrap();
        assert_eq!(&out[..6], b"GIF89a");
        assert_eq!(u16::from_le_bytes([out[6], out[7]]), 320);
        assert_eq!(u16::from_le_bytes([out[8], out[9]]), 170);
        let decoded = GifDecoder::new(Cursor::new(&out)).unwrap().into_frames().collect_frames().unwrap();
        assert_eq!(decoded.len(), 2);
    }
}
