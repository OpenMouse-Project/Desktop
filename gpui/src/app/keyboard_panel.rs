//! A keyboard's actuation, key and lighting tabs: the board drawn from its own
//! layout, with the settings of what is selected under it. The data and every
//! change come from `js/keyboard-wuque.ts`.

use super::*;
use super::widgets::panel;
use serde::Deserialize;
use serde_json::{json, Value};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use std::collections::{BTreeMap, BTreeSet};

/// The colour painted on keys until another is picked.
const WHITE: [u8; 3] = [255, 255, 255];

/// Height of one row of keys.
const KEY_H: f32 = 44.0;

/// One actuation setting: its name in the data, on screen, and its range in mm.
const FIELDS: [(&str, &str, &str, f64, f64); 5] = [
    ("travel", "Actuation point", "How far a key goes down before it registers.", 0.1, 4.0),
    ("rtPress", "Rapid trigger: press", "How far back down it registers again.", 0.1, 2.0),
    ("rtRelease", "Rapid trigger: release", "How far up it lets go.", 0.1, 2.0),
    ("deadPress", "Top dead zone", "Travel ignored at the top.", 0.0, 3.9),
    ("deadRelease", "Bottom dead zone", "Travel ignored at the bottom.", 0.0, 3.9),
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Key {
    row: u8,
    col: u8,
    /// Position and width, in widths of an ordinary key.
    x: f32,
    y: f32,
    w: f32,
    h: Option<f32>,
    code: u32,
    label: String,
    /// What the key does as the board ships.
    standard: u32,
    #[serde(rename = "standardLabel")]
    standard_label: String,
    /// Millimetres, by the names in `FIELDS`.
    actuation: Option<BTreeMap<String, f64>>,
    /// The key's own backlight colour, where the keyboard has one.
    colour: Option<[u8; 3]>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Choice {
    code: u32,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Category {
    name: String,
    keys: Vec<Choice>,
}

/// One way a key can trigger (off, quick trigger, ...), where a board has them.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct TriggerMode {
    value: u32,
    label: String,
}

/// One actuation setting a board offers, with its range in mm.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Field {
    id: String,
    name: String,
    hint: String,
    min: f64,
    max: f64,
    #[serde(default)]
    step: Option<f64>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    reset: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Board {
    layer: u8,
    layers: u8,
    width: f32,
    keys: Vec<Key>,
    categories: Vec<Category>,
    /// The settings and ranges this board has; the Wuque Studio ones when empty.
    #[serde(default)]
    fields: Vec<Field>,
    /// What the layers are called; "Layer N" where a board does not say.
    #[serde(default, rename = "layerNames")]
    layer_names: Vec<String>,
    /// How a key can trigger; a key's own is the "mode" among its settings.
    #[serde(default)]
    modes: Vec<TriggerMode>,
    /// Changes are in the keyboard as soon as they are made, so nothing needs saving.
    #[serde(default)]
    stored: bool,
    #[serde(default)]
    compose: bool,
    #[serde(default, rename = "modeTitle")]
    mode_title: Option<String>,
    #[serde(default, rename = "modeHint")]
    mode_hint: Option<String>,
    #[serde(default, rename = "coloursUnknown")]
    colours_unknown: bool,
}

impl Board {
    fn fields(&self) -> Vec<Field> {
        if !self.fields.is_empty() {
            return self.fields.clone();
        }
        FIELDS
            .iter()
            .map(|&(id, name, hint, min, max)| Field { id: id.into(), name: name.into(), hint: hint.into(), min, max, step: None, unit: None, reset: None })
            .collect()
    }

    fn travel_digits(&self) -> usize {
        let step = self.fields.iter().find(|field| field.id == "travel").and_then(|field| field.step);
        places(step.filter(|step| *step > 0.0).unwrap_or(0.01)).max(2)
    }

    fn colours_note(&self) -> Option<&'static str> {
        self.colours_unknown.then(|| crate::i18n::t(COLOURS_UNKNOWN))
    }
}

const COLOURS_UNKNOWN: &str = "The app does not know the key colours this keyboard has now. If you colour one key, all other keys lose theirs.";

/// One backlight effect a keyboard offers, with the settings it responds to.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Effect {
    value: u32,
    name: String,
    speed: bool,
    colour: bool,
    /// What the keyboard's directions are called, when it has them (e.g. 2 or 4).
    #[serde(default)]
    directions: Option<Vec<String>>,
}

/// The backlight. Wuque Studio boards choose a colour from a palette and name
/// their effects by number; MCHOSE boards list their effects (`effects`) and
/// take any colour (`rgb`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub(super) struct Lights {
    on: bool,
    effect: u32,
    brightness: u32,
    speed: u32,
    colour: u32,
    palette: Vec<[u8; 3]>,
    effects: Vec<Effect>,
    #[serde(rename = "speedMax")]
    speed_max: u32,
    direction: u32,
    /// Cycle through colours instead of using `rgb`.
    rainbow: bool,
    rgb: Option<[u8; 3]>,
}

impl Default for Lights {
    fn default() -> Self {
        Lights {
            on: true,
            effect: 0,
            brightness: 0,
            speed: 0,
            colour: 0,
            palette: Vec::new(),
            effects: Vec::new(),
            speed_max: 100,
            direction: 0,
            rainbow: false,
            rgb: None,
        }
    }
}

#[derive(Default)]
pub(super) struct KeyboardPanel {
    board: Option<Board>,
    lights: Option<Lights>,
    /// Selected keys, by matrix row and column.
    selected: BTreeSet<(u8, u8)>,
    /// Actuation values chosen but not yet written.
    draft: BTreeMap<String, f64>,
    /// The group of assignable keys on show.
    category: usize,
    busy: bool,
    error: Option<String>,
    /// Error from a failed `setKeyColours` write kept visible across its automatic reload reads.
    recovery_error: Option<String>,
    /// Counts openings, so a late answer for another page is dropped.
    round: u64,
    /// The colour picker of a keyboard that takes any colour.
    colour: Option<(Entity<ColorPickerState>, Subscription)>,
    /// Every key's own colour, for keyboards that colour keys one by one.
    colours: Option<Board>,
    /// The colour the next "paint" puts on keys (white until one is picked),
    /// and the picker that chooses it.
    paint: Option<[u8; 3]>,
    paint_picker: Option<(Entity<ColorPickerState>, Subscription)>,
    pending_rgb: Option<[u8; 3]>,
    via_definition: bool,
    hold_layer: Option<u8>,
    hold_mods: u8,
    keycode: Option<(Entity<InputState>, Subscription)>,
}

const HOLD_MODS: [(u8, &str); 4] = [(0x01, "Ctrl"), (0x02, "Shift"), (0x04, "Alt"), (0x08, "Win")];
const HOLD_RIGHT: u8 = 0x10;

fn hold_args(layer: Option<u8>, mods: u8) -> Option<Value> {
    match layer {
        Some(layer) => Some(json!({ "layer": layer })),
        None if mods & 0x0f != 0 => Some(json!({ "mods": mods })),
        None => None,
    }
}

