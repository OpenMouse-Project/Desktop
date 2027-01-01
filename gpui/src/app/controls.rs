//! Device controls: sliders, lighting, buttons and onboard profiles.

use super::device_page::divider;
use super::light_panel::Slot;
use super::*;
use crate::macro_runner::keymap::{each_key, shortcut_label, typing_key};
use gpui_kit::base::slider::SliderScale;

/// Swatches offered for lighting colours.
pub(super) const LIGHT_SWATCHES: [&str; 14] = [
    "#ff0000", "#ff6a00", "#ffc800", "#a6ff00", "#00ff40", "#00ffd0", "#00aaff",
    "#0040ff", "#6a00ff", "#c800ff", "#ff00a0", "#ffffff", "#9aa0a6", "#000000",
];

pub(super) const BUTTON_NAMES: [&str; 5] = ["Left button", "Right button", "Middle button", "Back", "Forward"];
/// What each onboard-profile button does out of the box.
pub(super) const BUTTON_DEFAULTS: [&str; 5] = ["Left click", "Right click", "Middle click", "Back", "Forward"];
const ONLY_SIDE: &str = "Only Back and Forward can have a macro here.";
const MORE_ONBOARD: &str = "Only Back and Forward can have a macro here. Onboard memory mode allows more buttons.";
pub(super) const BUTTON_ID: &str = "logi.button.primary.";
/// The same buttons on the layer used while the G-Shift button is held.
pub(super) const GSHIFT_ID: &str = "logi.button.g-shift.";
/// `Devices::light_zone` value that writes every lighting zone at once.
pub(super) const ALL_ZONES: &str = "*";

