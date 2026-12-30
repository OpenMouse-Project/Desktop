//! A Keychron receiver's own page: its buttons around a picture of it, what to
//! assign to the picked one, and its light with a full colour picker. The
//! controls come from `js/keychron-controls.ts`.

use super::*;
use crate::hid::{ControlSpec, Section};
use crate::macro_runner::keymap::{shortcut_label, symbol_name};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};

const BUTTON_PREFIX: &str = "keychron.button/";
/// Left and right of the picture alternately, top to bottom.
const ORDER: [&str; 4] = ["Polling", "Lighting", "DPI", "Switch type"];
const COLOUR_ID: &str = "keychron.light/color";
const KEY_PREFIX: &str = "Keyboard: ";
const MODIFIERS: [&str; 4] = ["Ctrl", "Shift", "Alt", "Win"];

/// What the receiver page remembers.
#[derive(Default)]
pub(super) struct ReceiverPanel {
    /// The button being assigned (its control id).
    picked: Option<String>,
    group: Group,
    /// Modifiers held for the next key picked, one bit each.
    modifiers: u8,
    /// The box that listens for a key press, and what it last heard.
    pub(super) listen: Option<FocusHandle>,
    heard: Option<String>,
    /// Receiver pictures by name; `None` while loading or if there is none.
    art: std::collections::HashMap<String, Option<std::path::PathBuf>>,
    pub(super) colour: Option<(ColourSource, Entity<ColorPickerState>, Subscription)>,
}

#[derive(PartialEq)]
pub(super) struct ColourSource {
    game: Option<(String, String)>,
    device: String,
    colour: String,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Group {
    #[default]
    Mouse,
    Rates,
    Lighting,
    Media,
    Shortcuts,
    Keys,
}

impl Group {
    const ALL: [Group; 6] = [Group::Mouse, Group::Rates, Group::Lighting, Group::Media, Group::Shortcuts, Group::Keys];

    fn label(self) -> &'static str {
        match self {
            Group::Mouse => "Mouse",
            Group::Rates => "DPI & rates",
            Group::Lighting => "Lighting",
            Group::Media => "Media",
            Group::Shortcuts => "Shortcuts",
            Group::Keys => "Keyboard",
        }
    }

    /// Which group an action belongs to, sorted as the web app sorts them.
    fn of(action: &str) -> Group {
        let starts = |words: &[&str]| words.iter().any(|w| action.starts_with(w));
        if starts(&[KEY_PREFIX]) {
            Group::Keys
        } else if starts(&["DPI", "Polling"]) {
            Group::Rates
        } else if starts(&["Lighting", "Optical", "Magnetic", "Toggle optical"]) {
            Group::Lighting
        } else if starts(&["Volume", "Mute", "Play", "Next Track", "Previous Track"]) {
            Group::Media
        } else if starts(&["Copy", "Cut", "Paste", "Screenshot", "Show Desktop", "Zoom", "Launchpad", "Mission Control", "Brightness"]) {
            Group::Shortcuts
        } else {
            Group::Mouse
        }
    }
}

fn find<'a>(sections: &'a [Section], id: &str) -> Option<&'a ControlSpec> {
    sections.iter().flat_map(|s| &s.controls).find(|c| c.id == id)
}

