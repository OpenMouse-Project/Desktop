//! Controls that take typing: a name in a box, or a keyboard shortcut heard
//! from a key press.

use super::receiver_panel::combination;
use super::*;
use crate::hid::ControlSpec;
use gpui_kit::component::input::{Input, InputState};
use serde_json::json;
use std::collections::HashMap;

/// What the boxes of the open device page hold, by `<device>/<control id>`.
#[derive(Default)]
pub(super) struct TextControls {
    /// A name box, and the value it was made with.
    pub(super) names: HashMap<String, (String, Entity<InputState>)>,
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
            if c.kind != "text" && c.kind != "shortcut" {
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
        let wanted: Vec<(String, String, String)> = r
            .tabs
            .controls()
            .filter(|c| c.kind == "text" || c.kind == "shortcut")
            .map(|c| (format!("{}/{}", tile.key, c.id), c.kind.clone(), c.current.as_str().unwrap_or_default().to_string()))
            .collect();
        for (key, kind, current) in wanted {
            if kind == "shortcut" {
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