/// A read-only value from the driver: translate it when it is a known word
/// (Wireless, Ratchet, …), and translate the leading word of each
/// `Word id · Word id` segment (transports) without touching the ids.
fn info_value(value: &str) -> String {
    if let Some(translated) = crate::i18n::lookup(value) {
        return translated.to_string();
    }
    value
        .split(" · ")
        .map(|segment| match segment.split_once(' ') {
            Some((head, rest)) => match crate::i18n::lookup(head) {
                Some(translated) => format!("{translated} {rest}"),
                None => segment.to_string(),
            },
            None => segment.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn option_label(option: &crate::hid::OptionSpec) -> String {
    let label = &option.label;
    crate::i18n::lookup(label).map(str::to_string).unwrap_or_else(|| if label.starts_with("Keyboard: ") { shortcut_label(label) } else { label.clone() })
}

fn local_command(option: &crate::hid::OptionSpec) -> (serde_json::Value, String) {
    let Some(keys) = option.value.as_str().and_then(|v| v.strip_prefix("Keyboard: ")) else {
        return (option.value.clone(), option.label.clone());
    };
    let local = each_key(keys, typing_key);
    (serde_json::json!(format!("Keyboard: {local}")), option.label.replace(keys, &shortcut_label(&local)))
}

/// A command's label from the list, else the recorded keys as written.
fn command_label(read: &crate::hid::OnboardProfiles, value: &str) -> String {
    let keys = value.starts_with("Keyboard: ");
    read.commands
        .iter()
        .flat_map(|s| &s.options)
        .filter(|o| keys || o.value.as_str() == Some(value))
        .map(local_command)
        .find(|(v, _)| v.as_str() == Some(value))
        .map(|(_, label)| label)
        .or_else(|| Some(shortcut_label(value)))
        .map(|label| crate::i18n::lookup(&label).map(str::to_string).unwrap_or(label))
        .unwrap_or_default()
}

/// The reminder of the rescue shortcut, when the left button no longer
/// left-clicks and the shortcut is actually live.
fn left_click_note(changed: bool) -> Option<String> {
    let label = crate::rescue_hotkey::label().filter(|_| changed)?;
    Some(crate::i18n::tf(
        "The left button doesn't left-click right now. Press {label} to give it back.",
        &[("label", &label)],
    ))
}

/// A pressed key or combination as a command value. Logitech buttons also
/// take F20-F24, which the shared recorder (made for receivers) leaves out.
fn is_modifier_key(key: &str) -> bool {
    matches!(key, "shift" | "control" | "alt" | "platform" | "function")
}

fn recorded(keystroke: &gpui_kit::Keystroke) -> Option<String> {
    let combination = super::receiver_panel::combination;
    combination(keystroke).or_else(|| {
        let n: u8 = keystroke.key.strip_prefix('f')?.parse().ok().filter(|n| (20..=24).contains(n))?;
        let f1 = gpui_kit::Keystroke { key: "f1".into(), ..keystroke.clone() };
        Some(format!("{}{n}", combination(&f1)?.strip_suffix('1')?))
    })
}

/// What each button of a stored profile is set to, as command values.
fn button_commands(profile: &crate::hid::OnboardProfile) -> Vec<String> {
    layer_commands(&profile.button_assignments)
}

fn layer_commands(list: &[serde_json::Value]) -> Vec<String> {
    list.iter()
        .map(|a| a.get("action").and_then(|v| v.as_str()).unwrap_or("Custom").to_string())
        .collect()
}

impl AppView {
    /// The buttons as this page shows them: the mouse's own assignments, with
    /// the edited game profile's saved overrides on top in the Games editor.
    fn shown_button_commands(&self, running: &crate::hid::OnboardProfile) -> Vec<String> {
        let mut commands = button_commands(running);
        let profile = self.editing_profile().and_then(|(game, device)| self.profile_for(&game, &device));
        if let Some(profile) = profile {
            for (n, command) in commands.iter_mut().enumerate() {
                if let Some(saved) = profile.controls.get(&format!("{BUTTON_ID}{n}")).and_then(|v| v.as_str()) {
                    *command = saved.to_string();
                }
            }
        }
        commands
    }
}

pub(super) fn hex_color(hex: &str) -> Hsla {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0x888888);
    rgb(v).into()
}

impl AppView {
    /// Creates the sliders the selected device's number controls need. The write
    /// waits until the drag pauses, so a sweep sends one command, not hundreds.
    pub(super) fn ensure_control_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_selected();
        self.drop_old_sliders();
        if self.devices.open.is_none() && self.profile_editor.is_none() {
            return;
        }
        let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
        let TileStatus::Connected(r) = &tile.status else { return };
        // Fast path: avoid cloning ControlSpecs or GameProfile on every frame
        // when all sliders for this device already exist.
        let device = tile.key.as_str();
        let any_missing = r.tabs.controls().any(|c| {
            (c.kind == "number" || c.kind == "stepped")
                && !self.control_sliders.keys().any(|k| {
                    k.len() == device.len() + 1 + c.id.len()
                        && k.starts_with(device)
                        && k.as_bytes()[device.len()] == b'/'
                        && k.ends_with(&c.id)
                })
        });
        if !any_missing {
            return;
        }
        let device = tile.key.clone();
        let specs: Vec<crate::hid::ControlSpec> = r.tabs.controls()
            .filter(|c| c.kind == "number" || c.kind == "stepped")
            .cloned()
            .collect();
        let profile = self
            .editing_profile()
            .and_then(|(gid, dev)| self.profile_for(&gid, &dev));
        for c in specs {
            let key = format!("{device}/{}", c.id);
            if self.control_sliders.contains_key(&key) {
                continue;
            }
            let current = profile
                .as_ref()
                .and_then(|p| p.controls.get(&c.id))
                .unwrap_or(&c.current);
            // A stepped control slides over the positions of its option list
            // (the stops need not be evenly spaced); the write sends the
            // option's own value.
            let stepped: Option<Vec<serde_json::Value>> =
                (c.kind == "stepped").then(|| c.options.iter().map(|o| o.value.clone()).collect());
            let (min, max) = match &stepped {
                Some(values) => (0.0, values.len().saturating_sub(1) as f64),
                None => (c.min.unwrap_or(0.0), c.max.unwrap_or(255.0)),
            };
            let step = if stepped.is_some() { 1.0 } else { c.step.unwrap_or(1.0) };
            let start = match &stepped {
                Some(values) => values.iter().position(|v| v == current).unwrap_or(0) as f64,
                None => current.as_f64().unwrap_or(min).clamp(min, max),
            };
            // DPI runs from tens to tens of thousands; on a straight scale the
            // values people use would all sit at the left edge.
            let log = c.unit.as_deref() == Some("DPI") && min > 0.0 && max > min;
            let offset = if log { 0.0 } else { min };
            let slider = cx.new(|_| {
                // Max before min: a new slider spans 0..100 and each setter
                // clamps its value to the current range, so setting a min
                // above 100 first (a DPI slider from 200) would panic.
                let state = SliderState::new()
                    .max((max - offset) as f32)
                    .min((min - offset) as f32)
                    .step(step as f32);
                let state = if log { state.scale(SliderScale::Logarithmic) } else { state };
                state.default_value((start - offset) as f32)
            });
            let id = c.id.clone();
            let places = c.decimals.unwrap_or(0);
            let live_key = key.clone();
            let sub = cx.subscribe_in(&slider, window, move |this: &mut Self, _s, event, _w, cx| {
                let SliderEvent::Change(value) = event else { return };
                let scale = 10f64.powi(places as i32);
                let mut v = ((value.end() as f64 + offset) * scale).round() / scale;
                if log {
                    v = this.dpi_bounds().and_then(|d| d.snap(v, None)).unwrap_or((v / step).round() * step).clamp(min, max);
                }
                let sent = match &stepped {
                    Some(values) => values.get(v as usize).cloned().unwrap_or(serde_json::Value::Null),
                    None => serde_json::json!(v),
                };
                this.schedule_control(id.clone(), live_key.clone(), v, sent, cx);
            });
            self._subscriptions.push(sub);
            self.control_sliders.insert(key, slider);
        }
    }

    pub(super) fn reset_slider(&mut self, key: &str) {
        self.control_sliders.remove(key);
        self.slider_live.remove(key);
        if let Some(seq) = self.slider_seqs.get_mut(key) {
            *seq += 1;
        }
    }

    pub(super) fn shown_page(&self) -> (Option<(String, String)>, Option<String>) {
        (self.editing_profile(), self.devices.open.clone())
    }

    pub(super) fn drop_old_sliders(&mut self) {
        let page = self.shown_page();
        if self.slider_page != page {
            self.slider_page = page;
            self.control_sliders.clear();
            self.slider_live.clear();
            self.text_controls.dpi_inputs.clear();
        }
    }

    /// Shows a slider's new position at once and writes it when it stops moving.
    pub(super) fn schedule_control(&mut self, id: String, live_key: String, position: f64, sent: serde_json::Value, cx: &mut Context<Self>) {
        self.slider_live.insert(live_key.clone(), position);
        let seq = {
            let entry = self.slider_seqs.entry(live_key.clone()).or_insert(0);
            *entry += 1;
            *entry
        };
        let target = (self.editing_profile(), self.selected_key());
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(350)).await;
            let _ = view.update(cx, |this: &mut Self, cx| {
                if this.slider_seqs.get(&live_key).copied() != Some(seq) {
                    return;
                }
                if (this.editing_profile(), this.selected_key()) != target {
                    this.slider_live.remove(&live_key);
                    cx.notify();
                    return;
                }
                this.set_control(id, sent, cx);
            });
        })
        .detach();
    }

    /// One Buttons/Advanced control: label on the left, the control on the right.
    pub(super) fn render_control(&self, c: &crate::hid::ControlSpec, cx: &mut Context<Self>) -> AnyElement {
        self.render_control_with(c, None, cx)
    }

    fn render_control_with(
        &self,
        c: &crate::hid::ControlSpec,
        offer: Option<(crate::hid::MacroPanel, i64, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_macro = offer.as_ref().is_some_and(|(_, target, _)| self.has_takeover_macro(*target));
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let id = c.id.clone();
        let label_block = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .flex_1()
            .min_w(px(140.))
            .child(
                div()
                    .text_sm()
                    .text_color(fg)
                    .child(crate::i18n::lookup(&c.label).map(str::to_string).unwrap_or_else(|| c.label.clone())),
            )
            .children(c.description.clone().map(|d| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(crate::i18n::lookup(&d).map(str::to_string).unwrap_or(d))
            }));

        let inline_choice = c.options.len() <= 4
            && c.options.iter().map(|o| o.label.len()).sum::<usize>() <= 40;
        let mut unfolded: Option<AnyElement> = None;
        let control: AnyElement = match c.kind.as_str() {
            "toggle" => {
                let on = c.current.as_bool().unwrap_or(false);
                Switch::new(SharedString::from(format!("sw-{id}")))
                    .checked(on)
                    .on_change(cx.listener(move |this, enabled: &bool, _, cx| {
                        this.set_control(id.clone(), serde_json::json!(*enabled), cx)
                    }))
                    .into_any_element()
            }
            "number" => {
                let places = c.decimals.unwrap_or(0);
                let unit = c.unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                let slider_key = self.devices.tiles.get(self.devices.selected).map(|t| format!("{}/{}", t.key, c.id));
                let live = slider_key.as_ref().and_then(|k| self.slider_live.get(k)).copied();
                let now = live.or(c.current.as_f64()).unwrap_or(c.min.unwrap_or(0.0));
                let slider = slider_key.as_ref().and_then(|k| self.control_sliders.get(k).cloned());
                let shown = match (&c.zero_label, now <= c.min.unwrap_or(0.0)) {
                    (Some(label), true) => crate::i18n::lookup(label).map(str::to_string).unwrap_or_else(|| label.clone()),
                    _ => format!("{now:.places$}{unit}"),
                };
                let row = Self::control_slider_row(slider, shown, cx);
                match slider_key {
                    Some(key) if c.unit.as_deref() == Some("DPI") => {
                        let step = c.step.unwrap_or(1.0);
                        let range = (c.min.unwrap_or(0.0), c.max.unwrap_or(f64::MAX));
                        let button = |sign: f64, label: &'static str, cx: &mut Context<Self>| {
                            let (id, key) = (c.id.clone(), key.clone());
                            let next = (now + sign * step).clamp(range.0, range.1);
                            Button::new(SharedString::from(format!("step{label}-{id}")))
                                .compact()
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.schedule_control(id.clone(), key.clone(), next, serde_json::json!(next), cx)
                                }))
                        };
                        let less = button(-1.0, "−", cx);
                        let more = button(1.0, "+", cx);
                        h_flex().gap_2().items_center().child(less).child(row).child(more).into_any_element()
                    }
                    _ => row,
                }
            }
            "text" => self.render_text_control(c, cx),
            "color" => self.render_color_control(c),
            "openImage" => {
                let in_profile = self.editing_profile().is_some();
                let uploading = self.devices.writing.as_deref() == Some(id.as_str());
                let slot_key = self
                    .devices
                    .tiles
                    .get(self.devices.selected)
                    .map(|t| format!("{}/{}", t.key, c.id))
                    .unwrap_or_default();
                let slots = self.text_controls.image_slots.get(&slot_key);
                let has_main = slots.is_some_and(|s| s[0].is_some());
                let count = slots.map(|s| s.iter().filter(|p| p.is_some()).count()).unwrap_or(0);
                let button_label = if uploading {
                    crate::i18n::t("Uploading…").to_string()
                } else if count > 0 {
                    crate::i18n::tf(
                        if count == 1 { "Upload {count} visual" } else { "Upload {count} visuals" },
                        &[("count", &count.to_string())],
                    )
                } else {
                    crate::i18n::t("Upload").to_string()
                };
                unfolded = Some(self.render_dongle_slots(c, in_profile || uploading, cx));
                let upload_key = slot_key.clone();
                Button::new(SharedString::from(format!("btn-{id}")))
                    .compact()
                    .primary()
                    .label(button_label)
                    .disabled(in_profile || uploading || !has_main)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.upload_dongle_slots(id.clone(), upload_key.clone(), cx);
                    }))
                    .into_any_element()
            }
            "button" | "saveFile" | "openFile" => {
                let label = c.options.first().map(|o| o.label.clone()).unwrap_or_else(|| c.label.clone());
                let label = crate::i18n::lookup(&label).map(str::to_string).unwrap_or(label);
                let (kind, value) = (c.kind.clone(), c.options.first().map(|o| o.value.clone()).unwrap_or(c.current.clone()));
                // One-shot hardware/file actions (e.g. dongle image upload/delete,
                // sensor reset, layout import/export) are not per-game profile settings.
                let in_profile = self.editing_profile().is_some();
                Button::new(SharedString::from(format!("btn-{id}")))
                    .compact()
                    .label(label)
                    .disabled(in_profile)
                    .on_click(cx.listener(move |this, _, _, cx| match kind.as_str() {
                        "saveFile" => this.save_control_file(id.clone(), value.as_str().unwrap_or("layout.json").to_string(), cx),
                        "openFile" => this.open_control_file(id.clone(), cx),
                        _ => this.set_control(id.clone(), value.clone(), cx),
                    }))
                    .into_any_element()
            }
            "shortcut" => self.render_shortcut_control(c, cx),
            "stepped" => {
                let slider_key = self.devices.tiles.get(self.devices.selected).map(|t| format!("{}/{}", t.key, c.id));
                let live = slider_key.as_ref().and_then(|k| self.slider_live.get(k)).copied();
                let index = live
                    .map(|v| v as usize)
                    .or_else(|| c.options.iter().position(|o| o.value == c.current))
                    .unwrap_or(0);
                let slider = slider_key.and_then(|k| self.control_sliders.get(&k).cloned());
                Self::control_slider_row(
                    slider,
                    c.options
                        .get(index)
                        .map(option_label)
                        .unwrap_or_default(),
                    cx,
                )
            }
            "choice" if inline_choice => {
                let mut row = segmented(cx).justify_end();
                for option in &c.options {
                    let value = option.value.clone();
                    let sent = value.clone();
                    let cid = id.clone();
                    row = row.child(self.chip(
                        format!("{id}-{}", option.label),
                        option_label(option),
                        c.current == value,
                        cx,
                        move |this, cx| this.set_control(cid.clone(), sent.clone(), cx),
                    ));
                }
                row.into_any_element()
            }
            // Longer lists (> 4 options, or wide labels like duration presets):
            // a dropdown button showing the current value that unfolds the
            // options below without squeezing the setting label.
            "choice" => {
                let open = self.devices.expanded.as_deref() == Some(id.as_str());
                let shown = c
                    .options
                    .iter()
                    .find(|o| o.value == c.current)
                    .map(option_label)
                    .unwrap_or_else(|| crate::i18n::t(if c.current.is_null() { "Choose" } else { "Custom" }).to_string());
                let shown = match offer.as_ref().filter(|_| has_macro) {
                    Some((spec, target, _)) => self.macro_label(spec, *target),
                    None => shown,
                };
                if open {
                    let mut grid = segmented(cx).justify_end().self_end();
                    for option in &c.options {
                        let (cid, sent) = (id.clone(), option.value.clone());
                        grid = grid.child(self.chip(
                            format!("{id}-{}", option.label),
                            option_label(option),
                            c.current == option.value && !has_macro,
                            cx,
                            move |this, cx| {
                                this.devices.expanded = None;
                                this.set_control(cid.clone(), sent.clone(), cx)
                            },
                        ));
                    }
                    if let Some((spec, target, name)) = offer.clone() {
                        grid = grid.child(self.chip(format!("{id}-macro"), if has_macro { "Edit macro".into() } else { "Macro…".into() }, has_macro, cx, move |this, cx| {
                            this.devices.expanded = None;
                            this.open_macro(spec.clone(), target, name.clone(), cx)
                        }));
                    }
                    unfolded = Some(grid.into_any_element());
                }
                let toggle_id = id.clone();
                Button::new(SharedString::from(format!("choose-{id}")))
                    .compact()
                    .label(format!("{shown}  {}", if open { "▴" } else { "▾" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.devices.expanded =
                            if this.devices.expanded.as_deref() == Some(toggle_id.as_str()) { None } else { Some(toggle_id.clone()) };
                        cx.notify();
                    }))
                    .into_any_element()
            }
            _ => div()
                .text_sm()
                .text_color(muted)
                .child(c.current.as_str().map(info_value).unwrap_or_else(|| c.current.to_string()))
                .into_any_element(),
        };
        let row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .items_center()
            .justify_between()
            .child(label_block)
            .child(control);
        match unfolded {
            Some(options) => div().flex().flex_col().gap_2().child(row).child(options).into_any_element(),
            None => row.into_any_element(),
        }
    }

    /// Logitech button remapping: the buttons of the profile the mouse is
    /// running, each assignable to any action the protocol knows. Changes are
    /// written to that profile in the mouse's own memory (the library verifies
    /// the write and restores the old sector if it fails), so the mouse has to
    /// be running its stored profiles, i.e. in Onboard mode.
    pub(super) fn render_logitech_buttons(&self, r: &DeviceReadout, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = Hsla { a: 0.55, ..cx.theme().border };
        let surface = Hsla { a: 0.82, ..cx.theme().sidebar };
        let onboard_mode = r.mode.as_deref() == Some("Onboard");
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();
        let note = |text: &str| div().text_sm().text_color(muted).child(crate::i18n::lookup(text).map(str::to_string).unwrap_or_else(|| text.to_string()));

        let editing = self.editing_profile();
        let key = editing.as_ref().map(|(_, device)| device).or(self.devices.open.as_ref());
        let lent = key.and_then(|key| self.lent_to_game.get(key));
        let buttons = self.stored_buttons(key.map_or("", String::as_str));
        if let Some(game) = self.buttons_locked_by() {
            return col
                .child(note(&crate::i18n::tf("Locked while {game} is running - your game profile is in control.", &[("game", &game)])))
                .into_any_element();
        }
        if !onboard_mode && !(lent.is_some() && self.running_onboard().is_some()) {
            if let Some(card) = self.render_host_buttons(r, cx) {
                col = col.child(card);
                if editing.is_some() {
                    return col.into_any_element();
                }
            }
            return col
                .child(note(
                    "Button changes are saved into the mouse's stored profile, which only runs in Onboard memory mode. The mouse is currently under software control.",
                ))
                .child(
                    Button::new("buttons-onboard")
                        .label(crate::i18n::t("Switch to Onboard memory mode"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.onboard_action("mode", serde_json::json!("Onboard"), cx)
                        })),
                )
                .into_any_element();
        }
        let Some(read) = self.onboard() else {
            return col
                .child(note(if self.devices.onboard_loading {
                    "Reading the mouse's buttons…"
                } else {
                    "Buttons haven't been read yet."
                }))
                .into_any_element();
        };
        let Some(running) = read.profiles.iter().find(|p| p.is_current) else {
            return col.child(note("No stored profile is running.")).into_any_element();
        };

        let label_of = |value: &str| command_label(read, value);
        // G-Shift is the mouse's own layer, so game profiles (which save the
        // standard layer only) don't offer it.
        let has_gshift = !running.g_shift_assignments.is_empty() && self.editing_profile().is_none();
        let gshift = has_gshift && self.devices.button_gshift;
        let prefix = if gshift { GSHIFT_ID } else { BUTTON_ID };
        let currents =
            if gshift { layer_commands(&running.g_shift_assignments) } else { self.shown_button_commands(running) };
        if has_gshift {
            let layers = segmented(cx)
                .child(self.chip("buttons-layer-standard".into(), "Standard".into(), !gshift, cx, |this, cx| {
                    this.devices.button_gshift = false;
                    cx.notify();
                }))
                .child(self.chip("buttons-layer-gshift".into(), "G-Shift".into(), gshift, cx, |this, cx| {
                    this.devices.button_gshift = true;
                    cx.notify();
                }));
            col = col.child(layers);
            if gshift {
                col = col.child(note("What each button does while the button set to G-Shift is held."));
            }
        }
        let mut card = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(surface)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(if gshift {
                        crate::i18n::tf("Profile {n} - G-Shift buttons", &[("n", &running.sector.to_string())])
                    } else {
                        crate::i18n::tf("Profile {n} - buttons", &[("n", &running.sector.to_string())])
                    }),
            );
        // Macros and the button picture work on the standard layer only.
        let button_macros = self.button_macro_spec(r).filter(|_| !gshift);
        let maps = if r.onboard_profiles_writable && !gshift { self.open_button_maps() } else { Vec::new() };
        let mut marked: Vec<Vec<super::button_map::MapButton>> = maps.iter().map(|_| Vec::new()).collect();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut shown_order: Vec<(usize, &String)> = currents.iter().enumerate().collect();
        shown_order.sort_by_key(|(n, _)| buttons.printed(*n));
        for (n, current) in shown_order {
            let label = buttons.name(n);
            let offer = button_macros.as_ref().and_then(|spec| {
                let row = if spec.takeover { buttons.macro_row(n) } else { n };
                super::macro_panel::row_target(spec, row).map(|t| (spec.clone(), t, label.clone()))
            });
            let shown = super::macro_panel::row_label(
                offer.as_ref().map(|(spec, target, _)| (spec, *target)),
                |target| self.has_takeover_macro(target),
                label_of(current),
            );
            let shown = match offer.as_ref().filter(|_| shown == "Macro") {
                Some((spec, target, _)) => self.macro_label(spec, *target),
                None => shown,
            };
            if let Some(at) = maps.iter().position(|(_, map)| map.marks(n)) {
                marked[at].push(super::button_map::MapButton { n, printed: buttons.printed(n), label, shown, offer });
            } else if r.onboard_profiles_writable {
                // The whole row opens the button's picker (render_button_modal).
                let id = format!("{prefix}{n}");
                let hover = Hsla { a: 0.06, ..fg };
                rows.push(
                    h_flex()
                        .id(SharedString::from(format!("choose-{id}")))
                        .justify_between()
                        .items_center()
                        .gap_4()
                        .px_2()
                        .py_1p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child(div().text_sm().text_color(fg).child(label))
                        .child(div().text_sm().text_color(muted).child(format!("{shown}  ›")))
                        .on_click(cx.listener(move |this, _, _, cx| this.pick_button(n, gshift, offer.clone(), cx)))
                        .into_any_element(),
                );
            } else {
                let binding = shown;
                rows.push(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_4()
                        .child(div().text_sm().text_color(fg).child(label))
                        .child(div().text_sm().text_color(muted).child(binding))
                        .into_any_element(),
                );
            }
        }
        for ((path, map), buttons) in maps.into_iter().zip(marked).filter(|(_, buttons)| !buttons.is_empty()) {
            card = card.child(self.render_button_map(path, &map, buttons, false, cx));
        }
        card = card.children(rows);
        if r.onboard_profiles_writable && !gshift {
            // The rescue shortcut fixes the mouse itself, not a saved game profile.
            let live_left = button_commands(running).into_iter().next().filter(|_| self.editing_profile().is_none());
            if let Some(note) = live_left.and_then(|c| left_click_note(c != "Left click")) {
                card = card.child(div().text_xs().text_color(cx.theme().primary).child(note));
            }
            // Two buttons doing the same thing is usually a slip.
            let mut same: Vec<(&str, Vec<String>)> = Vec::new();
            for (n, current) in currents.iter().enumerate() {
                if matches!(current.as_str(), "Disabled" | "Custom" | "Macro") {
                    continue;
                }
                match same.iter_mut().find(|(c, _)| *c == current.as_str()) {
                    Some((_, names)) => names.push(buttons.name(n)),
                    None => same.push((current.as_str(), vec![buttons.name(n)])),
                }
            }
            for (current, names) in same.iter().filter(|(_, names)| names.len() > 1) {
                card = card.child(
                    div().text_xs().text_color(cx.theme().warning).child(crate::i18n::tf(
                        "{names} both do {action}.",
                        &[("names", &names.join(crate::i18n::t(" and "))), ("action", &label_of(current))],
                    )),
                );
            }
            let changed: Vec<(String, &'static str)> = currents
                .iter()
                .enumerate()
                .filter_map(|(n, current)| Some((n, buttons.default(n).filter(|default| current != default)?)))
                .map(|(n, default)| (format!("{BUTTON_ID}{n}"), default))
                .collect();
            if !changed.is_empty() {
                let reset_label =
                    if buttons.default(currents.len() - 1).is_none() { "Reset the first 5 buttons" } else { "Reset all buttons" };
                // The shown assignments update only once a write lands, so a
                // reset picked mid-write could skip a button that is about to change.
                let writing = self.editing_profile().is_none()
                    && (self.devices.writing.is_some() || !self.devices.queued.is_empty());
                card = card.child(
                    h_flex().justify_end().child(
                        Button::new("buttons-reset-all").compact().label(crate::i18n::t(reset_label)).disabled(writing).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.devices.expanded = None;
                                // Each write waits its turn behind the one before.
                                for (id, default) in &changed {
                                    this.set_control(id.clone(), serde_json::json!(default), cx);
                                }
                            },
                        )),
                    ),
                );
            }
        }
        let footer = if r.onboard_profiles_writable {
            crate::i18n::t("Saved to the mouse's memory. Pick a button to give it a command, a shortcut or a media key.").to_string()
        } else {
            let fmt = r
                .onboard_profile_format_id
                .map(|id| crate::i18n::tf(" (format {id})", &[("id", &id.to_string())]))
                .unwrap_or_default();
            crate::i18n::tf(
                "Read-only: writing onboard button assignments isn't verified yet for this mouse's profile format{fmt}.",
                &[("fmt", &fmt)],
            )
        };
        col = col.child(card).child(note(&footer));
        if self.devices.writing.is_some() {
            col = col.child(note(crate::i18n::t(self.progress_label("Saving…"))));
        }
        col.into_any_element()
    }

    fn buttons_locked_by(&self) -> Option<String> {
        if self.editing_profile().is_some() {
            return None;
        }
        let key = self.devices.open.as_ref()?;
        self.lent_to_game.get(key).cloned().or_else(|| {
            let held = crate::profiles::restores().get(key).is_some_and(|p| p.controls.keys().any(|id| id.starts_with(BUTTON_ID)));
            self.profile_overrides.iter().find(|o| &o.device == key).map(|o| o.game_name.clone()).filter(|_| held)
        })
    }

    fn render_host_buttons(&self, r: &DeviceReadout, cx: &mut Context<Self>) -> Option<AnyElement> {
        let spec = self.button_macro_spec(r).filter(|spec| spec.takeover && r.mode.as_deref() == Some("Host"))?;
        let (fg, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
        let hover = Hsla { a: 0.06, ..fg };
        let mut buttons = self.host_buttons(&spec);
        if buttons.iter().all(|button| button.offer.is_none()) {
            return None;
        }
        let mut card = super::widgets::panel(cx).child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Macros")));
        let hint = self.host_hint(r, &buttons);
        for (path, map) in super::button_map::with_offers(self.open_button_maps(), &buttons) {
            let (marked, rest): (Vec<_>, Vec<_>) = buttons.into_iter().partition(|button| map.marks(button.n));
            buttons = rest;
            if !marked.is_empty() {
                card = card.child(self.render_button_map(path, &map, marked, true, cx));
            }
        }
        let rows = buttons.into_iter().map(|button| {
            let row = h_flex()
                .id(SharedString::from(format!("host-button-{}", button.n)))
                .justify_between()
                .items_center()
                .gap_4()
                .px_2()
                .py_1p5()
                .rounded_lg();
            let Some((spec, target, name)) = button.offer else {
                return row
                    .child(div().text_sm().text_color(muted).child(button.label))
                    .child(div().text_sm().text_color(muted).child(button.shown))
                    .into_any_element();
            };
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(div().text_sm().text_color(fg).child(button.label))
                .child(div().text_sm().text_color(muted).child(format!("{}  ›", button.shown)))
                .on_click(cx.listener(move |this, _, _, cx| this.open_macro(spec.clone(), target, name.clone(), cx)))
                .into_any_element()
        });
        card = card.children(rows.collect::<Vec<_>>());
        let about = crate::i18n::lookup(&spec.note).map(str::to_string).unwrap_or(spec.note);
        card = card.child(div().text_xs().text_color(muted).child(about));
        card = card.children(hint.map(|hint| div().text_xs().text_color(muted).child(crate::i18n::t(hint))));
        Some(card.into_any_element())
    }

    pub(super) fn host_hint(&self, r: &DeviceReadout, buttons: &[super::button_map::MapButton]) -> Option<&'static str> {
        let on_side = |target: i64| crate::macro_runner::HOST_BUTTONS.iter().any(|control| i64::from(*control) == target);
        let only_side = buttons.iter().filter_map(|button| button.offer.as_ref()).all(|(_, target, _)| on_side(*target));
        let on_the_mouse = r.tabs.macros.as_ref().is_some_and(|spec| !spec.takeover);
        let more = r.onboard_profiles_writable && (on_the_mouse || self.editing_profile().is_some());
        only_side.then_some(if more { MORE_ONBOARD } else { ONLY_SIDE })
    }

    /// The picker for the Logitech button whose row was clicked, over the whole
    /// device page; none while no button is picked. Choosing closes it.
    pub(super) fn render_button_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.devices.expanded.clone().filter(|_| self.buttons_locked_by().is_none())?;
        let (gshift, n) = match id.strip_prefix(GSHIFT_ID) {
            // Game profiles save the standard layer only, so a G-Shift picker
            // left open from the device page must not edit one.
            Some(_) if self.editing_profile().is_some() => return None,
            Some(n) => (true, n.parse::<usize>().ok()?),
            None => (false, id.strip_prefix(BUTTON_ID)?.parse::<usize>().ok()?),
        };
        let device = self.editing_profile().map(|(_, device)| device).or_else(|| self.devices.open.clone())?;
        let buttons = self.stored_buttons(&device);
        let read = self.onboard()?;
        let running = read.profiles.iter().find(|p| p.is_current)?;
        let current = if gshift { layer_commands(&running.g_shift_assignments) } else { self.shown_button_commands(running) }
            .get(n)?
            .clone();
        let now = match &self.macros.offer {
            Some((spec, target, _)) if current == "Macro" || spec.takeover && self.has_takeover_macro(*target) => self.macro_label(spec, *target),
            _ => command_label(read, &current),
        };
        let (fg, muted, border) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().border);
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            this.devices.expanded = None;
            this.devices.button_heard = None;
            this.macros.tab = false;
            cx.notify();
        };
        let tabs = self.macros.offer.clone().map(|(spec, target, _)| {
            let on_macro = self.macros.tab;
            segmented(cx)
                .child(self.chip("button-tab-actions".into(), "Actions".into(), !on_macro, cx, |this, cx| {
                    this.macros.tab = false;
                    cx.notify();
                }))
                .child(self.chip("button-tab-macro".into(), "Macro".into(), on_macro, cx, move |this, cx| {
                    if !this.macros.tab {
                        this.start_macro(&spec, target, cx);
                        this.macros.tab = true;
                    }
                    cx.notify();
                }))
        });
        let panel = div()
            .id("button-modal")
            .w(px(640.))
            .max_w_full()
            .max_h(relative(0.88))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_xl()
            .border_1()
            .border_color(Hsla { a: 0.65, ..border })
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .justify_between()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(if gshift { crate::i18n::tf("{name} (G-Shift)", &[("name", &buttons.name(n))]) } else { buttons.name(n) }))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::tf("Now: {now}", &[("now", &now)]))),
                    )
                    .child(Button::new("button-modal-close").compact().label(crate::i18n::t("Close")).on_click(cx.listener(move |this, _, _, cx| close(this, cx)))),
            )
            .children(tabs)
            // Only the commands scroll; the name and Close stay in view.
            .child(
                div()
                    .id("button-modal-commands")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(match self.macros.offer.clone().filter(|_| self.macros.tab) {
                        Some((spec, target, _)) => div().pl_2().pb_2().child(self.render_macro_tab(&spec, target, cx)).into_any_element(),
                        None => self.render_button_commands(&id, &current, if gshift { Some("Disabled") } else { buttons.default(n) }, read, cx),
                    }),
            );
        Some(
            div()
                .id("button-modal-backdrop")
                .absolute()
                .inset_0()
                // The page behind takes no clicks or scrolling while this is open.
                .occlude()
                .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.65 })
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(panel)
                .into_any_element(),
        )
    }

    /// One button's choices: a box to record a key or
    /// shortcut, a reset to what the button does out of the box, and every
    /// command by group.
    fn render_button_commands(
        &self,
        id: &str,
        current: &str,
        default: Option<&'static str>,
        read: &crate::hid::OnboardProfiles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let mut panel = div().flex().flex_col().gap_3().pl_2().pb_2();
        if let Some(handle) = self.devices.button_listen.clone() {
            let heard = self.devices.button_heard.as_ref().filter(|(at, _)| at == id).map(|(_, text)| text.clone());
            let shown = heard
                .as_deref()
                .map(shortcut_label)
                .unwrap_or_else(|| crate::i18n::t("Record a key or shortcut: click, then press it").to_string());
            let (focus, at, alone_at) = (handle.clone(), id.to_string(), id.to_string());
            let boxed = div()
                .id(SharedString::from(format!("listen-{id}")))
                .track_focus(&handle)
                .flex_1()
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
                    if let Some(text) = recorded(&event.keystroke) {
                        this.devices.button_heard = Some((at.clone(), text));
                        cx.notify();
                    } else if !is_modifier_key(&event.keystroke.key) {
                        this.devices.button_heard = None;
                        cx.notify();
                    }
                }))
                .on_modifiers_changed(cx.listener(move |this, event: &gpui_kit::ModifiersChangedEvent, _, cx| {
                    let before = std::mem::replace(&mut this.devices.button_mods, event.modifiers);
                    if let Some(text) = super::receiver_panel::modifiers_alone(event.modifiers, before) {
                        this.devices.button_heard = Some((alone_at.clone(), text));
                        cx.notify();
                    }
                }));
            let cid = id.to_string();
            let assign = Button::new(SharedString::from(format!("assign-{id}")))
                .compact()
                .label(crate::i18n::t("Assign"))
                .disabled(heard.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some((_, text)) = this.devices.button_heard.take() {
                        this.devices.expanded = None;
                        this.set_control(cid.clone(), serde_json::json!(text), cx);
                    }
                }));
            let mut row = h_flex().gap_2().items_center().child(boxed).child(assign);
            if let Some(default) = default.filter(|d| *d != current) {
                let cid = id.to_string();
                row = row.child(Button::new(SharedString::from(format!("reset-{id}"))).compact().label(crate::i18n::t("Reset")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.devices.expanded = None;
                        this.set_control(cid.clone(), serde_json::json!(default), cx);
                    }),
                ));
            }
            panel = panel.child(row);
        }
        for section in &read.commands {
            let mut chips = segmented(cx);
            for option in &section.options {
                let (cid, (sent, label)) = (id.to_string(), local_command(option));
                chips = chips.child(self.chip(
                    format!("{id}-{}", option.label),
                    label,
                    sent.as_str() == Some(current),
                    cx,
                    move |this, cx| {
                        this.devices.expanded = None;
                        this.set_control(cid.clone(), sent.clone(), cx)
                    },
                ));
            }
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(crate::i18n::lookup(&section.title).map(str::to_string).unwrap_or_else(|| section.title.clone())))
                    .child(chips),
            );
        }
        panel.into_any_element()
    }

    /// The mouse's own stored profiles (Logitech): which one runs, and whether
    /// the mouse runs them at all. Read-only apart from switching - editing a
    /// profile writes flash, and the library flags that sequence as unproven.
    pub(super) fn render_onboard_profiles(&self, r: &DeviceReadout, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = Hsla { a: 0.55, ..cx.theme().border };
        let surface = Hsla { a: 0.82, ..cx.theme().sidebar };
        let accent = cx.theme().primary;
        let ink = cx.theme().foreground;
        let onboard_mode = r.mode.as_deref() == Some("Onboard");
        let busy = self.devices.writing.is_some();
        let card = || {
            div().flex().flex_col().gap_2().p_4().rounded_xl().border_1().border_color(border).bg(surface)
        };
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();

        col = col.child(
            card().child(
                h_flex()
                    .gap_4()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Onboard memory mode")))
                            .child(div().text_xs().text_color(muted).child(crate::i18n::t(if onboard_mode {
                                "The mouse is running its own stored profile. DPI, polling rate and lift-off changes are saved into that profile."
                            } else {
                                "Software is controlling the mouse, so its stored profiles are bypassed. Changing DPI or polling rate in this app while the mouse can't save them into its profile puts it in this mode."
                            }))),
                    )
                    .child(
                        Switch::new("onboard-mode")
                            .checked(onboard_mode)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.onboard_action("mode", serde_json::json!(if *on { "Onboard" } else { "Host" }), cx)
                            })),
                    ),
            ),
        );

        match self.onboard() {
            None => {
                col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(if self.devices.onboard_loading {
                    "Reading the mouse's profiles…"
                } else {
                    "Profiles haven't been read yet."
                })));
            }
            Some(list) => {
                let mut rows = div().flex().flex_col().gap_2();
                for p in &list.profiles {
                    let sector = p.sector;
                    let title = p.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| crate::i18n::tf("Profile {n}", &[("n", &p.sector.to_string())]));
                    let running = p.is_current && onboard_mode;
                    let dpis: Vec<String> = p
                        .dpi_stages
                        .iter()
                        .filter_map(|s| s.get("x").and_then(|v| v.as_f64()))
                        .filter(|d| *d > 0.0)
                        .map(|d| format!("{d:.0}"))
                        .collect();
                    let mut facts = Vec::new();
                    if !dpis.is_empty() {
                        facts.push(format!("DPI {}", dpis.join(" · ")));
                    }
                    if let Some(hz) = p.report_rate_wireless.or(p.report_rate_wired) {
                        facts.push(format!("{hz} Hz"));
                    }
                    if !p.button_assignments.is_empty() {
                        facts.push(crate::i18n::tf("{n} buttons", &[("n", &p.button_assignments.len().to_string())]));
                    }
                    if !p.crc_valid {
                        facts.push(crate::i18n::t("checksum mismatch").to_string());
                    }
                    rows = rows.child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(if running { cx.theme().primary } else { border })
                            .when(running, |this| this.bg(Hsla { a: 0.10, ..cx.theme().primary }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(match self.profile_name.as_ref().filter(|(s, _)| *s == sector) {
                                                Some((_, input)) => div()
                                                    .w(px(220.))
                                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| this.save_profile_name(cx)))
                                                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                                        if event.keystroke.key == "escape" {
                                                            this.profile_name = None;
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(gpui_kit::component::input::Input::new(input).small())
                                                    .into_any_element(),
                                                None => h_flex()
                                                    .gap_1()
                                                    .items_center()
                                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(title.clone()))
                                                    .when(r.onboard_profiles_writable && p.crc_valid && !busy, |row| {
                                                        let current = p.name.clone().unwrap_or_default();
                                                        row.child(
                                                            Button::new(SharedString::from(format!("rename-profile-{sector}")))
                                                                .ghost()
                                                                .xsmall()
                                                                .icon(IconName::Pencil)
                                                                .tooltip(crate::i18n::t("Rename"))
                                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                                    this.start_profile_rename(sector, current.clone(), window, cx)
                                                                })),
                                                        )
                                                    })
                                                    .into_any_element(),
                                            })
                                            .when(running, |row| row.child(accent_badge("Running", accent, ink)))
                                            .when(!p.enabled, |row| row.child(Tag::secondary().small().child(crate::i18n::t("Disabled")))),
                                    )
                                    .child(div().text_xs().text_color(muted).child(facts.join("  ·  "))),
                            )
                            .when(r.onboard_profiles_writable && !running && p.crc_valid, |row| {
                                let enabled = p.enabled;
                                row.child(
                                    Button::new(SharedString::from(format!("enable-profile-{sector}")))
                                        .compact()
                                        .ghost()
                                        .label(crate::i18n::t(if enabled { "Turn off" } else { "Turn on" }))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.ask_before_onboard(
                                                "enable",
                                                serde_json::json!({ "sector": sector, "enabled": !enabled }),
                                                crate::i18n::t(if enabled { "Turn this profile off?" } else { "Turn this profile on?" }),
                                                crate::i18n::t("This rewrites the mouse's profile list in its flash memory."),
                                                crate::i18n::t(if enabled { "Turn off" } else { "Turn on" }),
                                                cx,
                                            )
                                        })),
                                )
                            })
                            .when(p.enabled && !running && p.crc_valid, |row| {
                                row.child(
                                    Button::new(SharedString::from(format!("use-profile-{sector}")))
                                        .compact()
                                        .label(crate::i18n::t(if busy { self.progress_label("Switching…") } else { "Use" }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.onboard_action("useProfile", serde_json::json!(sector), cx)
                                        })),
                                )
                            })
                            .when(p.enabled && !p.crc_valid, |row| {
                                row.child(Tag::secondary().small().child(crate::i18n::t("Bad checksum")))
                            }),
                    );
                }
                let has_bad_crc = list.profiles.iter().any(|p| p.enabled && !p.crc_valid);
                col = col.child(card().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Stored profiles"))).child(rows));
                if has_bad_crc {
                    col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t(
                        "Profiles with a checksum mismatch can't be activated here because the mouse refuses corrupt slots.",
                    )));
                }
                if r.onboard_profiles_writable {
                    col = col.child(
                        div().text_xs().text_color(muted).child(crate::i18n::t(
                            "DPI stages for the running profile are on the Performance tab. Turning a profile on or off rewrites the mouse's flash memory.",
                        )),
                    );
                } else {
                    let fmt = r
                        .onboard_profile_format_id
                        .map(|id| crate::i18n::tf(" (format {id})", &[("id", &id.to_string())]))
                        .unwrap_or_default();
                    col = col.child(div().text_xs().text_color(muted).child(crate::i18n::tf(
                        "Switching profiles and onboard mode works, but editing stored profile contents isn't verified yet for this mouse's profile format{fmt}.",
                        &[("fmt", &fmt)],
                    )));
                }
            }
        }
        if r.onboard_factory {
            col = col.child(
                card().child(
                    h_flex()
                        .gap_4()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Factory profiles")))
                                .child(div().text_xs().text_color(muted).child(crate::i18n::t(
                                    "Writes Logitech's default profiles into the mouse, replacing every stored profile. Also sets up a mouse that has none yet.",
                                ))),
                        )
                        .child(
                            Button::new("factory-profiles")
                                .compact()
                                .label(crate::i18n::t("Restore"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ask_before_onboard(
                                        "factory",
                                        serde_json::Value::Null,
                                        crate::i18n::t("Restore the factory profiles?"),
                                        crate::i18n::t("Every stored profile is erased: DPI stages, polling rates, buttons, lighting and names. Logitech's defaults are written back with profile 1 running. This can't be undone."),
                                        crate::i18n::t("Restore"),
                                        cx,
                                    )
                                })),
                        ),
                ),
            );
        }
        if let Some(error) = &self.devices.write_error {
            col = col.child(div().text_sm().text_color(cx.theme().danger).child(crate::i18n::lookup(error).map(str::to_string).unwrap_or_else(|| error.clone())));
        }
        col.into_any_element()
    }

    /// The Buttons, Lighting and Advanced tabs. Controls come from the shared
    /// JS (`js/controls.ts`), so any brand's extras appear without Rust knowing them.
    pub(super) fn render_extra_tab(&self, r: &DeviceReadout, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = Hsla { a: 0.55, ..cx.theme().border };
        let surface = Hsla { a: 0.82, ..cx.theme().sidebar };
        let busy = self.devices.writing.is_some();
        if self.devices.tab == DeviceTab::Profiles {
            return self.render_onboard_profiles(r, cx);
        }
        if self.devices.tab == DeviceTab::Receiver && !r.tabs.receiver.is_empty() {
            return self.render_receiver(&r.tabs.receiver, cx);
        }
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();
        let placeholder = |text: &str| div().text_sm().text_color(muted).child(crate::i18n::lookup(text).map(str::to_string).unwrap_or_else(|| text.to_string())).into_any_element();

        let sections: Option<&Vec<crate::hid::Section>> = match self.devices.tab {
            DeviceTab::Buttons => Some(&r.tabs.buttons),
            DeviceTab::Advanced => Some(&r.tabs.advanced),
            DeviceTab::Lighting if !r.tabs.keyboard_lighting.is_empty() => Some(&r.tabs.keyboard_lighting),
            DeviceTab::Lighting if !r.tabs.lighting_sections.is_empty() => Some(&r.tabs.lighting_sections),
            _ => None,
        };
        // The magnetic buttons lead the Buttons tab.
        let magnetic = r.tabs.magnetic.as_ref().filter(|_| self.devices.tab == DeviceTab::Buttons);
        if let Some(magnetic) = magnetic {
            col = col.child(self.render_magnetic(magnetic, cx));
        }
        let hits = r.tabs.hits_travel.as_ref().filter(|_| self.devices.tab == DeviceTab::Advanced && self.editing_profile().is_none());
        if let Some(hits) = hits {
            let travel = super::travel_panel::Travel::from_hits(hits);
            col = col.child(
                super::widgets::panel(cx)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Live press depth")))
                    .child(self.render_travel(&travel, cx)),
            );
        }
        // The stored profile's remapper, where the driver offers no other.
        let stored_buttons = self.devices.tab == DeviceTab::Buttons
            && r.onboard_profiles
            && !r.tabs.buttons.iter().flat_map(|s| &s.controls).any(|c| {
                ["logi.button.", "gen.button/"].iter().any(|prefix| c.id.starts_with(prefix))
            });
        if stored_buttons {
            col = col.child(self.render_logitech_buttons(r, cx));
        }
        // An MX-style remap (0x1B04) that took the left click (0x50) away.
        // Outside the Games editor only: there `r` carries the profile's saved
        // values, and the rescue shortcut changes the mouse, not the profile.
        let mx_left_moved = self.devices.tab == DeviceTab::Buttons
            && self.editing_profile().is_none()
            && r.tabs.controls().any(|c| c.id == "logi.remap.80" && c.current != serde_json::json!(80));
        if let Some(note) = left_click_note(mx_left_moved) {
            col = col.child(div().text_xs().text_color(cx.theme().primary).child(note));
        }
        if let Some(sections) = sections {
            let game_macros = self
                .editing_profile()
                .and(r.tabs.macros.as_ref())
                .and_then(super::macro_panel::for_game_profile);
            let macros = if self.editing_profile().is_some() { game_macros.as_ref() } else { r.tabs.macros.as_ref() }
                .filter(|m| self.devices.tab == DeviceTab::Buttons && super::macro_panel::usable(m) && !m.inline);
            if sections.is_empty() && !stored_buttons && magnetic.is_none() && macros.is_none() {
                return placeholder(if self.devices.tab == DeviceTab::Buttons {
                    "No reconfigurable buttons are exposed by this device's driver."
                } else {
                    "No brand-specific settings are exposed by this device's driver."
                });
            }
            let mut rest = sections.as_slice();
            while let Some((section, after)) = rest.split_first() {
                rest = after;
                // A left and a right section with the same job go side by side.
                if let Some((right, after)) = after.split_first() {
                    if section.title == "Left button" && right.title == "Right button" {
                        col = col.child(self.render_section_pair(section, right, cx));
                        rest = after;
                        continue;
                    }
                }
                if super::curve_panel::is_curve(section) {
                    col = col.child(self.render_curve(section, cx));
                    continue;
                }
                let mut card = panel(cx)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::lookup(&section.title).map(str::to_string).unwrap_or_else(|| section.title.clone())));
                let button_macros = self.button_macro_spec(r);
                for (i, control) in section.controls.iter().enumerate() {
                    if i > 0 {
                        card = card.child(divider(cx));
                    }
                    let target = control
                        .id
                        .strip_prefix("logi.remap.")
                        .and_then(|cid| cid.parse::<i64>().ok())
                        .zip(button_macros.as_ref())
                        .and_then(|(cid, spec)| super::macro_panel::control_target(spec, cid).map(|t| (spec.clone(), t, control.label.clone())));
                    card = card.child(self.render_control_with(control, target, cx));
                }
                if section.controls.iter().any(|c| c.id.starts_with("dongle.receiverLed.")) {
                    card = card.child(divider(cx)).child(render_dongle_led_legend(section, r, cx));
                }
                col = col.child(card);
            }
            if let Some(macros) = macros {
                col = col.child(self.render_macros(macros, cx));
            }
        } else if let Some(spec) = self.light_spec(r) {
            let e = self.light_edit(&spec);
            let mode = e.mode.clone().or_else(|| spec.mode.clone());
            let in_mode = |list: &[String]| mode.as_ref().is_some_and(|m| list.contains(m));
            let card = |title: &str| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(surface)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::lookup(title).map(str::to_string).unwrap_or_else(|| title.to_string())))
            };
            // Several zones: pick one, or "All zones" to give them the same effect.
            // Game profiles store one lighting, so they keep to the first zone.
            if r.tabs.lighting_zones.len() > 1 && self.editing_profile().is_none() {
                let current = self.light_zone();
                let mut zones = segmented(cx);
                let names: Vec<String> = r.tabs.lighting_zones.iter().filter_map(|l| l.zone.clone()).collect();
                let has_all_zones = names.iter().any(|n| n.eq_ignore_ascii_case("All zones"));
                let mut options: Vec<(String, String)> = names.into_iter().map(|n| (n.clone(), n)).collect();
                if !has_all_zones {
                    options.push((ALL_ZONES.to_string(), "All zones".to_string()));
                }
                for (i, (value, label)) in options.into_iter().enumerate() {
                    let selected = current.as_deref() == Some(value.as_str()) || (current.is_none() && i == 0);
                    zones = zones.child(self.chip(format!("light-zone-{value}"), label, selected, cx, move |this, cx| {
                        this.devices.light_zone = Some(value.clone());
                        // A staged edit belongs to the zone it was made on.
                        this.devices.staged.light = LightEdit::default();
                        cx.notify();
                    }));
                }
                col = col.child(card("Zone").child(zones));
            }
            if spec.write_only {
                col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t(
                    "Lighting is write-only on this device. The current effect is cached from the last change and may not reflect the hardware state.",
                )));
            }
            let mut effects = segmented(cx);
            for m in spec.modes.iter() {
                let spec2 = spec.clone();
                let picked = m.clone();
                effects = effects.child(self.chip(
                    format!("light-mode-{m}"),
                    m.clone(),
                    mode.as_deref() == Some(m.as_str()),
                    cx,
                    move |this, cx| this.edit_lighting(|l| l.mode = Some(picked.clone()), &spec2, cx),
                ));
            }
            let editing_game = self.editing_profile().is_some();
            let is_tartarus_light = if editing_game {
                self.profile_target()
                    .and_then(|i| self.devices.tiles.get(i))
                    .is_some_and(Tile::is_tartarus)
            } else {
                self.devices.tiles.get(self.devices.selected).is_some_and(Tile::is_tartarus)
            };
            if is_tartarus_light {
                let accent = cx.theme().primary;
                let spec_reapply = spec.clone();
                let mut effect_card = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(surface);
                let header_row = h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(crate::i18n::t("Effect")),
                    )
                    .child(if editing_game {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .border_1()
                            .border_color(Hsla { a: 0.45, ..accent })
                            .bg(Hsla { a: 0.12, ..accent })
                            .text_xs()
                            .text_color(accent)
                            .child("Game Profile · Separate from Overview")
                            .into_any_element()
                    } else {
                        Button::new("tartarus-reapply-overview")
                            .ghost()
                            .compact()
                            .label("Apply Overview Lighting")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let value = this.effective_lighting(&spec_reapply);
                                this.devices.staged.light = LightEdit::default();
                                this.write_setting("lighting", value, cx);
                            }))
                            .into_any_element()
                    });
                effect_card = effect_card.child(header_row).child(effects);
                col = col.child(effect_card);
            } else {
                col = col.child(card("Effect").child(effects));
            }

            if in_mode(&spec.color_modes) {
                col = col.child(card("Color").child(self.render_light_color(Slot::First, cx)));
            }
            if in_mode(&spec.dual_color_modes) {
                col = col.child(card("Second color").child(self.render_light_color(Slot::Second, cx)));
            }
            if in_mode(&spec.reactive_modes) && !spec.speeds.is_empty() {
                let current = e.speed.or(spec.speed);
                let mut row = segmented(cx);
                for sp in spec.speeds.iter().copied() {
                    let spec2 = spec.clone();
                    row = row.child(self.chip(
                        format!("light-speed-{sp}"),
                        format!("{sp:.0}"),
                        current.is_some_and(|c| (c - sp).abs() < 0.01),
                        cx,
                        move |this, cx| this.edit_lighting(|l| l.speed = Some(sp), &spec2, cx),
                    ));
                }
                col = col.child(card("Speed").child(row));
            }
            let levels = spec.brightness_choices(mode.as_deref());
            if !levels.is_empty() {
                let current = e.brightness.or(spec.brightness);
                let mut row = segmented(cx);
                for level in levels.iter().copied() {
                    let spec2 = spec.clone();
                    row = row.child(self.chip(
                        format!("light-brightness-{level:.0}"),
                        format!("{level:.0}%"),
                        current.is_some_and(|c| (c - level).abs() < 0.01),
                        cx,
                        move |this, cx| this.edit_lighting(|l| l.brightness = Some(level), &spec2, cx),
                    ));
                }
                col = col.child(card("Brightness").child(row));
            }
        } else {
            return placeholder("No lighting data available for this device.");
        }

        if busy && self.settings.instant_apply {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t(self.progress_label("Applying…"))));
        }
        if let Some(error) = self.page_error() {
            col = col.child(div().text_sm().text_color(cx.theme().danger).child(crate::i18n::tf("Could not apply: {error}", &[("error", error)])));
        }
        col.into_any_element()
    }
}