impl AppView {
    /// Fetches the receiver's picture and makes its colour picker (which needs
    /// the window, so this happens before drawing).
    pub(super) fn ensure_receiver_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.devices.tiles.get(self.devices.selected).and_then(|tile| {
            let TileStatus::Connected(r) = &tile.status else { return None };
            let name = r.tabs.receiver.first()?.title.clone();
            Some((tile.key.clone(), name, self.receiver_colour(&r.tabs.receiver)))
        });
        let Some((key, name, colour)) = found else {
            self.receiver.colour = None;
            return;
        };
        if self.receiver.listen.is_none() {
            self.receiver.listen = Some(cx.focus_handle());
        }
        let picker_key = key.clone();
        if !self.receiver.art.contains_key(&name) {
            self.receiver.art.insert(name.clone(), None);
            let service = self.hid_service();
            cx.spawn(async move |view, cx| {
                let Ok(Ok(art)) = service.device_image(&key, &name).await else { return };
                let path = cx.background_executor().spawn(async move { art.fetch() }).await;
                let _ = view.update(cx, |v: &mut Self, cx| {
                    v.receiver.art.insert(name, path);
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(colour) = colour else {
            self.receiver.colour = None;
            return;
        };
        let source = ColourSource { game: self.editing_profile(), device: picker_key, colour };
        if self.receiver.colour.as_ref().is_some_and(|(made_for, ..)| *made_for == source) {
            return;
        }
        let start = super::controls::hex_color(&source.colour);
        let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(start));
        let changed = cx.subscribe(&state, |this: &mut Self, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(Some(colour)) = event else { return };
            let rgb = Rgba::from(*colour);
            let part = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            let hex = format!("#{:02x}{:02x}{:02x}", part(rgb.r), part(rgb.g), part(rgb.b));
            if this.editing_profile().is_some() {
                if let Some((made_for, ..)) = &mut this.receiver.colour {
                    made_for.colour = hex.clone();
                }
            }
            this.set_control(COLOUR_ID.to_string(), serde_json::json!(hex), cx);
        });
        self.receiver.colour = Some((source, state, changed));
    }

    fn receiver_colour(&self, sections: &[Section]) -> Option<String> {
        let own = find(sections, COLOUR_ID)?;
        let saved = self.edited_profile().and_then(|p| p.controls.get(COLOUR_ID).cloned());
        saved.as_ref().unwrap_or(&own.current).as_str().map(str::to_string)
    }

    pub(super) fn render_receiver(&self, sections: &[Section], cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap_3().flex_1().min_w_0();
        col = col.child(self.render_receiver_buttons(sections, cx));
        if let Some(lights) = sections.iter().find(|s| s.title == "Receiver lighting") {
            let mut card = panel(cx).child(
                div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(crate::i18n::t("Receiver lighting")),
            );
            for (i, control) in lights.controls.iter().enumerate() {
                if i > 0 {
                    card = card.child(super::device_page::divider(cx));
                }
                card = match (&self.receiver.colour, control.id == COLOUR_ID) {
                    (Some((_, state, _)), true) => card.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().text_color(cx.theme().foreground).child(crate::i18n::t("Colour")))
                            .child(ColorPicker::new(state)),
                    ),
                    _ => card.child(self.render_control(control, cx)),
                };
            }
            col = col.child(card);
        }
        if let Some(key) = self.devices.tiles.get(self.devices.selected).map(|t| t.key.clone()) {
            col = col.child(
                h_flex().child(
                    Button::new("receiver-refresh")
                        .compact()
                        .label(crate::i18n::t("Refresh receiver"))
                        .on_click(cx.listener(move |this, _, _, cx| this.connect_tile(&key, true, cx))),
                ),
            );
        }
        if let Some(error) = self.page_error() {
            col = col.child(div().text_sm().text_color(cx.theme().danger).child(crate::i18n::tf("Could not apply: {error}", &[("error", crate::i18n::lookup(error).unwrap_or(error))])));
        }
        col.into_any_element()
    }