impl KeyboardPanel {
    pub(super) fn reset(&mut self) {
        *self = KeyboardPanel { round: self.round + 1, ..Default::default() };
    }

    pub(super) fn drop_board(&mut self) {
        self.board = None;
        self.busy = false;
        self.round += 1;
    }

    pub(super) fn forget_device_data(&mut self) {
        self.board = None;
        self.lights = None;
        self.colours = None;
        self.colour = None;
        self.pending_rgb = None;
        self.recovery_error = None;
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
        self.draft.clear();
        self.error = None;
        self.recovery_error = None;
    }

    /// The value the selected keys share for a setting; none if they differ.
    fn shared(&self, field: &str) -> Option<f64> {
        let board = self.board.as_ref()?;
        let mut values = board
            .keys
            .iter()
            .filter(|k| self.selected.contains(&(k.row, k.col)))
            .map(|k| k.actuation.as_ref().and_then(|a| a.get(field)).copied());
        let first = values.next()??;
        values.all(|v| v.is_some_and(|v| (v - first).abs() < 0.0005)).then_some(first)
    }
}

/// An 8-bit colour as the picker holds it.
fn rgb_hsla([r, g, b]: [u8; 3]) -> Hsla {
    Hsla::from(Rgba { r: f32::from(r) / 255.0, g: f32::from(g) / 255.0, b: f32::from(b) / 255.0, a: 1.0 })
}

/// A picked colour in 8-bit channels.
fn hsla_rgb(colour: Hsla) -> [u8; 3] {
    let rgb = Rgba::from(colour);
    let part = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    [part(rgb.r), part(rgb.g), part(rgb.b)]
}

/// A step from `from`, kept in range and on whole multiples of `fine`.
fn nudged(from: f64, by: f64, fine: f64, min: f64, max: f64) -> f64 {
    let snapped = ((from + by) / fine).round() * fine;
    ((snapped * 1e6).round() / 1e6).clamp(min, max)
}