fn render_dongle_led_legend(section: &crate::hid::Section, r: &DeviceReadout, cx: &App) -> AnyElement {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let battery_color = r.battery.map(|battery| {
        if battery >= 75.0 {
            hex_color("#42e81b")
        } else if battery > 25.0 {
            hex_color("#ead823")
        } else {
            hex_color("#f52c17")
        }
    });
    let rate_hz = r.polling_hz.map(|hz| hz.round() as u32);
    let rate_color = rate_hz.map(|hz| match hz {
        8000 => hex_color("#00ffff"),
        4000 => hex_color("#00ff00"),
        2000 => hex_color("#ff00ff"),
        1000 => hex_color("#ffa500"),
        500 => hex_color("#e7e717"),
        250 => hex_color("#0000ff"),
        125 => hex_color("#ff0000"),
        _ => hex_color("#ffa500"),
    });

    let mut dots_row = h_flex().gap_4().items_center().flex_wrap();
    for slot in 1..=3 {
        let mode = section
            .controls
            .iter()
            .find(|c| c.id == format!("dongle.receiverLed.{slot}"))
            .and_then(|c| c.current.as_u64())
            .unwrap_or(0);
        let neutral = div().size(px(10.)).rounded_full().bg(Hsla { a: 0.25, ..muted });
        let dot = match mode {
            1 => div()
                .size(px(10.))
                .rounded_full()
                .bg(hex_color("#f5b020"))
                .border_1()
                .border_color(hex_color("#42e81b")),
            2 => match battery_color {
                Some(color) => div().size(px(10.)).rounded_full().bg(color),
                None => neutral,
            },
            3 => match rate_color {
                Some(color) => div().size(px(10.)).rounded_full().bg(color),
                None => neutral,
            },
            _ => neutral,
        };
        dots_row = dots_row.child(
            h_flex()
                .gap_2()
                .items_center()
                .child(dot)
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("LED {slot}"))),
        );
    }

    let legend_col = |title: &str, rows: Vec<(&'static str, String, bool)>| {
        let mut col = div().flex().flex_col().flex_1().min_w(px(160.)).gap_1p5();
        let translated_title = crate::i18n::lookup(title).map(str::to_string).unwrap_or_else(|| title.to_string());
        col = col.child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(translated_title));
        for (hex, label, active) in rows {
            let color = hex_color(hex);
            let translated_label = crate::i18n::lookup(&label).map(str::to_string).unwrap_or(label);
            let item = h_flex()
                .gap_2()
                .items_center()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .when(active, |d| d.border_1().border_color(color).bg(Hsla { a: 0.12, ..fg }))
                .child(div().w(px(6.)).h(px(12.)).rounded_full().bg(color))
                .child(
                    div()
                        .text_xs()
                        .when(active, |d| d.font_weight(FontWeight::BOLD).text_color(fg))
                        .when(!active, |d| d.text_color(muted))
                        .child(translated_label),
                );
            col = col.child(item);
        }
        col
    };

    let quality_col = legend_col(
        "Connection quality",
        vec![
            ("#42e81b", "Good".into(), false),
            ("#f5b020", "Normal".into(), false),
            ("#f52c17", "Poor".into(), false),
        ],
    );
    let battery_col = legend_col(
        "Mouse battery level",
        vec![
            ("#42e81b", "100%".into(), false),
            ("#ead823", "75%".into(), false),
            ("#f52c17", "25%".into(), false),
        ],
    );
    let rate_col = legend_col(
        "Report rate",
        vec![
            ("#00ffff", "8000Hz".into(), rate_hz == Some(8000)),
            ("#00ff00", "4000Hz".into(), rate_hz == Some(4000)),
            ("#ff00ff", "2000Hz".into(), rate_hz == Some(2000)),
            ("#ffa500", "1000Hz".into(), rate_hz == Some(1000)),
            ("#e7e717", "500Hz".into(), rate_hz == Some(500)),
            ("#0000ff", "250Hz".into(), rate_hz == Some(250)),
            ("#ff0000", "125Hz".into(), rate_hz == Some(125)),
        ],
    );

    div()
        .flex()
        .flex_col()
        .gap_3()
        .pt_1()
        .child(dots_row)
        .child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(Hsla { a: 0.45, ..border })
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_4()
                .child(quality_col)
                .child(battery_col)
                .child(rate_col),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;

    #[test]
    fn a_preset_only_cancels_the_waiting_change_of_its_own_slider() {
        let mut view = super::super::AppView::new();
        view.slider_live.insert("first".into(), 800.0);
        view.slider_live.insert("second".into(), 1600.0);
        view.slider_seqs.insert("second".into(), 1);
        view.reset_slider("first");
        assert_eq!((view.slider_seqs["second"], view.slider_live.len()), (1, 1));
        view.reset_slider("second");
        assert_eq!(view.slider_seqs["second"], 2);
    }

    #[test]
    fn records_every_function_key_up_to_f24() {
        let heard = |text: &str| super::recorded(&Keystroke::parse(text).unwrap());
        assert_eq!(heard("ctrl-f24").as_deref(), Some("Keyboard: Ctrl+F24"));
        assert_eq!(heard("f20").as_deref(), Some("Keyboard: F20"));
        assert_eq!(heard("f12").as_deref(), Some("Keyboard: F12"));
        assert_eq!(heard("f25"), None);
    }

    #[test]
    fn a_key_that_cannot_be_stored_clears_the_box_but_a_modifier_does_not() {
        let heard = |text: &str| super::recorded(&Keystroke::parse(text).unwrap());
        assert_eq!(heard("ctrl-f25"), None);
        assert!(!super::is_modifier_key("f25"));
        for key in ["shift", "control", "alt", "platform", "function"] {
            assert!(super::is_modifier_key(key));
        }
    }
}