    fn render_receiver_buttons(&self, sections: &[Section], cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let name = sections.first().map(|s| s.title.clone()).unwrap_or_default();
        let firmware = find(sections, "keychron.info.firmware").and_then(|c| c.current.as_str()).unwrap_or_default();
        let mut buttons: Vec<&ControlSpec> =
            sections.iter().flat_map(|s| &s.controls).filter(|c| c.id.starts_with(BUTTON_PREFIX)).collect();
        // Where each sits on the receiver, as the web app lays them out.
        buttons.sort_by_key(|c| ORDER.iter().position(|name| *name == c.label).unwrap_or(ORDER.len()));
        let picked = self
            .receiver
            .picked
            .as_deref()
            .and_then(|id| buttons.iter().find(|c| c.id == id))
            .or_else(|| buttons.first())
            .copied();

        // Buttons alternate between the left and right of the picture.
        let mut sides = [div().flex().flex_col().gap_3().flex_1().min_w_0(), div().flex().flex_col().gap_3().flex_1().min_w_0()];
        for (i, button) in buttons.iter().enumerate() {
            let selected = picked.is_some_and(|p| p.id == button.id);
            let id = button.id.clone();
            let action = button.current.as_str().unwrap_or_default();
            let tile = div()
                .id(SharedString::from(button.id.clone()))
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(if selected { Hsla { a: 0.7, ..accent } } else { Hsla { a: 0.0, ..accent } })
                .bg(if selected { Hsla { a: 0.14, ..accent } } else { Hsla { a: 0.05, ..fg } })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.receiver.picked = Some(id.clone());
                    this.receiver.heard = None;
                    cx.notify();
                }))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::lookup(&button.label).map(str::to_string).unwrap_or_else(|| button.label.clone())))
                .child(div().text_xs().text_color(muted).truncate().child({ let a = shortcut_label(action); crate::i18n::lookup(&a).map(str::to_string).unwrap_or(a) }));
            let side = &mut sides[i % 2];
            *side = std::mem::replace(side, div()).child(tile);
        }
        let [left, right] = sides;
        let picture = div()
            .w(px(140.))
            .h(px(140.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(
                self.receiver
                    .art
                    .get(&name)
                    .cloned()
                    .flatten()
                    .map(|path| img(path).size_full().object_fit(ObjectFit::Contain)),
            );

        let mut card = panel(cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::t("Receiver buttons")))
                    .child(div().text_xs().text_color(muted).child(format!("{name} {firmware}"))),
            )
            .child(h_flex().gap_3().items_center().child(left).child(picture).child(right));
        let Some(button) = picked else { return card };

        let mut groups = segmented(cx);
        for group in Group::ALL {
            groups = groups.child(self.chip(
                format!("receiver-group-{}", group.label()),
                group.label().to_string(),
                self.receiver.group == group,
                cx,
                move |this, cx| {
                    this.receiver.group = group;
                    cx.notify();
                },
            ));
        }
        card = card
            .child(super::device_page::divider(cx))
            .child(div().text_sm().text_color(fg).child(crate::i18n::tf("Assign an action to {button}", &[("button", crate::i18n::lookup(&button.label).unwrap_or(&button.label))])))
            .child(groups);

        let keys = self.receiver.group == Group::Keys;
        if keys {
            card = card.children(self.render_key_capture(button, cx));
        }
        let held: Vec<&str> =
            MODIFIERS.iter().enumerate().filter(|(i, _)| self.receiver.modifiers & (1 << i) != 0).map(|(_, m)| *m).collect();
        if keys {
            let mut row = segmented(cx);
            for (i, modifier) in MODIFIERS.into_iter().enumerate() {
                row = row.child(self.chip(
                    format!("receiver-modifier-{modifier}"),
                    modifier.to_string(),
                    self.receiver.modifiers & (1 << i) != 0,
                    cx,
                    move |this, cx| {
                        this.receiver.modifiers ^= 1 << i;
                        cx.notify();
                    },
                ));
            }
            card = card
                .child(h_flex().gap_3().items_center().child(div().text_xs().text_color(muted).child(crate::i18n::t("Held with the key"))).child(row));
        }
        let current = button.current.as_str().unwrap_or_default();
        let mut actions = h_flex().gap_1().flex_wrap();
        for option in &button.options {
            let Some(action) = option.value.as_str().filter(|a| Group::of(a) == self.receiver.group) else { continue };
            // A single key, which the held modifiers join: "Keyboard: Ctrl+C".
            let (label, sent) = match action.strip_prefix(KEY_PREFIX) {
                Some(key) if !key.contains('+') || key.len() == 1 => {
                    let mut parts = held.clone();
                    parts.push(key);
                    (shortcut_label(key), format!("{KEY_PREFIX}{}", parts.join("+")))
                }
                Some(_) => continue,
                None => (action.to_string(), action.to_string()),
            };
            let id = button.id.clone();
            actions = actions.child(self.chip(
                format!("receiver-action-{action}"),
                label,
                current == sent,
                cx,
                move |this, cx| this.set_control(id.clone(), serde_json::json!(sent), cx),
            ));
        }
        if keys && current.starts_with(KEY_PREFIX) {
            card = card.child(div().text_xs().text_color(muted).child(crate::i18n::tf("Now: {action}", &[("action", &shortcut_label(current))])));
        }
        card.child(actions)
    }
}