/// A step size as written on its button, without trailing zeros.
fn step_text(by: f64) -> String {
    let text = format!("{:.*}", places(by).min(3), by);
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

fn key_label(text: String) -> Div {
    div().max_w_full().flex_shrink_0().text_center().line_clamp(2).text_ellipsis().text_xs().font_weight(FontWeight::MEDIUM).child(text)
}

fn key_caption(text: String) -> Div {
    div().max_w_full().flex_shrink_0().truncate().text_size(px(9.)).child(text)
}

/// Decimal places that show a value on `fine` steps: none for whole steps, else at least two.
fn places(fine: f64) -> usize {
    if fine >= 1.0 {
        0
    } else {
        (-fine.log10()).ceil().max(2.0) as usize
    }
}

impl AppView {
    /// Runs one keyboard operation for the open page and hands its answer to
    /// `apply`. One at a time.
    fn keyboard_run(
        &mut self,
        op: &'static str,
        args: Value,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, Value, &mut Context<Self>) -> Result<(), String> + 'static,
    ) {
        let Some(key) = self.devices.open.clone() else { return };
        if self.keyboard.busy {
            return;
        }
        let recovering = self.keyboard.recovery_error.is_some() && matches!(op, "lighting" | "keyColours");
        if !recovering {
            self.keyboard.recovery_error = None;
        }
        self.keyboard.busy = true;
        self.keyboard.error = if recovering { self.keyboard.recovery_error.clone() } else { None };
        let round = self.keyboard.round;
        let service = self.hid_service();
        cx.notify();
        cx.spawn(async move |view, cx| {
            let answer = service.keyboard(&key, op, args).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.keyboard.round != round {
                    return;
                }
                v.keyboard.busy = false;
                let result = match answer {
                    Ok(Ok(value)) => apply(v, value, cx),
                    Ok(Err(error)) => Err(error),
                    Err(_) => Err("device runtime stopped".to_string()),
                };
                if let Err(error) = result {
                    let write_error = if recovering { v.keyboard.recovery_error.take() } else { None };
                    if !recovering {
                        v.keyboard.recovery_error = None;
                    }
                    match op {
                        "setActuation" => {
                            if let Some(layer) = v.keyboard.board.as_ref().map(|b| b.layer) {
                                v.load_layer(layer, cx);
                            }
                        }
                        // The per-key colour write can succeed before the follow-up read
                        // fails, so the cached colours and lighting may be stale. Reload both.
                        "setKeyColours" => {
                            v.keyboard.lights = None;
                            v.keyboard.colours = None;
                            v.keyboard.recovery_error = Some(error.clone());
                            v.load_keyboard_tab(DeviceTab::Lighting, cx);
                        }
                        _ => {}
                    }
                    v.keyboard.error = Some(write_error.unwrap_or(error));
                } else if recovering && !v.keyboard.busy {
                    // Both recovery reads finished; keep the original write error visible.
                    v.keyboard.error = v.keyboard.recovery_error.take();
                }
                let queued = if v.keyboard.busy || v.keyboard.lights.is_none() { None } else { v.keyboard.pending_rgb.take() };
                if let Some(rgb) = queued {
                    if v.keyboard.lights.as_ref().and_then(|l| l.rgb) != Some(rgb) {
                        let preserved_error = v.keyboard.error.clone();
                        v.send_rgb(rgb, cx);
                        if v.keyboard.busy && v.keyboard.error.is_none() {
                            v.keyboard.error = preserved_error;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads what a tab shows, unless it is already here.
    pub(super) fn load_keyboard_tab(&mut self, tab: DeviceTab, cx: &mut Context<Self>) {
        if tab == DeviceTab::Lighting {
            match &self.keyboard.lights {
                None => self.keyboard_run("lighting", json!({}), cx, |v, value, cx| {
                    let lights: Lights = serde_json::from_value(value).map_err(|e| e.to_string())?;
                    // A keyboard that lists its effects can also colour keys one by one.
                    let per_key = !lights.effects.is_empty();
                    v.keyboard.lights = Some(lights);
                    if per_key {
                        v.load_key_colours(cx);
                    }
                    Ok(())
                }),
                Some(lights) if !lights.effects.is_empty() && self.keyboard.colours.is_none() => self.load_key_colours(cx),
                Some(_) => {}
            }
        } else if self.keyboard.board.as_ref().is_none_or(|b| tab == DeviceTab::Actuation && b.layer != 0) {
            self.load_layer(0, cx);
        }
    }

    fn load_key_colours(&mut self, cx: &mut Context<Self>) {
        self.keyboard_run("keyColours", json!({}), cx, |v, value, _| {
            v.keyboard.colours = Some(serde_json::from_value(value).map_err(|e| e.to_string())?);
            Ok(())
        });
    }

    /// Puts the chosen colour on the selected keys (or on every key).
    fn paint_keys(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(board) = &self.keyboard.colours else { return };
        let slots: Vec<u8> = board
            .keys
            .iter()
            .filter(|k| all || self.keyboard.selected.contains(&(k.row, k.col)))
            .map(|k| k.col)
            .collect();
        if slots.is_empty() {
            return;
        }
        let args = json!({ "keys": slots, "rgb": self.keyboard.paint.unwrap_or(WHITE) });
        self.keyboard_run("setKeyColours", args, cx, |v, value, cx| {
            #[derive(Deserialize)]
            struct Painted {
                col: u8,
                colour: [u8; 3],
            }
            #[derive(Deserialize)]
            struct Done {
                keys: Vec<Painted>,
                lights: Lights,
            }
            let done: Done = serde_json::from_value(value).map_err(|e| e.to_string())?;
            let count = done.keys.len();
            if let Some(board) = &mut v.keyboard.colours {
                for painted in done.keys {
                    if let Some(key) = board.keys.iter_mut().find(|k| k.col == painted.col) {
                        key.colour = Some(painted.colour);
                    }
                }
            }
            v.keyboard.lights = Some(done.lights);
            if v.keyboard.colours.as_ref().is_some_and(|board| board.colours_unknown) {
                v.load_key_colours(cx);
            }
            v.show_toast(if count == 1 { crate::i18n::tf("Coloured {count} key.", &[("count", &count.to_string())]) } else { crate::i18n::tf("Coloured {count} keys.", &[("count", &count.to_string())]) }, false, cx);
            Ok(())
        });
    }

    fn load_layer(&mut self, layer: u8, cx: &mut Context<Self>) {
        self.keyboard.via_definition = self.devices.open.as_deref().is_some_and(crate::hid::has_saved_via_definition);
        self.keyboard_run("keys", json!({ "layer": layer }), cx, |v, value, _| {
            v.keyboard.board = Some(serde_json::from_value(value).map_err(|e| e.to_string())?);
            Ok(())
        });
    }

    fn load_via_definition(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.devices.open.clone() else { return };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::t("Load definition").into()),
        });
        cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let text = cx.background_executor().spawn(async move { crate::hid::read_via_definition_file(&path) }).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.devices.open.as_deref() != Some(key.as_str()) {
                    return;
                }
                match text {
                    Ok(text) => v.use_via_definition(Some(text), cx),
                    Err(error) => {
                        v.keyboard.error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn use_via_definition(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        let saved = text.is_some();
        self.keyboard_run("useDefinition", json!({ "text": text }), cx, move |v, _, cx| {
            v.keyboard.via_definition = saved;
            v.keyboard.clear_selection();
            let refresh = v.devices.open.clone().and_then(|key| v.connect_task(&key, true, cx));
            v.keyboard.busy = true;
            let round = v.keyboard.round;
            cx.spawn(async move |view, cx| {
                if let Some(refresh) = refresh {
                    refresh.await;
                }
                let _ = view.update(cx, |v: &mut Self, cx| {
                    if v.keyboard.round == round {
                        v.keyboard.drop_board();
                        v.load_layer(0, cx);
                    }
                });
            })
            .detach();
            Ok(())
        });
    }

    fn apply_actuation(&mut self, cx: &mut Context<Self>) {
        if self.keyboard.draft.is_empty() || self.keyboard.selected.is_empty() {
            return;
        }
        let keys: Vec<[u8; 2]> = self.keyboard.selected.iter().map(|&(r, c)| [r, c]).collect();
        let args = json!({ "keys": keys, "patch": self.keyboard.draft });
        self.keyboard_run("setActuation", args, cx, |v, value, cx| {
            #[derive(Deserialize)]
            struct Done {
                row: u8,
                col: u8,
                actuation: BTreeMap<String, f64>,
            }
            let done: Vec<Done> = serde_json::from_value(value).map_err(|e| e.to_string())?;
            let count = done.len();
            if let Some(board) = &mut v.keyboard.board {
                for change in done {
                    if let Some(key) = board.keys.iter_mut().find(|k| (k.row, k.col) == (change.row, change.col)) {
                        key.actuation = Some(change.actuation);
                    }
                }
            }
            v.keyboard.draft.clear();
            v.show_toast(if count == 1 { crate::i18n::tf("Changed {count} key.", &[("count", &count.to_string())]) } else { crate::i18n::tf("Changed {count} keys.", &[("count", &count.to_string())]) }, false, cx);
            Ok(())
        });
    }

    fn assign_key(&mut self, row: u8, col: u8, code: u32, cx: &mut Context<Self>) {
        self.write_key(row, col, code, false, cx);
    }

    pub(super) fn write_key(&mut self, row: u8, col: u8, code: u32, confirmed: bool, cx: &mut Context<Self>) {
        self.send_key(row, col, code, json!({ "code": code, "confirmed": confirmed }), cx);
    }

    fn pick_key(&mut self, row: u8, col: u8, code: u32, cx: &mut Context<Self>) {
        match hold_args(self.keyboard.hold_layer, self.keyboard.hold_mods) {
            Some(hold) => self.send_key(row, col, code, json!({ "code": code, "hold": hold }), cx),
            None => self.assign_key(row, col, code, cx),
        }
    }

    fn assign_keycode(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.keyboard.keycode else { return };
        let text = input.read(cx).value().trim().to_string();
        let mut selected = self.keyboard.selected.iter().copied();
        let (Some((row, col)), None) = (selected.next(), selected.next()) else { return };
        if !text.is_empty() {
            self.send_key(row, col, 0, json!({ "text": text }), cx);
        }
    }

    pub(super) fn ensure_keycode_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keyboard.board.as_ref().is_some_and(|b| b.compose) {
            self.keyboard.keycode = None;
            return;
        }
        if self.keyboard.keycode.is_some() {
            return;
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder("LT(1,KC_A)"));
        let entered = cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.assign_keycode(cx);
            }
        });
        self.keyboard.keycode = Some((state, entered));
    }

    fn send_key(&mut self, row: u8, col: u8, code: u32, mut args: Value, cx: &mut Context<Self>) {
        let Some(layer) = self.keyboard.board.as_ref().map(|b| b.layer) else { return };
        args["layer"] = json!(layer);
        args["row"] = json!(row);
        args["col"] = json!(col);
        self.keyboard_run("setKey", args, cx, move |v, value, cx| {
            if let Some(warnings) = value.get("warnings").and_then(|w| serde_json::from_value::<Vec<String>>(w.clone()).ok()) {
                v.ask_before_key(row, col, code, warnings, cx);
                return Ok(());
            }
            let done: Choice = serde_json::from_value(value).map_err(|e| e.to_string())?;
            let key = v.keyboard.board.as_mut().and_then(|b| b.keys.iter_mut().find(|k| (k.row, k.col) == (row, col)));
            if let Some(key) = key {
                key.code = done.code;
                key.label = done.label;
            }
            Ok(())
        });
    }

    fn send_rgb(&mut self, rgb: [u8; 3], cx: &mut Context<Self>) {
        self.set_lights(|l| l.rgb = Some(rgb), cx);
    }

    fn set_lights(&mut self, change: impl FnOnce(&mut Lights), cx: &mut Context<Self>) {
        let Some(mut wanted) = self.keyboard.lights.clone() else { return };
        change(&mut wanted);
        let args = json!({
            "on": wanted.on, "effect": wanted.effect, "brightness": wanted.brightness,
            "speed": wanted.speed, "colour": wanted.colour,
            "direction": wanted.direction, "rainbow": wanted.rainbow, "rgb": wanted.rgb,
        });
        self.keyboard_run("setLighting", args, cx, |v, value, _| {
            v.keyboard.lights = Some(serde_json::from_value(value).map_err(|e| e.to_string())?);
            Ok(())
        });
    }

    fn save_button(&self, scope: &'static str, cx: &mut Context<Self>) -> Div {
        let no_save = match self.devices.tiles.get(self.devices.selected).map(|t| &t.status) {
            Some(TileStatus::Connected(r)) => r.keyboard.no_save,
            _ => false,
        };
        if no_save {
            return div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::t("Changes are saved on the keyboard at once."));
        }
        h_flex()
            .gap_3()
            .items_center()
            .child(
                Button::new(SharedString::from(format!("kb-save-{scope}")))
                    .compact()
                    .label(crate::i18n::t("Save to keyboard"))
                    .disabled(self.keyboard.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.keyboard_run("save", json!({ "scope": scope }), cx, |v, _, cx| {
                            v.show_toast("Saved to the keyboard.", false, cx);
                            Ok(())
                        })
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(crate::i18n::t("Changes work at once. Saving keeps them after the keyboard is unplugged.")),
            )
    }

    /// The keys where the board puts them. `caption` is the small second line.
    fn key_grid(
        &self,
        board: &Board,
        caption: impl Fn(&Key) -> Option<String>,
        marked: impl Fn(&Key) -> bool,
        cx: &mut Context<Self>,
        on_click: fn(&mut Self, u8, u8, &mut Context<Self>),
    ) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let bottom = board.keys.iter().map(|k| k.y + k.h.unwrap_or(1.0)).fold(0.0, f32::max);
        let mut grid = div().relative().w_full().h(px(bottom.ceil() * KEY_H));
        for key in &board.keys {
            let (row, col) = (key.row, key.col);
            let selected = self.keyboard.selected.contains(&(row, col));
            let face = div()
                .id(SharedString::from(format!("key-{row}-{col}")))
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded_md()
                .border_1()
                .border_color(if selected { accent } else { Hsla { a: 0.0, ..accent } })
                .when(selected && key.colour.is_some(), |face| face.border_2())
                .bg(match key.colour.filter(|c| *c != [0, 0, 0]) {
                    Some(c) => rgb_hsla(c),
                    None if selected => Hsla { a: 0.22, ..accent },
                    None => Hsla { a: 0.07, ..fg },
                })
                .cursor_pointer()
                .when(!selected && key.colour.is_none(), |face| face.hover(move |face| face.bg(Hsla { a: 0.13, ..fg })))
                .child(
                    key_label(key.label.clone())
                        .text_color(match key.colour.filter(|c| *c != [0, 0, 0]) {
                            // Dark letters on a light key, light letters on a dark one.
                            Some([r, g, b]) => if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 140_000 { gpui::black() } else { gpui::white() },
                            None if marked(key) => accent,
                            None => fg,
                        }),
                )
                .children(caption(key).map(|text| key_caption(text).text_color(muted)))
                .on_click(cx.listener(move |this, _, _, cx| on_click(this, row, col, cx)));
            grid = grid.child(
                div()
                    .absolute()
                    .left(relative(key.x / board.width))
                    .w(relative(key.w / board.width))
                    .top(px(key.y * KEY_H))
                    .h(px(key.h.unwrap_or(1.0) * KEY_H))
                    .p_0p5()
                    .child(face),
            );
        }
        grid
    }

    pub(super) fn render_keyboard(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();
        let lighting = self.devices.tab == DeviceTab::Lighting;
        let ready = if lighting { self.keyboard.lights.is_some() } else { self.keyboard.board.is_some() };
        if !ready {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(if self.keyboard.busy {
                "Reading the keyboard…"
            } else {
                "The keyboard has not been read yet."
            })));
            if !self.keyboard.busy {
                col = col.child(h_flex().child(Button::new("kb-retry").compact().label(crate::i18n::t("Read again")).on_click(
                    cx.listener(|this, _, _, cx| {
                        let tab = this.devices.tab;
                        this.load_keyboard_tab(tab, cx);
                    }),
                )));
            }
        } else if lighting {
            col = col.children(self.keyboard.lights.as_ref().map(|lights| self.render_key_lights(lights, cx)));
        } else if let Some(board) = &self.keyboard.board {
            col = if self.devices.tab == DeviceTab::Keys {
                col.children(self.render_key_assignments(board, cx))
            } else {
                col.children(self.render_actuation(board, cx))
            };
        }
        if ready && self.keyboard.busy {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t("Working…")));
        }
        if let Some(error) = &self.keyboard.error {
            let error = crate::i18n::lookup(error).map(str::to_string).unwrap_or_else(|| error.clone());
            col = col.child(div().text_sm().text_color(cx.theme().danger).child(error));
        }
        let via = self.devices.tiles.get(self.devices.selected).is_some_and(|t| self.devices.tab == DeviceTab::Keys && t.brand == "VIA");
        if via {
            let saved = self.keyboard.via_definition;
            let busy = self.keyboard.busy;
            col = col.child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("kb-via-definition-load")
                            .compact()
                            .label(crate::i18n::t("Load definition"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.load_via_definition(cx))),
                    )
                    .when(saved, |row| {
                        row.child(
                            Button::new("kb-via-definition-reset")
                                .compact()
                                .label(crate::i18n::t("Use VIA definition"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.use_via_definition(None, cx))),
                        )
                    })
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t(
                        "Load a VIA definition file when VIA has no layout for this keyboard, or to replace the one it serves.",
                    ))),
            );
        }
        col.into_any_element()
    }

    fn render_actuation(&self, board: &Board, cx: &mut Context<Self>) -> Vec<Div> {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let pick = |id: &'static str, label: &'static str, names: Option<&'static [&'static str]>, cx: &mut Context<Self>| {
            Button::new(id).compact().ghost().label(crate::i18n::t(label)).on_click(cx.listener(move |this, _, _, cx| {
                // `None` selects nothing; an empty list, every key; otherwise the keys
                // the board ships with those names.
                let Some(board) = &this.keyboard.board else { return };
                this.keyboard.selected = match names {
                    None => BTreeSet::new(),
                    Some(names) => board
                        .keys
                        .iter()
                        .filter(|k| names.is_empty() || names.contains(&k.standard_label.as_str()))
                        .map(|k| (k.row, k.col))
                        .collect(),
                };
                this.keyboard.draft.clear();
                cx.notify();
            }))
        };
        let choose = h_flex()
            .gap_1()
            .child(pick("kb-all", "All", Some(&[]), cx))
            .child(pick("kb-wasd", "WASD", Some(&["W", "A", "S", "D"]), cx))
            .child(pick("kb-none", "Clear", None, cx));
        let digits = board.travel_digits();
        let grid = self.key_grid(
            board,
            |key| key.actuation.as_ref().and_then(|a| a.get("travel")).map(|mm| format!("{mm:.digits$}")),
            |_| false,
            cx,
            |this, row, col, cx| {
                if !this.keyboard.selected.remove(&(row, col)) {
                    this.keyboard.selected.insert((row, col));
                }
                cx.notify();
            },
        );
        let keys = panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(super::device_overview::card_title("Actuation and rapid trigger", cx))
                    .child(choose),
            )
            .child(grid)
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Click keys to select them. Each shows its actuation point in mm.")));

        let count = self.keyboard.selected.len();
        // A board that keeps changes as they are made has nothing to save.
        let save = |this: &Self, cx: &mut Context<Self>| (!board.stored).then(|| this.save_button("performance", cx));
        if count == 0 {
            return std::iter::once(keys).chain(save(self, cx)).collect();
        }
        let mut editor = panel(cx).child(super::device_overview::card_title("Selected keys", cx));
        if !board.modes.is_empty() {
            let shown = self.keyboard.draft.get("mode").copied().or_else(|| self.keyboard.shared("mode"));
            let mut chips = segmented(cx);
            for mode in &board.modes {
                let value = mode.value;
                chips = chips.child(self.chip(
                    format!("kb-mode-{value}"),
                    mode.label.clone(),
                    shown.is_some_and(|m| m as u32 == value),
                    cx,
                    move |this, cx| {
                        this.keyboard.draft.insert("mode".to_string(), f64::from(value));
                        cx.notify();
                    },
                ));
            }
            editor = editor.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().text_color(fg).child(board.mode_title.as_deref().map(|s| crate::i18n::lookup(s).unwrap_or(s).to_string()).unwrap_or_else(|| crate::i18n::t("Trigger").to_string())))
                            .child(div().text_xs().text_color(muted).child(board.mode_hint.as_deref().map(|s| crate::i18n::lookup(s).unwrap_or(s).to_string()).unwrap_or_else(|| {
                                crate::i18n::t("Off keeps one actuation point. The trigger modes move it with the key.").to_string()
                            }))),
                    )
                    .child(chips),
            );
        }
        for Field { id: field, name, hint, min, max, step: fine, unit, reset } in board.fields() {
            let reset_key = format!("{field}Reset");
            let resetting = self.keyboard.draft.contains_key(&reset_key);
            let unit = unit.unwrap_or_else(|| "mm".to_string());
            let fine = fine.filter(|f| *f > 0.0).unwrap_or(0.01);
            let coarse = fine * 10.0;
            let digits = places(fine);
            let draft = self.keyboard.draft.get(&field).copied();
            let shown = draft.or_else(|| self.keyboard.shared(&field));
            // A mixed selection steps from the first key's value.
            let from = shown.unwrap_or_else(|| {
                let first = board.keys.iter().find(|k| self.keyboard.selected.contains(&(k.row, k.col)));
                first.and_then(|k| k.actuation.as_ref()?.get(&field).copied()).unwrap_or(min)
            });
            let step = |by: f64, cx: &mut Context<Self>| {
                let field = field.clone();
                let label = format!("{}{}", if by < 0.0 { "−" } else { "+" }, step_text(by.abs()));
                self.chip(format!("kb-{field}-{label}"), label, false, cx, move |this, cx| {
                    this.keyboard.draft.remove(&format!("{field}Reset"));
                    this.keyboard.draft.insert(field.clone(), nudged(from, by, fine, min, max));
                    cx.notify();
                })
            };
            let stepper = segmented(cx)
                .items_center()
                .child(step(-coarse, cx))
                .child(step(-fine, cx))
                .child(
                    div()
                        .min_w(px(84.))
                        .text_center()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if draft.is_some() || resetting { cx.theme().primary } else { fg })
                        .child(if resetting {
                            reset.as_deref().map(|s| crate::i18n::lookup(s).unwrap_or(s).to_string()).unwrap_or_default()
                        } else {
                            shown.map_or_else(|| crate::i18n::t("Mixed").to_string(), |mm| format!("{mm:.digits$} {unit}").trim_end().to_string())
                        }),
                )
                .child(step(fine, cx))
                .child(step(coarse, cx));
            let stepper = match reset {
                Some(label) => h_flex().gap_2().items_center().child(stepper).child(self.chip(
                    format!("kb-{field}-reset"),
                    label,
                    resetting,
                    cx,
                    {
                        let (field, reset_key) = (field.clone(), reset_key.clone());
                        move |this, cx| {
                            this.keyboard.draft.remove(&field);
                            this.keyboard.draft.insert(reset_key.clone(), 1.0);
                            cx.notify();
                        }
                    },
                )),
                None => h_flex().child(stepper),
            };
            editor = editor.child(super::device_page::divider(cx)).child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().text_color(fg).child(crate::i18n::lookup(&name).map(str::to_string).unwrap_or(name)))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::lookup(&hint).map(str::to_string).unwrap_or(hint))),
                    )
                    .child(stepper),
            );
        }
        let changed = !self.keyboard.draft.is_empty();
        editor = editor.child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(Button::new("kb-discard").compact().ghost().label(crate::i18n::t("Discard")).disabled(!changed).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.keyboard.draft.clear();
                        cx.notify();
                    },
                )))
                .child(
                    Button::new("kb-apply")
                        .compact()
                        .label(if count == 1 { crate::i18n::tf("Apply to {count} key", &[("count", &count.to_string())]) } else { crate::i18n::tf("Apply to {count} keys", &[("count", &count.to_string())]) })
                        .disabled(!changed || self.keyboard.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.apply_actuation(cx))),
                ),
        );
        [keys, editor].into_iter().chain(save(self, cx)).collect()
    }

    fn render_key_assignments(&self, board: &Board, cx: &mut Context<Self>) -> Vec<Div> {
        let muted = cx.theme().muted_foreground;
        let mut layers = segmented(cx);
        for layer in 0..board.layers {
            layers = layers.child(self.chip(
                format!("kb-layer-{layer}"),
                board.layer_names.get(layer as usize).map(|s| crate::i18n::lookup(s).map(str::to_string).unwrap_or_else(|| s.clone())).unwrap_or_else(|| crate::i18n::tf("Layer {n}", &[("n", &(layer + 1).to_string())])),
                board.layer == layer,
                cx,
                move |this, cx| this.load_layer(layer, cx),
            ));
        }
        let grid = self.key_grid(
            board,
            |_| None,
            |key| key.code != key.standard,
            cx,
            |this, row, col, cx| {
                this.keyboard.selected = BTreeSet::from([(row, col)]);
                cx.notify();
            },
        );
        let keys = panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(super::device_overview::card_title("Key assignments", cx))
                    .child(layers),
            )
            .child(grid)
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Click a key to change it. Changed keys are in the accent colour.")));

        // The picker needs exactly one key.
        let picked = (self.keyboard.selected.len() == 1)
            .then(|| board.keys.iter().find(|k| self.keyboard.selected.contains(&(k.row, k.col))))
            .flatten();
        let save = |this: &Self, cx: &mut Context<Self>| (!board.stored).then(|| this.save_button("layout", cx));
        let Some(key) = picked else { return std::iter::once(keys).chain(save(self, cx)).collect() };
        let (row, col, standard, now) = (key.row, key.col, key.standard, key.code);
        let mut groups = segmented(cx);
        for (i, category) in board.categories.iter().enumerate() {
            groups = groups.child(self.chip(
                format!("kb-category-{i}"),
                category.name.clone(),
                self.keyboard.category == i,
                cx,
                move |this, cx| {
                    this.keyboard.category = i;
                    cx.notify();
                },
            ));
        }
        let mut choices = h_flex().flex_wrap().gap_1();
        for choice in board.categories.get(self.keyboard.category).map(|c| c.keys.as_slice()).unwrap_or_default() {
            let code = choice.code;
            choices = choices.child(
                self.chip(format!("kb-code-{code}"), choice.label.clone(), code == now, cx, move |this, cx| {
                    this.pick_key(row, col, code, cx)
                })
                .bg(Hsla { a: if code == now { 0.22 } else { 0.06 }, ..if code == now { cx.theme().primary } else { cx.theme().foreground } }),
            );
        }
        let picker = panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(if key.standard_label.is_empty() {
                        crate::i18n::tf("Types {label}", &[("label", &key.label)])
                    } else {
                        crate::i18n::tf("{standard} key · types {label}", &[("standard", &key.standard_label), ("label", &key.label)])
                    }))
                    .when(!key.standard_label.is_empty(), |header| header.child(
                        Button::new("kb-default")
                            .compact()
                            .ghost()
                            .label(crate::i18n::t("Use default"))
                            .disabled(now == standard || self.keyboard.busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.assign_key(row, col, standard, cx))),
                    )),
            )
            .when(board.compose, |panel| panel.child(self.hold_row(board, cx)))
            .child(h_flex().child(groups))
            .child(choices)
            .when_some(self.keyboard.keycode.as_ref(), |panel, (input, _)| {
                panel
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_sm().child(crate::i18n::t("Keycode")))
                            .child(div().w(px(240.)).child(Input::new(input).small()))
                            .child(
                                Button::new("kb-keycode")
                                    .compact()
                                    .label(crate::i18n::t("Assign"))
                                    .disabled(self.keyboard.busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.assign_keycode(cx))),
                            ),
                    )
                    .child(div().text_xs().text_color(muted).child(crate::i18n::t("Layers count from 0 in a keycode, so LT(1,KC_A) is A when tapped and Layer 2 when held.")))
            });
        [keys, picker].into_iter().chain(save(self, cx)).collect()
    }

    fn hold_row(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        let (layer, mods) = (self.keyboard.hold_layer, self.keyboard.hold_mods);
        let held = mods & 0x0f != 0;
        let mut options = vec![("none".to_string(), "Nothing".to_string(), layer.is_none() && !held, None, 0)];
        options.extend((0..board.layers.min(16)).map(|n| {
            (format!("layer-{n}"), crate::i18n::tf("Layer {n}", &[("n", &(n + 1).to_string())]), layer == Some(n), Some(n), 0)
        }));
        options.extend(HOLD_MODS.map(|(bit, name)| (name.to_string(), name.to_string(), mods & bit != 0, None, mods ^ bit)));
        if held {
            options.push(("right".into(), "Right side".into(), mods & HOLD_RIGHT != 0, None, mods ^ HOLD_RIGHT));
        }
        let mut row = h_flex().flex_wrap().gap_1().items_center().child(div().mr_1().text_sm().child(crate::i18n::t("When held")));
        for (id, label, selected, layer, mods) in options {
            row = row.child(self.chip(format!("kb-hold-{id}"), label, selected, cx, move |this, cx| {
                this.keyboard.hold_layer = layer;
                this.keyboard.hold_mods = mods;
                cx.notify();
            }));
        }
        row
    }

    /// − value + for one of the backlight's numbers.
    fn light_stepper(&self, id: &'static str, now: u32, step: u32, most: u32, set: fn(&mut Lights, u32), cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let nudge = |label: &'static str, to: u32, cx: &mut Context<Self>| {
            self.chip(format!("kb-{id}-{label}"), label.to_string(), false, cx, move |this, cx| {
                if to != now {
                    this.set_lights(|l| set(l, to), cx)
                }
            })
        };
        segmented(cx)
            .items_center()
            .child(nudge("−", now.saturating_sub(step), cx))
            .child(div().min_w(px(56.)).text_center().text_sm().text_color(fg).child(now.to_string()))
            .child(nudge("+", (now + step).min(most), cx))
    }

    /// Makes the colour picker of a keyboard that takes any colour. It needs
    /// the window, so this runs before drawing.
    pub(super) fn ensure_keyboard_colour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rgb = match &self.keyboard.lights {
            Some(Lights { rgb: Some(rgb), .. }) if self.devices.tab == DeviceTab::Lighting => *rgb,
            _ => {
                self.keyboard.colour = None;
                return;
            }
        };
        if self.keyboard.colour.is_some() {
            return;
        }
        let start = rgb_hsla(rgb);
        let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(start));
        let changed = cx.subscribe(&state, |this: &mut Self, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(Some(colour)) = event else { return };
            let rgb = hsla_rgb(*colour);
            if this.keyboard.busy {
                this.keyboard.pending_rgb = Some(rgb);
            } else if this.keyboard.lights.as_ref().and_then(|l| l.rgb) != Some(rgb) {
                this.set_lights(|l| l.rgb = Some(rgb), cx);
            }
        });
        self.keyboard.colour = Some((state, changed));
    }

    /// The picker for the colour put on single keys, made once per page.
    pub(super) fn ensure_key_paint_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.devices.tab == DeviceTab::Lighting && self.keyboard.colours.is_some();
        if !wanted {
            self.keyboard.paint_picker = None;
            return;
        }
        if self.keyboard.paint_picker.is_some() {
            return;
        }
        let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb_hsla(self.keyboard.paint.unwrap_or(WHITE))));
        let changed = cx.subscribe(&state, |this: &mut Self, _, event: &ColorPickerEvent, cx| {
            if let ColorPickerEvent::Change(Some(colour)) = event {
                this.keyboard.paint = Some(hsla_rgb(*colour));
                cx.notify();
            }
        });
        self.keyboard.paint_picker = Some((state, changed));
    }

    /// The backlight of a keyboard that lists its effects and takes any colour.
    fn render_mchose_lights(&self, lights: &Lights, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let row = |name: &'static str, control: Div| {
            h_flex().justify_between().items_center().gap_4().child(div().text_sm().text_color(fg).child(crate::i18n::t(name))).child(control)
        };
        let current = lights.effects.iter().find(|e| e.value == lights.effect);
        let mut power = segmented(cx);
        for (label, on) in [("Off", false), ("On", true)] {
            power = power.child(self.chip(format!("kb-light-{label}"), label.to_string(), lights.on == on, cx, move |this, cx| {
                this.set_lights(|l| l.on = on, cx)
            }));
        }
        let mut effects = segmented(cx);
        for effect in &lights.effects {
            let value = effect.value;
            effects = effects.child(self.chip(
                format!("kb-effect-{value}"),
                effect.name.clone(),
                lights.on && lights.effect == value,
                cx,
                // Picking an effect also switches the backlight on.
                move |this, cx| this.set_lights(|l| (l.effect, l.on) = (value, true), cx),
            ));
        }
        let mut card = panel(cx)
            .child(super::device_overview::card_title("Lighting", cx))
            .child(row("Backlight", power))
            .child(super::device_page::divider(cx))
            .child(div().flex().flex_col().gap_2().child(div().text_sm().text_color(fg).child(crate::i18n::t("Effect"))).child(effects))
            .child(super::device_page::divider(cx))
            .child(row("Brightness", self.light_stepper("brightness", lights.brightness, 10, 100, |l, v| l.brightness = v, cx)));
        if current.is_some_and(|e| e.speed) {
            card = card
                .child(super::device_page::divider(cx))
                .child(row("Speed", self.light_stepper("speed", lights.speed, 1, lights.speed_max, |l, v| l.speed = v, cx)));
        }
        if let Some(names) = current.and_then(|e| e.directions.as_ref()).filter(|n| !n.is_empty()) {
            let mut directions = segmented(cx);
            for (value, name) in names.iter().enumerate() {
                directions = directions.child(self.chip(
                    format!("kb-direction-{value}"),
                    name.clone(),
                    lights.direction == value as u32,
                    cx,
                    move |this, cx| this.set_lights(|l| l.direction = value as u32, cx),
                ));
            }
            card = card.child(super::device_page::divider(cx)).child(row("Direction", directions));
        }
        if current.is_some_and(|e| e.colour) {
            let mut mode = segmented(cx);
            for (label, rainbow) in [("One colour", false), ("Many colours", true)] {
                mode = mode.child(self.chip(
                    format!("kb-colour-mode-{rainbow}"),
                    label.to_string(),
                    lights.rainbow == rainbow,
                    cx,
                    move |this, cx| this.set_lights(|l| l.rainbow = rainbow, cx),
                ));
            }
            card = card.child(super::device_page::divider(cx)).child(row("Colour", mode));
            if let (false, Some((state, _))) = (lights.rainbow, &self.keyboard.colour) {
                card = card.child(row("Pick the colour", div().child(ColorPicker::new(state))));
            }
        }
        let note = div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(crate::i18n::t("Changes work at once and stay on the keyboard."));
        let mut page = div().flex().flex_col().gap_3().child(card).child(note);
        if let Some(board) = &self.keyboard.colours {
            page = page.child(self.render_key_paint(board, cx));
        }
        page
    }

    /// Every key drawn in its own colour, to pick keys and colour them.
    fn render_key_paint(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let chosen = self.keyboard.selected.len();
        let pick = |id: &'static str, label: &'static str, all: bool, cx: &mut Context<Self>| {
            Button::new(id).compact().ghost().label(crate::i18n::t(label)).on_click(cx.listener(move |this, _, _, cx| {
                let Some(board) = &this.keyboard.colours else { return };
                this.keyboard.selected = if all { board.keys.iter().map(|k| (k.row, k.col)).collect() } else { BTreeSet::new() };
                cx.notify();
            }))
        };
        let grid = self.key_grid(
            board,
            |_| None,
            |_| false,
            cx,
            |this, row, col, cx| {
                if !this.keyboard.selected.remove(&(row, col)) {
                    this.keyboard.selected.insert((row, col));
                }
                cx.notify();
            },
        );
        let mut paint = h_flex().gap_3().items_center().flex_wrap();
        if let Some((state, _)) = &self.keyboard.paint_picker {
            paint = paint.child(ColorPicker::new(state));
        }
        paint = paint
            .child(
                Button::new("kb-paint-selected")
                    .compact()
                    .label(crate::i18n::tf("Colour {chosen} selected", &[("chosen", &chosen.to_string())]))
                    .disabled(chosen == 0 || self.keyboard.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.paint_keys(false, cx))),
            )
            .child(
                Button::new("kb-paint-all")
                    .compact()
                    .label(crate::i18n::t("Colour every key"))
                    .disabled(self.keyboard.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.paint_keys(true, cx))),
            );
        panel(cx)
            .child(super::device_overview::card_title("Per-key colours", cx))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::t("Pick keys, choose a colour and colour them. The keyboard shows these with the Custom effect, which is switched on for you.")),
            )
            .children(board.colours_note().map(|note| div().text_xs().text_color(cx.theme().warning).child(note)))
            .child(h_flex().gap_1().child(pick("kb-colour-all", "All", true, cx)).child(pick("kb-colour-none", "Clear", false, cx)))
            .child(grid)
            .child(paint)
    }

    fn render_key_lights(&self, lights: &Lights, cx: &mut Context<Self>) -> Div {
        if !lights.effects.is_empty() {
            return self.render_mchose_lights(lights, cx);
        }
        let fg = cx.theme().foreground;
        let row = |name: &'static str, control: Div| {
            h_flex().justify_between().items_center().gap_4().child(div().text_sm().text_color(fg).child(crate::i18n::t(name))).child(control)
        };
        let mut power = segmented(cx);
        for (label, on) in [("Off", false), ("On", true)] {
            power = power.child(self.chip(format!("kb-light-{label}"), label.to_string(), lights.on == on, cx, move |this, cx| {
                this.set_lights(|l| l.on = on, cx)
            }));
        }
        let effect = self.light_stepper("effect", lights.effect, 1, 255, |l, v| l.effect = v, cx);
        let brightness = self.light_stepper("brightness", lights.brightness, 10, 100, |l, v| l.brightness = v, cx);
        let speed = self.light_stepper("speed", lights.speed, 10, 100, |l, v| l.speed = v, cx);
        let mut colours = h_flex().gap_2();
        for (i, [r, g, b]) in lights.palette.iter().copied().enumerate() {
            let chosen = lights.colour == i as u32;
            colours = colours.child(
                div()
                    .id(("kb-colour", i))
                    .size(px(24.))
                    .rounded_full()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if chosen { fg } else { Hsla { a: 0.15, ..fg } })
                    .bg(rgb(u32::from_be_bytes([0, r, g, b])))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_lights(|l| l.colour = i as u32, cx))),
            );
        }
        let card = panel(cx)
            .child(super::device_overview::card_title("Lighting", cx))
            .child(row("Backlight", power))
            .child(super::device_page::divider(cx))
            .child(row("Effect (the keyboard's own numbering)", effect))
            .child(super::device_page::divider(cx))
            .child(row("Brightness", brightness))
            .child(super::device_page::divider(cx))
            .child(row("Speed", speed))
            .child(super::device_page::divider(cx))
            .child(row("Colour, for single-colour effects", colours));
        div().flex().flex_col().gap_3().child(card).child(self.save_button("lighting", cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{hsla_rgb, key_caption, key_label, nudged, places, rgb_hsla, step_text, Board, Key, KeyboardPanel, Lights, Styled};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn steps_stay_in_range_and_on_hundredths() {
        assert_eq!(nudged(0.1 + 0.2, 0.1, 0.01, 0.1, 4.0), 0.4);
        assert_eq!(nudged(0.1, -0.1, 0.01, 0.1, 4.0), 0.1);
        assert_eq!(nudged(3.99, 0.1, 0.01, 0.1, 4.0), 4.0);
        assert_eq!(nudged(1.0, 0.001, 0.001, 0.1, 4.0), 1.001);
        assert_eq!(nudged(1.23, 0.0, 0.1, 0.1, 4.0), 1.2);
        assert_eq!((places(0.01), places(0.001), places(0.1), places(1.0)), (2, 3, 2, 0));
        assert_eq!(nudged(12.0, 10.0, 1.0, 0.0, 255.0), 22.0);
        assert_eq!([step_text(10.0), step_text(1.0), step_text(0.1), step_text(0.01), step_text(0.001)], ["10", "1", "0.1", "0.01", "0.001"]);
    }

    #[test]
    fn the_grid_shows_travel_as_finely_as_the_keyboard_sets_it() {
        let board = |fields: serde_json::Value| -> Board {
            serde_json::from_value(serde_json::json!({ "layer": 0, "layers": 1, "width": 15.0, "keys": [], "categories": [], "fields": fields })).unwrap()
        };
        let travel = |step: f64| serde_json::json!([{ "id": "travel", "name": "", "hint": "", "min": 0.1, "max": 3.3, "step": step }]);
        assert_eq!([0.005, 0.01, 0.1, 1.0].map(|step| board(travel(step)).travel_digits()), [3, 2, 2, 2]);
        assert_eq!(board(serde_json::json!([])).travel_digits(), 2);
    }

    #[test]
    fn a_selection_shows_a_value_only_when_it_agrees() {
        let key = |col: u8, travel: f64| Key { col, actuation: Some(BTreeMap::from([("travel".to_string(), travel)])), ..Default::default() };
        let board = Board { layer: 0, layers: 4, width: 15.0, keys: vec![key(0, 1.5), key(1, 1.5), key(2, 0.4)], categories: Vec::new(), fields: Vec::new(), modes: Vec::new(), layer_names: Vec::new(), compose: false, stored: false, mode_title: None, mode_hint: None, colours_unknown: false };
        let mut panel = KeyboardPanel { board: Some(board), selected: BTreeSet::from([(0, 0), (0, 1)]), ..Default::default() };
        assert_eq!(panel.shared("travel"), Some(1.5));
        panel.selected.insert((0, 2));
        assert_eq!(panel.shared("travel"), None);
    }

    #[test]
    fn a_wuque_backlight_still_reads_without_the_mchose_fields() {
        let lights: Lights = serde_json::from_value(serde_json::json!({
            "on": true, "effect": 3, "brightness": 80, "speed": 40, "colour": 2, "palette": [[255, 0, 0], [0, 255, 0], [0, 0, 255]],
        }))
        .unwrap();
        assert!(lights.effects.is_empty() && lights.rgb.is_none());
        assert_eq!((lights.effect, lights.colour, lights.palette.len()), (3, 2, 3));
    }

    #[test]
    fn an_mchose_backlight_reads_its_effects_and_colour() {
        let lights: Lights = serde_json::from_value(serde_json::json!({
            "on": false, "effect": 6, "brightness": 100, "speed": 2, "speedMax": 4, "direction": 1, "rainbow": false,
            "rgb": [255, 0, 128],
            "effects": [
                { "value": 6, "name": "Horiz Wave", "speed": true, "direction": true, "colour": true, "directions": ["Left to right", "Right to left"] },
                { "value": 3, "name": "Constant On", "speed": false, "direction": false, "colour": true, "directions": null },
            ],
        }))
        .unwrap();
        assert_eq!((lights.on, lights.speed_max, lights.rgb), (false, 4, Some([255, 0, 128])));
        assert_eq!(lights.effects[0].directions.as_ref().map(|d| d[1].as_str()), Some("Right to left"));
        assert!(lights.effects[1].directions.is_none());
    }

    #[test]
    fn colours_survive_the_trip_through_the_picker() {
        for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 255], [1, 2, 3], [128, 64, 200]] {
            assert_eq!(hsla_rgb(rgb_hsla(rgb)), rgb);
        }
    }

    #[test]
    fn keys_carry_their_own_colour() {
        let board: Board = serde_json::from_value(serde_json::json!({
            "layer": 0, "layers": 1, "width": 17.7, "categories": [],
            "keys": [
                { "row": 0, "col": 26, "x": 0.3, "y": 0, "w": 1, "label": "Esc", "colour": [0, 255, 0] },
                { "row": 0, "col": 64, "x": 1.4, "y": 0, "w": 1, "label": "1" },
            ],
        }))
        .unwrap();
        assert_eq!(board.keys[0].colour, Some([0, 255, 0]));
        assert_eq!(board.keys[1].colour, None, "a Wuque key has none");
    }

    #[test]
    fn a_long_key_name_wraps_to_two_lines_and_its_caption_stays_on_one() {
        let (mut label, mut caption) = (key_label("Page Down".into()), key_caption("1.20".into()));
        let (label, caption) = (&label.style().text, &caption.style().text);
        assert_eq!((label.line_clamp, label.white_space), (Some(2), None));
        assert_eq!((caption.line_clamp, caption.white_space), (None, Some(gpui_kit::WhiteSpace::Nowrap)));
    }

    #[test]
    fn the_page_says_when_colouring_a_key_replaces_unknown_colours() {
        let board = |unknown: serde_json::Value| -> Board {
            let mut data = serde_json::json!({ "layer": 0, "layers": 1, "width": 16.0, "keys": [], "categories": [] });
            data["coloursUnknown"] = unknown;
            serde_json::from_value(data).unwrap()
        };
        assert_eq!(board(false.into()).colours_note(), None);
        assert!(board(true.into()).colours_note().is_some());
        for (name, table) in crate::i18n::tests::ALL_TABLES {
            assert!(table.iter().any(|(key, text)| *key == super::COLOURS_UNKNOWN && text != key), "{name}");
        }
    }

    #[test]
    fn holding_sends_a_layer_or_modifiers_and_never_the_right_side_alone() {
        use super::{hold_args, HOLD_RIGHT};
        assert_eq!(hold_args(None, 0), None);
        assert_eq!(hold_args(None, HOLD_RIGHT), None);
        assert_eq!(hold_args(Some(1), 0), Some(serde_json::json!({ "layer": 1 })));
        assert_eq!(hold_args(None, HOLD_RIGHT | 0x02), Some(serde_json::json!({ "mods": 0x12 })));
    }
}