/// The receiver's name for a key GPUI reports, if it can send that key.
fn key_name(key: &str) -> Option<String> {
    let named = match key {
        "enter" => "Enter",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "tab" => "Tab",
        "space" => "Space",
        "capslock" => "CapsLock",
        "printscreen" => "PrintScreen",
        "scrolllock" => "ScrollLock",
        "pause" => "Pause",
        "insert" => "Insert",
        "home" => "Home",
        "pageup" => "PageUp",
        "delete" => "Delete",
        "end" => "End",
        "pagedown" => "PageDown",
        "right" => "ArrowRight",
        "left" => "ArrowLeft",
        "down" => "ArrowDown",
        "up" => "ArrowUp",
        "numlock" => "NumLock",
        _ => symbol_name(key).unwrap_or_default(),
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    let letter_or_digit = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
    let function = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=19).contains(&n));
    (letter_or_digit || function).then(|| key.to_ascii_uppercase())
}

/// `Keyboard: Ctrl+Shift+A`, with modifiers in the receiver's order.
pub(super) fn combination(keystroke: &Keystroke) -> Option<String> {
    let mut modifiers = keystroke.modifiers;
    if let Some(key) = crate::macro_runner::keymap::numpad_key(&keystroke.key) {
        let mut parts = held(modifiers);
        parts.push(key.to_string());
        return Some(format!("{KEY_PREFIX}{}", parts.join("+")));
    }
    let key = match crate::macro_runner::keymap::layout_key(&keystroke.key) {
        Some((key, state)) => {
            modifiers.shift |= state & 1 != 0;
            modifiers.control |= state & 2 != 0;
            modifiers.alt |= state & 4 != 0;
            key
        }
        None if cfg!(target_os = "windows") && keystroke.key.chars().count() == 1 => return None,
        None => key_name(&keystroke.key)?,
    };
    let mut parts = held(modifiers);
    parts.push(key);
    Some(format!("{KEY_PREFIX}{}", parts.join("+")))
}

fn held(m: gpui_kit::Modifiers) -> Vec<String> {
    [m.control, m.shift, m.alt, m.platform]
        .into_iter()
        .zip(MODIFIERS)
        .filter(|(down, _)| *down)
        .map(|(_, name)| name.to_string())
        .collect()
}

pub(super) fn modifiers_alone(now: gpui_kit::Modifiers, before: gpui_kit::Modifiers) -> Option<String> {
    let pressed = (now.control && !before.control)
        || (now.shift && !before.shift)
        || (now.alt && !before.alt)
        || (now.platform && !before.platform);
    pressed.then(|| format!("{KEY_PREFIX}{}", held(now).join("+")))
}

impl AppView {
    /// A box to click and then press a key or combination, and the button that
    /// assigns what was heard.
    fn render_key_capture(&self, button: &ControlSpec, cx: &mut Context<Self>) -> Option<Div> {
        let handle = self.receiver.listen.clone()?;
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let heard = self.receiver.heard.clone();
        let shown = heard.as_deref().map(shortcut_label);
        let focus = handle.clone();
        let boxed = div()
            .id("receiver-listen")
            .track_focus(&handle)
            .flex_1()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .focus(move |style| style.border_color(accent))
            .cursor_pointer()
            .text_sm()
            .text_color(if shown.is_some() { fg } else { muted })
            .child(shown.unwrap_or_else(|| crate::i18n::t("Click here, then press a key or combination").to_string()))
            .on_click(cx.listener(move |_, _, window, cx| window.focus(&focus, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                // The press is the value, not a shortcut for the app.
                cx.stop_propagation();
                if let Some(action) = combination(&event.keystroke).filter(|a| !a.ends_with("IntlBackslash")) {
                    this.receiver.heard = Some(action);
                    cx.notify();
                }
            }));
        let id = button.id.clone();
        let assign = Button::new("receiver-assign-key")
            .compact()
            .label(crate::i18n::t("Assign"))
            .disabled(heard.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(action) = this.receiver.heard.take() {
                    this.set_control(id.clone(), serde_json::json!(action), cx);
                }
            }));
        Some(h_flex().gap_2().items_center().child(boxed).child(assign))
    }
}

#[cfg(test)]
mod tests {
    use super::{combination, Group};
    use gpui_kit::Keystroke;

    #[test]
    fn pressed_keys_become_receiver_actions() {
        let action = |text: &str| combination(&Keystroke::parse(text).unwrap());
        assert_eq!(action("ctrl-shift-a").as_deref(), Some("Keyboard: Ctrl+Shift+A"));
        assert_eq!(action("alt-f4").as_deref(), Some("Keyboard: Alt+F4"));
        assert_eq!(action("left").as_deref(), Some("Keyboard: ArrowLeft"));
        assert_eq!(action("cmd-7").as_deref(), Some("Keyboard: Win+7"));
        assert_eq!(action("menu"), None);
    }

    #[test]
    fn a_modifier_alone_is_heard_on_press_not_release() {
        use super::modifiers_alone;
        use gpui_kit::Modifiers;
        let none = Modifiers::default();
        let ctrl = Modifiers { control: true, ..none };
        let ctrl_shift = Modifiers { shift: true, ..ctrl };
        assert_eq!(modifiers_alone(ctrl, none).as_deref(), Some("Keyboard: Ctrl"));
        assert_eq!(modifiers_alone(ctrl_shift, ctrl).as_deref(), Some("Keyboard: Ctrl+Shift"));
        assert_eq!(modifiers_alone(Modifiers { platform: true, ..none }, none).as_deref(), Some("Keyboard: Win"));
        assert_eq!(modifiers_alone(ctrl, ctrl_shift), None);
        assert_eq!(modifiers_alone(none, ctrl), None);
    }

    #[test]
    fn actions_are_sorted_into_groups() {
        assert!(Group::of("Keyboard: A") == Group::Keys);
        assert!(Group::of("DPI Loop") == Group::Rates && Group::of("Polling Loop") == Group::Rates);
        assert!(Group::of("Lighting mode cycle") == Group::Lighting);
        assert!(Group::of("Volume Up") == Group::Media);
        assert!(Group::of("Copy") == Group::Shortcuts);
        assert!(Group::of("Left click") == Group::Mouse);
    }

    #[test]
    fn a_game_profile_shows_its_own_receiver_colour() {
        use super::super::{AppView, Page, Tile};
        let sections: Vec<crate::hid::Section> = serde_json::from_value(serde_json::json!([{
            "title": "Receiver lighting",
            "controls": [{ "id": super::COLOUR_ID, "label": "Colour", "kind": "colour", "current": "#112233" }],
        }]))
        .unwrap();
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None)];
        let mut profile = crate::profiles::GameProfile::default();
        profile.controls.insert(super::COLOUR_ID.into(), serde_json::json!("#ff0000"));
        view.profiles.set("one", "a", profile, false);
        assert_eq!(view.receiver_colour(&sections).as_deref(), Some("#112233"));
        view.page = Page::Games;
        view.profile_editor = Some("one".into());
        assert_eq!(view.receiver_colour(&sections).as_deref(), Some("#ff0000"));
        view.profile_editor = Some("two".into());
        assert_eq!(view.receiver_colour(&sections).as_deref(), Some("#112233"));
        assert_eq!(view.receiver_colour(&[]), None);
    }
}
