//! The macro editor on a mouse's Buttons tab: record key presses, then store
//! them on the mouse. `js/macros.ts` says what each mouse allows.

use super::*;
use super::widgets::panel;
use crate::hid::MacroPanel;
use serde_json::{json, Value};

const DELAYS: [u32; 6] = [0, 10, 20, 50, 100, 250];

#[derive(Clone, Copy)]
struct DelayDrag {
    from: usize,
    ms: u32,
}

struct DelayPreview {
    ms: u32,
    grabbed: Point<Pixels>,
}

impl Render for DelayPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chip = div().px_2().py_0p5().rounded_md().bg(cx.theme().primary).text_color(cx.theme().primary_foreground).text_xs().child(format!("{} ms", self.ms));
        div().pl(self.grabbed.x + px(14.)).pt(self.grabbed.y + px(18.)).opacity(0.85).child(chip)
    }
}

use crate::profiles::HOST_PROFILE;
use crate::macro_runner::library::Library;
use crate::macro_runner::player::{Mode, Step, PAUSE};

fn is_pause(step: &Step) -> bool {
    step.key == PAUSE
}
use crate::macro_runner::TakeoverMacro;
use gpui_kit::component::input::{Input, InputEvent, InputState};

#[derive(Default)]
pub(super) struct MacroEditor {
    slot: i64,
    button: Option<i64>,
    steps: Vec<Step>,
    step_edit: Option<(usize, Entity<InputState>, Subscription)>,
    /// The wait given after each step as it is recorded; 20 ms until chosen.
    delay: Option<u32>,
    mode: Option<Mode>,
    open: Option<(MacroPanel, i64, String)>,
    pub(super) offer: Option<(MacroPanel, i64, String)>,
    pub(super) tab: bool,
    lib: Option<Library>,
    editing: Option<Option<u64>>,
    naming: Option<Entity<InputState>>,
    part: usize,
    parts: [Vec<Step>; 3],
    deleting: Option<u64>,
    pub(super) recorder: Option<FocusHandle>,
    busy: bool,
    /// Waiting for a second press, for a save that erases other macros.
    confirming: bool,
    error: Option<String>,
    round: u64,
}

impl MacroEditor {
    /// Moves the wait of step `from` to after step `to`, or to the start when `to` is None, and says where it ended up.
    fn move_delay(&mut self, from: usize, to: Option<usize>) -> Option<usize> {
        let lead = self.steps.first().is_some_and(is_pause);
        let ms = self.steps.get(from)?.delay;
        let to = to.filter(|&to| !(lead && to == 0));
        if ms == 0 || to.is_some_and(|to| to == from || to >= self.steps.len()) || (to.is_none() && lead && from == 0) {
            return None;
        }
        self.steps[from].delay = 0;
        let mut at = match to {
            Some(to) => to,
            None if lead => 0,
            None => {
                self.steps.insert(0, Step { key: PAUSE.to_string(), down: false, delay: 0 });
                0
            }
        };
        self.steps[at].delay = self.steps[at].delay.saturating_add(ms).min(60_000);
        if self.steps.first().is_some_and(|step| is_pause(step) && step.delay == 0) {
            self.steps.remove(0);
            at = at.saturating_sub(1);
        }
        self.step_edit = None;
        self.confirming = false;
        Some(at)
    }

    pub(super) fn reset(&mut self) {
        *self = MacroEditor { round: self.round + 1, recorder: self.recorder.take(), lib: self.lib.take(), ..Default::default() };
    }

    pub(super) fn fresh(&mut self) {
        let (offer, tab) = (self.offer.take(), self.tab);
        self.reset();
        self.offer = offer;
        self.tab = tab;
    }

    fn mode(&self) -> Mode {
        self.mode.unwrap_or(Mode::Once)
    }

    fn delay(&self) -> u32 {
        self.delay.unwrap_or(20)
    }

    fn count(&self, spec: &MacroPanel) -> usize {
        let together = !spec.takeover && self.mode() == Mode::Sequence;
        let others = self.parts.iter().filter(|_| together).flatten();
        self.steps.iter().chain(others).filter(|step| !is_pause(step)).count()
    }

    /// One press and release of `key`, with the held modifiers around it.
    fn record(&mut self, key: &str, modifiers: &[&str], spec: &MacroPanel) {
        let delay = self.delay();
        let step = |key: &str, down: bool| Step { key: key.to_string(), down, delay };
        let mut new: Vec<Step> = modifiers.iter().map(|m| step(m, true)).collect();
        new.push(step(key, true));
        new.push(step(key, false));
        new.extend(modifiers.iter().rev().map(|m| step(m, false)));
        if self.count(spec) + new.len() > spec.max_steps {
            self.error = Some(crate::i18n::tf("This macro is full: it holds {most} steps.", &[("most", &spec.max_steps.to_string())]));
            return;
        }
        self.error = None;
        self.confirming = false;
        self.steps.extend(new);
    }
}

impl AppView {
    pub(super) fn ensure_macro_recorder(&mut self, cx: &mut Context<Self>) {
        if self.macros.recorder.is_none() {
            self.macros.recorder = Some(cx.focus_handle());
        }
    }

    pub(super) fn button_macro_spec(&self, r: &DeviceReadout) -> Option<MacroPanel> {
        let spec = r.tabs.macros.as_ref().filter(|m| m.inline)?;
        let spec = if let Some((_, device)) = self.editing_profile() {
            let game = for_game_profile(spec)?;
            let rows = self.running_onboard().map(|p| p.button_assignments.len()).filter(|_| r.onboard_profiles_writable && !self.runs_from_software(&device));
            with_stored_rows(game, rows)
        } else if r.mode.as_deref() == Some("Host") && !spec.takeover {
            MacroPanel { note: "Plays while OpenMouse is running.".into(), ..for_game_profile(spec)? }
        } else {
            spec.clone()
        };
        (usable(&spec) && !spec.buttons.is_empty()).then_some(spec)
    }

    pub(super) fn load_macro_library(&mut self) {
        self.library();
    }

    pub(crate) fn refresh_macro_library(&mut self, cx: &mut Context<Self>) {
        let before = self.library().macros().to_vec();
        self.library().refresh();
        let edited: Vec<_> = self.library().macros().iter().filter(|m| before.iter().any(|b| b.id == m.id && b.body != m.body)).cloned().collect();
        for m in edited {
            self.update_places(m.id, &m.body, cx);
        }
        let older_ran = self.library().take_older_ran();
        for (place, body) in self.outdated_places() {
            if older_ran || !self.update_place(&place, &body, cx) {
                self.library().set_used(&place, None);
            }
        }
        cx.notify();
    }

    fn outdated_places(&mut self) -> Vec<(String, TakeoverMacro)> {
        let used: Vec<_> = self.library().used().map(|(place, m)| (place.clone(), m.body.clone())).collect();
        used.into_iter().filter(|(place, body)| self.stored_copy(place).is_some_and(|copy| copy != *body)).collect()
    }

    fn stored_copy(&mut self, place: &str) -> Option<TakeoverMacro> {
        if let Some((game, device, control)) = split_place(place) {
            let mut macros = match game {
                Some(game) => self.profile_for(game, device)?.button_macros,
                None => crate::macro_runner::global(&self.hid_service()).device_macros(device),
            };
            if let Some(copy) = macros.remove(&control) {
                return Some(copy);
            }
        }
        crate::macro_runner::triggers::toggle_body(place)
    }

    fn macro_profile(&self) -> Option<(String, String)> {
        self.editing_profile().or_else(|| {
            let key = self.devices.open.clone()?;
            let own = self.host_readout(&key)?.tabs.macros.as_ref()?;
            (!own.takeover).then(|| (HOST_PROFILE.to_string(), key))
        })
    }

    pub(super) fn macro_label(&self, spec: &MacroPanel, target: i64) -> String {
        self.place(spec, target)
            .and_then(|place| {
                let lib = self.macros.lib.as_ref()?;
                lib.name_on(&place)
            })
            .map(|name| crate::i18n::tf("Macro: {name}", &[("name", &name)]))
            .unwrap_or_else(|| crate::i18n::t("Macro").to_string())
    }

    pub(super) fn has_takeover_macro(&self, target: i64) -> bool {
        let Ok(target) = u16::try_from(target) else { return false };
        if let Some((game, device)) = self.macro_profile() {
            return self.profile_for(&game, &device).is_some_and(|p| p.button_macros.contains_key(&target));
        }
        let Some(key) = self.devices.open.as_ref() else { return false };
        crate::macro_runner::running().is_some_and(|r| r.device_macros(key).contains_key(&target))
    }

    pub(super) fn open_macro(&mut self, spec: MacroPanel, target: i64, name: String, cx: &mut Context<Self>) {
        self.start_macro(&spec, target, cx);
        self.macros.open = Some((spec, target, name));
    }

    pub(super) fn start_macro(&mut self, spec: &MacroPanel, target: i64, cx: &mut Context<Self>) {
        let takeover = spec.takeover;
        self.macros.fresh();
        self.macros.lib.get_or_insert_with(Library::load);
        self.macros.button = Some(target);
        self.ensure_macro_recorder(cx);
        if takeover {
            self.takeover_load(target, cx);
        }
        cx.notify();
    }

    pub(super) fn render_macro_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (spec, target, name) = self.macros.open.clone()?;
        let (fg, border) = (cx.theme().foreground, cx.theme().border);
        let panel = div()
            .id("macro-modal")
            .w(px(640.))
            .max_w_full()
            .max_h(relative(0.88))
            .overflow_y_scroll()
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
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(crate::i18n::tf("{name} - macro", &[("name", crate::i18n::lookup(&name).unwrap_or(&name))])))
                    .child(Button::new("macro-modal-close").compact().label(crate::i18n::t("Close")).on_click(cx.listener(|this, _, _, cx| {
                        this.macros.open = None;
                        cx.notify();
                    }))),
            )
            .child(self.render_macro_tab(&spec, target, cx));
        Some(
            div()
                .id("macro-modal-backdrop")
                .absolute()
                .inset_0()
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

    fn takeover_load(&mut self, control: i64, cx: &mut Context<Self>) {
        let Ok(control) = u16::try_from(control) else { return };
        let saved = if let Some((game, device)) = self.macro_profile() {
            self.profile_for(&game, &device).and_then(|mut p| p.button_macros.remove(&control))
        } else {
            let Some(key) = self.devices.open.clone() else { return };
            crate::macro_runner::global(&self.hid_service()).device_macros(&key).remove(&control)
        };
        self.macros.step_edit = None;
        self.macros.mode = saved.as_ref().map(|m| m.mode);
        self.macros.steps = saved.map(|m| m.steps).unwrap_or_default();
        self.macros.error = None;
        cx.notify();
    }

    fn takeover_save(&mut self, control: i64, cx: &mut Context<Self>) {
        let steps = self.macros.steps.clone();
        let saved = (!steps.is_empty()).then(|| TakeoverMacro { steps, mode: self.macros.mode(), hold: vec![], release: vec![] });
        self.takeover_put(control, saved, cx);
    }

    fn full_for_macro(&self, game: &str, device: &str, control: u16) -> Option<usize> {
        use crate::macro_runner::{needs_key, triggers};
        let buttons = self.stored_buttons(device);
        let mut profile = self.profile_for(game, device).unwrap_or_default();
        let mut controls: Vec<u16> = profile.button_macros.keys().copied().collect();
        if game == HOST_PROFILE || controls.contains(&control) {
            return None;
        }
        controls.push(control);
        let rows: Vec<usize> = controls.iter().filter_map(|c| buttons.stored_row(*c)).collect();
        super::profile_ui::drop_covered_buttons(&mut profile, &rows);
        let running = self.running_onboard().filter(|_| self.devices.onboard_key.as_deref() == Some(device));
        let kept = running.into_iter().flat_map(|p| p.button_assignments.iter().enumerate()).filter(|(row, _)| !rows.contains(row));
        let shifted = running.into_iter().flat_map(|p| &p.g_shift_assignments);
        let in_use = kept
            .map(|(_, a)| a)
            .chain(shifted)
            .filter_map(|a| triggers::key_in(a.get("raw")?))
            .chain(profile.controls.values().filter_map(|v| triggers::key_in_command(v.as_str()?)))
            .collect();
        let room = triggers::game_room(&self.holder(device), &in_use);
        (controls.iter().any(|c| needs_key(*c)) && rows.len() > room).then_some(room)
    }

    fn takeover_put(&mut self, control: i64, saved: Option<TakeoverMacro>, cx: &mut Context<Self>) -> bool {
        let Ok(control) = u16::try_from(control) else { return false };
        let removed = saved.is_none();
        if let Some((game, device)) = self.macro_profile() {
            if let Some(room) = self.full_for_macro(&game, &device, control).filter(|_| !removed) {
                self.macros.error = Some(no_room(room));
                cx.notify();
                return false;
            }
            self.edit_profile(&game, &device, |p| match saved {
                Some(m) => drop(p.button_macros.insert(control, m)),
                None => drop(p.button_macros.remove(&control)),
            }, cx);
            let in_host = self.host_readout(&device).is_some_and(|r| r.mode.as_deref() == Some("Host"));
            if game == HOST_PROFILE && in_host {
                self.remember_host(&device, "mode", &json!("Host"));
            }
            self.sync_running_profiles(cx);
        } else {
            let Some(key) = self.devices.open.clone() else { return false };
            crate::macro_runner::global(&self.hid_service()).set_device_macro(&key, control, saved);
        }
        self.macros.error = None;
        self.show_toast(if removed { "Macro removed." } else { "Macro saved." }, false, cx);
        cx.notify();
        true
    }

    fn place(&self, spec: &MacroPanel, target: i64) -> Option<String> {
        if let Some((game, device)) = self.editing_profile() {
            return Some(format!("{game}/{device}/{target}"));
        }
        if !spec.takeover {
            return self.onboard_place(target);
        }
        if let Some((host, device)) = self.macro_profile() {
            return Some(format!("{host}/{device}/{target}"));
        }
        self.devices.open.as_ref().map(|key| format!("{key}/{target}"))
    }

    pub(super) fn running_onboard(&self) -> Option<&crate::hid::OnboardProfile> {
        self.onboard()?.profiles.iter().find(|p| p.is_current)
    }

    pub(super) fn onboard_place(&self, target: i64) -> Option<String> {
        Some(format!("{}/{}/{target}", self.devices.onboard_key.as_ref()?, self.running_onboard()?.sector))
    }

    fn macro_on(&self, spec: &MacroPanel, target: i64) -> Option<u64> {
        let place = self.place(spec, target)?;
        let on_button = if spec.takeover {
            self.has_takeover_macro(target)
        } else {
            self.running_onboard()?.button_assignments.get(usize::try_from(target).ok()?)?["action"] == "Macro"
        };
        self.macros.lib.as_ref()?.used_on(&place).filter(|_| on_button)
    }

    fn update_place(&mut self, place: &str, body: &TakeoverMacro, cx: &mut Context<Self>) -> bool {
        if body.mode == Mode::Toggle && crate::macro_runner::triggers::toggle_change(place, body) {
            return true;
        }
        let Some((game, device, control)) = split_place(place) else { return false };
        if let Some(game) = game {
            let holds = self.profile_for(game, device).is_some_and(|p| p.button_macros.contains_key(&control));
            if holds {
                self.edit_profile(game, device, |p| drop(p.button_macros.insert(control, body.clone())), cx);
                self.sync_game_macros(cx);
            }
            return holds;
        }
        let runner = crate::macro_runner::global(&self.hid_service());
        let holds = runner.device_macros(device).contains_key(&control);
        if holds {
            runner.set_device_macro(device, control, Some(body.clone()));
        }
        holds
    }

    fn update_places(&mut self, id: u64, body: &TakeoverMacro, cx: &mut Context<Self>) {
        for place in self.library().places(id) {
            if !self.update_place(&place, body, cx) {
                self.library().set_used(&place, None);
            }
        }
    }

    pub(super) fn library(&mut self) -> &mut Library {
        self.macros.lib.get_or_insert_with(Library::load)
    }

    fn use_macro(&mut self, spec: &MacroPanel, target: i64, id: u64, cx: &mut Context<Self>) {
        let Some(body) = self.library().get(id).map(|m| m.body.clone()) else { return };
        let Some(place) = self.place(spec, target) else { return };
        if spec.takeover {
            if self.takeover_put(target, Some(body), cx) {
                self.library().set_used(&place, Some(id));
            }
        } else {
            use crate::macro_runner::triggers;
            let Some(device) = self.devices.open.clone().filter(|_| !self.macros.busy) else { return };
            let Some(sector) = self.running_onboard().map(|p| p.sector) else { return };
            let (body, toggle) = if body.mode == Mode::Toggle {
                let Some(key) = triggers::toggle_key(&place) else {
                    self.macros.error = Some(crate::i18n::tf(KEYS_IN_USE, &[("n", &triggers::KEYS.to_string())]));
                    cx.notify();
                    return;
                };
                (trigger_macro(key), Some((key, body)))
            } else {
                (body, None)
            };
            let args = json!({
                "slot": self.macros.slot,
                "sector": sector,
                "button": target,
                "steps": body.steps,
                "kind": body.mode,
                "hold": body.hold,
                "release": body.release,
            });
            let done = move |v: &mut Self, stored: bool| {
                match toggle {
                    Some((key, _)) if !stored => triggers::toggle_failed(key),
                    Some((key, body)) => triggers::toggle_on(&device, &place, key, body),
                    None if stored => triggers::toggle_off(&device, &place),
                    None => {}
                }
                if stored {
                    v.library().set_used(&place, Some(id));
                }
            };
            self.macro_run("save", args, done, cx);
        }
    }

    fn edit_library_macro(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let lib = self.library();
        let (name, body) = id
            .and_then(|id| lib.get(id))
            .map(|m| (m.name.clone(), m.body.clone()))
            .unwrap_or_else(|| (format!("Macro {}", lib.macros().len() + 1), TakeoverMacro::default()));
        self.macros.step_edit = None;
        self.macros.steps = body.steps;
        self.macros.mode = Some(body.mode);
        self.macros.part = 0;
        self.macros.parts = [Vec::new(), body.hold, body.release];
        self.macros.error = None;
        self.macros.naming = Some(cx.new(|cx| InputState::new(window, cx).default_value(name)));
        self.macros.editing = Some(id);
        cx.notify();
    }

    fn edit_step(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.macros.steps.get(index) else { return };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(step.delay.to_string()));
        input.update(cx, |state, cx| state.focus(window, cx));
        let events = cx.subscribe(&input, move |this: &mut Self, state, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                let typed = typed_delay(state.read(cx).value().as_ref());
                if let (Some(delay), Some(step)) = (typed, this.macros.steps.get_mut(index)) {
                    step.delay = delay;
                    this.macros.confirming = false;
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => {
                this.macros.step_edit = None;
                cx.notify();
            }
            _ => {}
        });
        self.macros.step_edit = Some((index, input, events));
        cx.notify();
    }

    fn switch_part(&mut self, part: usize) {
        self.macros.step_edit = None;
        let current = self.macros.part;
        self.macros.parts[current] = std::mem::take(&mut self.macros.steps);
        self.macros.steps = std::mem::take(&mut self.macros.parts[part]);
        self.macros.part = part;
    }

    fn save_library_macro(&mut self, spec: &MacroPanel, target: i64, cx: &mut Context<Self>) {
        self.switch_part(0);
        let body = assemble(self.macros.mode(), std::mem::take(&mut self.macros.steps), std::mem::take(&mut self.macros.parts));
        let Some(body) = body else {
            self.macros.steps = Vec::new();
            self.macros.error = Some("Record at least one key first.".to_string());
            cx.notify();
            return;
        };
        let typed = self.macros.naming.as_ref().map(|s| s.read(cx).value().trim().to_string()).unwrap_or_default();
        let name = if typed.is_empty() { "Macro".to_string() } else { typed };
        let editing = self.macros.editing.take();
        self.macros.naming = None;
        let used_here = editing.flatten().is_some_and(|id| self.macro_on(spec, target) == Some(id));
        let id = self.library().put(editing.flatten(), &name, body.clone());
        self.update_places(id, &body, cx);
        if used_here {
            self.use_macro(spec, target, id, cx);
        } else {
            self.show_toast("Macro saved.", false, cx);
        }
        cx.notify();
    }

    pub(super) fn render_macro_tab(&self, spec: &MacroPanel, target: i64, cx: &mut Context<Self>) -> AnyElement {
        if self.macros.editing.is_some() {
            return self.render_library_editor(spec, target, cx);
        }
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let used = self.macro_on(spec, target);
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xs().text_color(muted).child(crate::i18n::lookup(&spec.note).map(str::to_string).unwrap_or_else(|| spec.note.clone())))
            .children(crate::macro_runner::inject::permission_note().map(|n| div().text_xs().text_color(cx.theme().warning).child(crate::i18n::lookup(&n).map(str::to_string).unwrap_or_else(|| n.to_string()))));
        let saved = self.macros.lib.as_ref().map(|l| l.macros()).unwrap_or_default();
        if saved.is_empty() {
            col = col.child(div().text_sm().text_color(muted).child(crate::i18n::t("No macros yet. A macro you make here can be used on any button.")));
        }
        let hover = Hsla { a: 0.06, ..fg };
        for m in saved {
            let id = m.id;
            let mut actions = h_flex().gap_1().items_center();
            actions = if used == Some(id) {
                actions.child(div().px_2().text_xs().text_color(accent).child(crate::i18n::t("✓ On this button")))
            } else {
                let spec = spec.clone();
                actions.child(
                    Button::new(SharedString::from(format!("macro-use-{id}")))
                        .compact()
                        .label(crate::i18n::t("Use"))
                        .disabled(self.macros.busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.use_macro(&spec, target, id, cx))),
                )
            };
            actions = actions
                .child(
                    Button::new(SharedString::from(format!("macro-edit-{id}")))
                        .compact()
                        .ghost()
                        .label(crate::i18n::t("Edit"))
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_library_macro(Some(id), window, cx))),
                )
                .child(
                    Button::new(SharedString::from(format!("macro-delete-{id}")))
                        .compact()
                        .ghost()
                        .label(crate::i18n::t(if self.macros.deleting == Some(id) { "Really delete?" } else { "Delete" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.macros.deleting.take() == Some(id) {
                                this.library().remove(id);
                            } else {
                                this.macros.deleting = Some(id);
                            }
                            cx.notify();
                        })),
                );
            col = col.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_1p5()
                    .rounded_lg()
                    .hover(move |style| style.bg(hover))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().text_sm().text_color(fg).child(m.name.clone()))
                            .child(div().text_xs().text_color(muted).child(summary(&m.body))),
                    )
                    .child(actions),
            );
        }
        let mut footer = h_flex().justify_between().items_center().gap_2().child(
            Button::new("macro-new")
                .compact()
                .label(crate::i18n::t("+ New macro"))
                .on_click(cx.listener(|this, _, window, cx| this.edit_library_macro(None, window, cx))),
        );
        if spec.takeover && self.has_takeover_macro(target) {
            let spec = spec.clone();
            footer = footer.child(Button::new("macro-unassign").compact().ghost().label(crate::i18n::t("Remove from this button")).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.macros.steps.clear();
                    this.takeover_save(target, cx);
                    if let Some(place) = this.place(&spec, target) {
                        this.library().set_used(&place, None);
                    }
                },
            )));
        }
        col = col.child(footer);
        if self.macros.busy {
            col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("Writing to the mouse…")));
        }
        col.children(self.macros.error.clone().map(|e| div().text_sm().text_color(cx.theme().danger).child(crate::i18n::lookup(&e).map(str::to_string).unwrap_or(e)))).into_any_element()
    }

    fn render_library_editor(&self, spec: &MacroPanel, target: i64, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut col = div().flex().flex_col().gap_3();
        if let Some(state) = &self.macros.naming {
            col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("Name"))).child(Input::new(state));
        }
        let mut kinds = segmented(cx);
        for (kind, text) in KINDS {
            kinds = kinds.child(self.chip(format!("macro-kind-{text}"), text.to_string(), self.macros.mode() == kind, cx, move |this, cx| {
                if kind != Mode::Sequence {
                    this.switch_part(0);
                }
                this.macros.mode = Some(kind);
                cx.notify();
            }));
        }
        col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("Type"))).child(h_flex().flex_wrap().child(kinds));
        if self.macros.mode() == Mode::Sequence {
            let mut parts = segmented(cx);
            for (part, text) in PARTS.into_iter().enumerate() {
                parts = parts.child(self.chip(format!("macro-part-{part}"), text.to_string(), self.macros.part == part, cx, move |this, cx| {
                    this.switch_part(part);
                    cx.notify();
                }));
            }
            col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("Part"))).child(h_flex().child(parts));
            if !spec.takeover {
                col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("This mouse stores On press and On release. Leave While holding empty.")));
            }
        }
        if self.macros.mode() == Mode::Toggle && !spec.takeover {
            col = col.child(div().text_xs().text_color(muted).child(crate::i18n::t("Toggle plays while OpenMouse is running.")));
        }
        col.child(self.render_macro_body(spec, Some(target), cx)).into_any_element()
    }

    fn macro_run(&mut self, op: &'static str, args: Value, done: impl FnOnce(&mut Self, bool) + 'static, cx: &mut Context<Self>) {
        let Some(key) = self.devices.open.clone() else { return };
        if self.macros.busy {
            return;
        }
        self.macros.busy = true;
        self.macros.confirming = false;
        self.macros.error = None;
        let round = self.macros.round;
        let service = self.hid_service();
        cx.notify();
        cx.spawn(async move |view, cx| {
            let answer = service.macros(&key, op, args).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                done(v, matches!(answer, Ok(Ok(_))));
                if v.macros.round != round {
                    return;
                }
                v.macros.busy = false;
                match answer {
                    Ok(Ok(value)) if op == "read" => match serde_json::from_value(value) {
                        Ok(steps) => {
                            v.macros.step_edit = None;
                            v.macros.steps = steps;
                        }
                        Err(error) => v.macros.error = Some(error.to_string()),
                    },
                    Ok(Ok(_)) => {
                        v.show_toast("Macro saved.", false, cx);
                        let in_tab = std::mem::take(&mut v.macros.tab);
                        if in_tab {
                            v.devices.expanded = None;
                        }
                        if v.macros.open.take().is_some() || in_tab {
                            v.load_onboard_profiles(cx);
                        }
                    }
                    Ok(Err(error)) => v.macros.error = Some(crate::write_safety::problem(&error)),
                    Err(_) => v.macros.error = Some("device runtime stopped".to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_macros(&self, spec: &MacroPanel, cx: &mut Context<Self>) -> Div {
        self.render_macro_body(spec, None, cx)
    }

    pub(super) fn render_macro_body(&self, spec: &MacroPanel, fixed: Option<i64>, cx: &mut Context<Self>) -> Div {
        let (fg, muted, accent) = (cx.theme().foreground, cx.theme().muted_foreground, cx.theme().primary);
        let slot = self.macros.slot;
        let device = if self.devices.tiles.get(self.devices.selected).is_some_and(|t| t.keyboard) { "keyboard" } else { "mouse" };
        let button = fixed.or(self.macros.button).or_else(|| spec.buttons.first().map(|b| b.value)).unwrap_or(0);
        let note = |text: String| div().text_xs().text_color(muted).child(crate::i18n::lookup(&text).map(str::to_string).unwrap_or(text));
        let label = |text: &'static str| div().text_xs().text_color(muted).child(crate::i18n::t(text));
        let mut card = match fixed {
            Some(_) => div().flex().flex_col().gap_3(),
            None => panel(cx).child(super::device_overview::card_title("Macros", cx)),
        }
        .child(note(crate::i18n::lookup(&spec.note).map(str::to_string).unwrap_or_else(|| spec.note.clone())));
        if spec.max_steps == 0 {
            return card;
        }

        if !spec.slots.is_empty() {
            let mut slots = segmented(cx);
            for choice in &spec.slots {
                let value = choice.value;
                // Just the number where there are many.
                let text = if spec.slots.len() > 6 { (value + 1).to_string() } else { match choice.label.strip_prefix("Macro ").filter(|n| n.chars().all(|c| c.is_ascii_digit())) { Some(n) => crate::i18n::tf("Macro {n}", &[("n", n)]), None => choice.label.clone() } };
                slots = slots.child(self.chip(format!("macro-slot-{value}"), text, slot == value, cx, move |this, cx| {
                    this.macros.slot = value;
                    this.macros.step_edit = None;
                    this.macros.steps.clear();
                    this.macros.confirming = false;
                    this.macros.error = None;
                    cx.notify();
                }));
            }
            card = card.child(label("Macro")).child(h_flex().child(slots));
        }
        let takeover = spec.takeover;
        if fixed.is_none() && !spec.buttons.is_empty() {
            let mut buttons = segmented(cx);
            for choice in &spec.buttons {
                let value = choice.value;
                buttons = buttons.child(self.chip(
                    format!("macro-button-{value}"),
                    choice.label.clone(),
                    button == value,
                    cx,
                    move |this, cx| {
                        this.macros.button = Some(value);
                        if takeover {
                            this.takeover_load(value, cx);
                        }
                        cx.notify();
                    },
                ));
            }
            card = card.child(label("Button")).child(h_flex().child(buttons));
        }

        let in_library = self.macros.editing.is_some();
        if !in_library && !modes(spec).is_empty() {
            let mut picker = segmented(cx);
            for (mode, text) in modes(spec) {
                let mode = *mode;
                picker = picker.child(self.chip(format!("macro-mode-{text}"), text.to_string(), self.macros.mode() == mode, cx, move |this, cx| {
                    this.macros.mode = Some(mode);
                    cx.notify();
                }));
            }
            card = card.child(label("Plays")).child(h_flex().child(picker));
        }

        let mut delays = segmented(cx);
        for ms in DELAYS {
            let text = if ms == 0 { crate::i18n::t("None").to_string() } else { format!("{ms} ms") };
            delays = delays.child(self.chip(format!("macro-delay-{ms}"), text, self.macros.delay() == ms, cx, move |this, cx| {
                this.macros.delay = Some(ms);
                cx.notify();
            }));
        }
        card = card.child(label("Delay for new steps")).child(h_flex().child(delays));

        let modifiers = spec.modifiers;
        if let Some(handle) = self.macros.recorder.clone() {
            let focus = handle.clone();
            let spec = spec.clone();
            card = card.child(
                div()
                    .id("macro-recorder")
                    .track_focus(&handle)
                    .px_3()
                    .py_3()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .focus(move |style| style.border_color(accent))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(muted)
                    .child(crate::i18n::t("Click here, then type. Each key is added as a press and a release."))
                    .on_click(cx.listener(move |_, _, window, cx| window.focus(&focus, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        cx.stop_propagation();
                        if event.is_held {
                            return;
                        }
                        let Some(text) = super::receiver_panel::combination(&event.keystroke) else { return };
                        let mut parts: Vec<&str> = text.trim_start_matches("Keyboard: ").split('+').collect();
                        let Some(key) = parts.pop() else { return };
                        if !modifiers && !parts.is_empty() {
                            this.macros.error = Some("This mouse's macros can't hold Ctrl, Shift, Alt or Win.".to_string());
                        } else {
                            this.macros.record(key, &parts, &spec);
                        }
                        cx.notify();
                    })),
            );
        }
        #[cfg(target_os = "windows")]
        if spec.takeover && spec.modifiers {
            let spec = spec.clone();
            card = card.child(h_flex().child(self.chip(
                "macro-add-win-tab".to_string(),
                "+ Win + Tab".to_string(),
                false,
                cx,
                move |this, cx| {
                    this.macros.record("Tab", &["Win"], &spec);
                    cx.notify();
                },
            )));
        }
        if spec.mouse {
            let mut clicks = h_flex().gap_1().flex_wrap();
            for name in ["Left", "Right", "Middle", "Back", "Forward"] {
                let spec = spec.clone();
                clicks = clicks.child(self.chip(format!("macro-click-{name}"), crate::i18n::tf("+ {name} click", &[("name", crate::i18n::t(name))]), false, cx, move |this, cx| {
                    this.macros.record(&format!("Mouse {name}"), &[], &spec);
                    cx.notify();
                }));
            }
            card = card.child(clicks);
        }

        let mut steps = h_flex().gap_1().flex_wrap();
        let editing_step = self.macros.step_edit.as_ref().map(|(index, _, _)| *index);
        let dragging = cx.has_active_drag();
        if !self.macros.steps.is_empty() && !self.macros.steps.first().is_some_and(is_pause) {
            let start = div()
                .id("macro-wait-start")
                .rounded_md()
                .drag_over::<DelayDrag>(move |style, _, _, _| style.bg(Hsla { a: 0.35, ..accent }).border_color(accent))
                .on_drop(cx.listener(|this, drag: &DelayDrag, _, cx| {
                    this.macros.move_delay(drag.from, None);
                    cx.notify();
                }));
            steps = steps.child(if dragging {
                start.w(px(32.)).h(px(20.)).border_1().border_dashed().border_color(Hsla { a: 0.6, ..muted })
            } else {
                start.h(px(20.))
            });
        }
        for (index, step) in self.macros.steps.iter().enumerate() {
            let arrow = if step.down { "↓" } else { "↑" };
            let picked = editing_step == Some(index);
            let target = (!is_pause(step)).then_some(index);
            if target.is_some() {
                steps = steps.child(
                    div()
                        .id(SharedString::from(format!("macro-step-{index}")))
                        .cursor_pointer()
                        .border_1()
                        .border_color(if picked { accent } else { Hsla { a: 0.0, ..accent } })
                        .hover(move |style| style.border_color(Hsla { a: 0.6, ..accent }))
                        .on_click(cx.listener(move |this, _, window, cx| this.edit_step(index, window, cx)))
                        .drag_over::<DelayDrag>(move |style, _, _, _| style.border_color(accent))
                        .on_drop(cx.listener(move |this, drag: &DelayDrag, _, cx| {
                            this.macros.move_delay(drag.from, Some(index));
                            cx.notify();
                        }))
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(Hsla { a: 0.08, ..fg })
                        .text_xs()
                        .child(format!("{arrow} {}", crate::macro_runner::keymap::layout_label(&step.key))),
                );
            }
            let ms = step.delay;
            let wait = div()
                .id(SharedString::from(format!("macro-wait-{index}")))
                .rounded_md()
                .text_xs()
                .drag_over::<DelayDrag>(move |style, _, _, _| style.bg(Hsla { a: 0.35, ..accent }).border_color(accent))
                .on_drop(cx.listener(move |this, drag: &DelayDrag, _, cx| {
                    this.macros.move_delay(drag.from, target);
                    cx.notify();
                }));
            steps = steps.child(if ms == 0 && dragging {
                wait.w(px(32.)).h(px(20.)).border_1().border_dashed().border_color(Hsla { a: 0.6, ..muted })
            } else if ms == 0 {
                wait.w(px(4.)).h(px(20.))
            } else {
                wait.px_2()
                    .py_0p5()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if picked { accent } else { Hsla { a: 0.3, ..fg } })
                    .text_color(muted)
                    .on_click(cx.listener(move |this, _, window, cx| this.edit_step(index, window, cx)))
                    .on_drag(DelayDrag { from: index, ms }, |drag, grabbed, _, cx| cx.new(|_| DelayPreview { ms: drag.ms, grabbed }))
                    .child(format!("{ms} ms"))
            });
        }
        card = card.child(note(crate::i18n::tf("{n} of {most} steps", &[("n", &self.macros.count(spec).to_string()), ("most", &spec.max_steps.to_string())]))).child(steps);
        if let Some((index, input, _)) = &self.macros.step_edit {
            if let Some(step) = self.macros.steps.get(*index) {
                let index = *index;
                let lead = self.macros.steps.first().is_some_and(is_pause);
                let earlier = if is_pause(step) || step.delay == 0 {
                    None
                } else if index == 0 || (index == 1 && lead) {
                    Some(None)
                } else {
                    Some(Some(index - 1))
                };
                let later = (step.delay > 0 && index + 1 < self.macros.steps.len()).then_some(index + 1);
                let what = if is_pause(step) {
                    crate::i18n::t("Wait at the start").to_string()
                } else {
                    crate::i18n::tf("Wait after {arrow} {key}", &[("arrow", if step.down { "↓" } else { "↑" }), ("key", &crate::macro_runner::keymap::layout_label(&step.key))])
                };
                card = card.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(note(what))
                        .child(div().w(px(90.)).child(Input::new(input)))
                        .child(note("ms".to_string()))
                        .child(Button::new("macro-step-earlier").compact().ghost().label(crate::i18n::t("← Earlier")).disabled(earlier.is_none()).on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(at) = earlier.and_then(|to| this.macros.move_delay(index, to)) {
                                this.edit_step(at, window, cx);
                            }
                        })))
                        .child(Button::new("macro-step-later").compact().ghost().label(crate::i18n::t("Later →")).disabled(later.is_none()).on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(at) = later.and_then(|to| this.macros.move_delay(index, Some(to))) {
                                this.edit_step(at, window, cx);
                            }
                        })))
                        .child(Button::new("macro-step-none").compact().ghost().label(crate::i18n::t("Remove delay")).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(step) = this.macros.steps.get_mut(index) {
                                step.delay = 0;
                            }
                            this.macros.steps.retain(|step| !is_pause(step) || step.delay > 0);
                            this.macros.step_edit = None;
                            cx.notify();
                        })))
                        .child(Button::new("macro-step-all").compact().ghost().label(crate::i18n::t("Use for all steps")).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(delay) = this.macros.steps.get(index).map(|s| s.delay) {
                                this.macros.steps.iter_mut().for_each(|s| s.delay = delay);
                            }
                            cx.notify();
                        })))
                        .child(Button::new("macro-step-done").compact().ghost().label(crate::i18n::t("Done")).on_click(cx.listener(|this, _, _, cx| {
                            this.macros.step_edit = None;
                            cx.notify();
                        }))),
                );
            }
        } else if !self.macros.steps.is_empty() {
            card = card.child(note("Click a key to set the wait after it. Drag a delay to a gap between keys to move it.".to_string()));
        }

        let empty = self.macros.steps.is_empty();
        let busy = self.macros.busy;
        let small = |id: &'static str, text: &'static str, enabled: bool| {
            Button::new(id).compact().ghost().label(crate::i18n::t(text)).disabled(!enabled)
        };
        let mut actions = h_flex()
            .gap_2()
            .justify_end()
            .child(small("macro-undo", "Remove last", !empty).on_click(cx.listener(|this, _, _, cx| {
                this.macros.step_edit = None;
                this.macros.steps.pop();
                cx.notify();
            })))
            .child(small("macro-clear", "Clear", !empty).on_click(cx.listener(|this, _, _, cx| {
                this.macros.step_edit = None;
                this.macros.steps.clear();
                cx.notify();
            })));
        if in_library {
            actions = actions.child(small("macro-cancel", "Cancel", !busy).on_click(cx.listener(|this, _, _, cx| {
                this.macros.editing = None;
                this.macros.naming = None;
                this.macros.error = None;
                cx.notify();
            })));
        } else if spec.readable {
            let text = if takeover { "Load saved" } else if device == "keyboard" { "Read from keyboard" } else { "Read from mouse" };
            actions = actions.child(small("macro-read", text, !busy).on_click(cx.listener(move |this, _, _, cx| {
                if takeover {
                    this.takeover_load(button, cx);
                } else {
                    this.macro_run("read", json!({ "slot": slot, "button": button }), |_, _| {}, cx)
                }
            })));
        }
        let warns = spec.warning.is_some();
        let confirming = self.macros.confirming;
        let library_spec = spec.clone();
        actions = actions.child(
            Button::new("macro-save")
                .compact()
                .label(crate::i18n::t(if in_library { "Save macro" } else if confirming { "Erase the others and save" } else if takeover { "Save" } else if device == "keyboard" { "Save to keyboard" } else { "Save to mouse" }))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.macros.editing.is_some() {
                        this.save_library_macro(&library_spec, button, cx);
                    } else if takeover {
                        this.takeover_save(button, cx);
                    } else if warns && !this.macros.confirming {
                        this.macros.confirming = true;
                        cx.notify();
                    } else {
                        let args = json!({ "slot": slot, "button": button, "steps": this.macros.steps });
                        this.macro_run("save", args, |_, _| {}, cx);
                    }
                })),
        );
        if confirming {
            card = card.children(spec.warning.clone().map(|w| div().text_sm().text_color(cx.theme().danger).child(crate::i18n::lookup(&w).map(str::to_string).unwrap_or(w))));
        }
        card = card.child(actions);
        if busy {
            card = card.child(note("Working…".to_string()));
        }
        card.children(self.macros.error.clone().map(|e| div().text_sm().text_color(cx.theme().danger).child(crate::i18n::lookup(&e).map(str::to_string).unwrap_or(e))))
    }
}

fn typed_delay(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().map(|ms| ms.min(60_000))
}

const KINDS: [(Mode, &str); 4] =
    [(Mode::Once, "No repeat"), (Mode::Hold, "Repeat while holding"), (Mode::Toggle, "Toggle"), (Mode::Sequence, "Sequence")];

const PARTS: [&str; 3] = ["On press", "While holding", "On release"];

fn split_place(place: &str) -> Option<(Option<&str>, &str, u16)> {
    let (rest, control) = place.rsplit_once('/')?;
    let (game, device) = rest.rsplit_once('/').map_or((None, rest), |(game, device)| (Some(game), device));
    device.contains(':').then_some((game, device, control.parse().ok()?))
}

const KEYS_IN_USE: &str = "All {n} toggle keys are in use. Remove a Toggle macro from another button first.";
const MOST_GAME_MACROS: &str = "Games can use macros on {n} buttons at a time. Remove one from another button first.";

pub(super) fn no_room(buttons: usize) -> String {
    match buttons {
        0 => crate::i18n::tf(KEYS_IN_USE, &[("n", &crate::macro_runner::triggers::KEYS.to_string())]),
        n => crate::i18n::tf(MOST_GAME_MACROS, &[("n", &n.to_string())]),
    }
}

fn trigger_macro(key: u8) -> TakeoverMacro {
    let name = crate::macro_runner::triggers::key_name(key);
    let steps = vec![Step { key: name.clone(), down: true, delay: 0 }, Step { key: name, down: false, delay: 20 }];
    TakeoverMacro { steps, mode: Mode::Once, hold: vec![], release: vec![] }
}

fn assemble(mode: Mode, steps: Vec<Step>, parts: [Vec<Step>; 3]) -> Option<TakeoverMacro> {
    let [_, hold, release] = parts;
    let (hold, release) = if mode == Mode::Sequence { (hold, release) } else { (Vec::new(), Vec::new()) };
    (!steps.is_empty() || !hold.is_empty() || !release.is_empty()).then_some(TakeoverMacro { steps, mode, hold, release })
}

fn summary(body: &TakeoverMacro) -> String {
    let kind = KINDS.iter().find(|(k, _)| *k == body.mode).map_or("", |(_, text)| text);
    let keys = [&body.steps, &body.hold, &body.release]
        .into_iter()
        .flatten()
        .filter(|s| s.down)
        .map(|s| crate::macro_runner::keymap::layout_label(&s.key))
        .collect::<Vec<_>>()
        .join(", ");
    let keys = if keys.chars().count() > 40 { format!("{}…", keys.chars().take(40).collect::<String>()) } else { keys };
    crate::i18n::tf("{kind} · {keys}", &[("kind", crate::i18n::t(kind)), ("keys", &keys)])
}

const MODES: [(Mode, &str); 3] = [(Mode::Once, "No repeat"), (Mode::Hold, "Repeat while holding"), (Mode::Toggle, "Toggle")];

fn modes(spec: &MacroPanel) -> &'static [(Mode, &'static str)] {
    if spec.takeover { &MODES } else { &[] }
}

pub(super) fn row_target(spec: &MacroPanel, row: usize) -> Option<i64> {
    let target = if spec.takeover {
        1i64 << u32::try_from(row).ok().filter(|row| (2..16).contains(row))?
    } else {
        i64::try_from(row).ok()?
    };
    spec.buttons.iter().any(|b| b.value == target).then_some(target)
}

pub(super) fn row_label(offer: Option<(&MacroPanel, i64)>, has_macro: impl Fn(i64) -> bool, stored: String) -> String {
    match offer {
        Some((spec, target)) if spec.takeover && has_macro(target) => "Macro".to_string(),
        _ => stored,
    }
}

pub(super) fn control_target(spec: &MacroPanel, control: i64) -> Option<i64> {
    (spec.takeover && spec.buttons.iter().any(|b| b.value == control)).then_some(control)
}

pub(super) fn usable(spec: &MacroPanel) -> bool {
    !spec.takeover || cfg!(any(target_os = "windows", target_os = "linux", target_os = "macos"))
}

pub(super) fn for_game_profile(spec: &MacroPanel) -> Option<MacroPanel> {
    if spec.game_buttons.is_empty() || !usable(&MacroPanel { takeover: true, ..spec.clone() }) {
        return None;
    }
    Some(MacroPanel {
        slots: vec![],
        buttons: spec.game_buttons.clone(),
        max_steps: 64,
        modifiers: true,
        mouse: false,
        readable: true,
        warning: None,
        note: "Plays while the game runs.".into(),
        takeover: true,
        game_buttons: spec.game_buttons.clone(),
        inline: spec.inline,
    })
}

fn with_stored_rows(mut game: MacroPanel, rows: Option<usize>) -> MacroPanel {
    let on_profile = game.buttons.iter().any(|b| b.value == i64::from(crate::macro_runner::HOST_BUTTONS[0]));
    if let Some(rows) = rows.filter(|_| on_profile) {
        game.buttons = (2..rows.min(16)).map(|row| crate::hid::MacroChoice { value: 1 << row, label: String::new() }).collect();
    }
    game
}

#[cfg(test)]
mod tests {
    use super::{control_target, for_game_profile, modes, row_label, row_target, typed_delay, MacroEditor, MacroPanel, Mode};
    use crate::hid::MacroChoice;

    fn spec(takeover: bool) -> MacroPanel {
        MacroPanel {
            slots: vec![],
            buttons: vec![],
            max_steps: 10,
            modifiers: true,
            mouse: false,
            readable: true,
            warning: None,
            note: String::new(),
            takeover,
            game_buttons: vec![],
            inline: false,
        }
    }

    fn onboard_view(sector: u32, actions: &[&str]) -> super::AppView {
        let profile = |n: u32| {
            let buttons: Vec<_> = actions.iter().map(|a| super::json!({ "action": a })).collect();
            super::json!({ "sector": n, "enabled": true, "isCurrent": n == sector, "crcValid": true, "buttonAssignments": buttons })
        };
        let status = super::json!({ "brand": "Logitech", "deviceMode": "Onboard", "onboardProfileFormat": { "supported": true, "writable": true } });
        let mut view = super::AppView::new();
        view.devices.tiles = vec![super::Tile {
            keyboard: false,
            key: "046d:c54f".into(),
            name: String::new(),
            default_name: String::new(),
            brand: "Logitech".into(),
            display_brand: "Logitech".into(),
            art: None,
            stock_art: None,
            side_art: None,
            status: super::TileStatus::Connected(super::DeviceReadout::from_status(&status, None, Default::default())),
        }];
        view.devices.open = Some("046d:c54f".into());
        view.devices.onboard_key = Some("046d:c54f".into());
        view.devices.onboard = serde_json::from_value(super::json!({ "profiles": [profile(1), profile(2)], "actions": [] })).ok();
        view.macros.lib = Some(super::Library::read(None));
        view
    }

    #[test]
    fn a_macro_counts_as_on_a_button_only_in_its_profile_and_while_the_button_holds_one() {
        let spec = spec(false);
        let mut view = onboard_view(2, &["Left click", "Right click", "Middle click", "Macro"]);
        let place = view.place(&spec, 3).unwrap();
        assert_eq!(place, "046d:c54f/2/3");
        view.library().set_used(&place, Some(7));
        assert_eq!(view.macro_on(&spec, 3), Some(7));
        view.devices.onboard.as_mut().unwrap().profiles.iter_mut().for_each(|p| p.is_current = p.sector == 1);
        assert_eq!(view.macro_on(&spec, 3), None);
        let mut view = onboard_view(2, &["Left click", "Right click", "Middle click", "Back"]);
        view.library().set_used(&place, Some(7));
        assert_eq!(view.macro_on(&spec, 3), None);
    }

    #[test]
    fn a_macro_edited_while_the_app_was_closed_still_reaches_its_buttons() {
        let path = std::env::temp_dir().join(format!("openmouse-outdated-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (old, new) = (super::trigger_macro(0x68), super::trigger_macro(0x69));
        let mut lib = super::Library::read(Some(path.clone()));
        let id = lib.put(None, "Macro 2", new.clone());
        for place in ["game/046d:c54f/8", "@host/046d:c54f/16", "gone/046d:c54f/8"] {
            lib.set_used(place, Some(id));
        }
        let mut view = onboard_view(2, &["Left click"]);
        view.macros.lib = Some(lib);
        let holding = |control: u16, body: &super::TakeoverMacro| crate::profiles::GameProfile { button_macros: [(control, body.clone())].into(), ..Default::default() };
        view.profiles.set("game", "046d:c54f", holding(8, &old), false);
        view.profiles.set(super::HOST_PROFILE, "046d:c54f", holding(16, &new), false);
        assert_eq!(view.outdated_places(), [("game/046d:c54f/8".to_string(), new)]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn in_host_mode_back_and_forward_take_macros_the_app_plays() {
        let panel = |takeover: bool| super::json!({
            "slots": [], "buttons": [{ "value": 3, "label": "Button 4" }], "maxSteps": 10, "modifiers": true, "mouse": false, "readable": false, "warning": null,
            "note": "Stored on the mouse.", "takeover": takeover, "inline": true, "gameButtons": [{ "value": 8, "label": "Back" }, { "value": 16, "label": "Forward" }],
        });
        let mut view = onboard_view(2, &["Left click", "Right click", "Middle click", "Back"]);
        let set = |view: &mut super::AppView, mode: &str, takeover: bool| {
            let super::TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
            r.mode = Some(mode.into());
            r.tabs.macros = serde_json::from_value(panel(takeover)).ok();
            r.clone()
        };
        let r = set(&mut view, "Onboard", false);
        let spec = view.button_macro_spec(&r).unwrap();
        assert!(!spec.takeover);
        assert_eq!(view.place(&spec, 3).as_deref(), Some("046d:c54f/2/3"));
        let r = set(&mut view, "Host", false);
        let spec = view.button_macro_spec(&r).unwrap();
        assert_eq!((spec.takeover, spec.note.as_str()), (true, "Plays while OpenMouse is running."));
        assert_eq!([2, 3, 4].map(|row| row_target(&spec, row)), [None, Some(8), Some(16)]);
        assert_eq!(view.place(&spec, 8).as_deref(), Some("@host/046d:c54f/8"));
        assert!(!view.has_takeover_macro(8));
        let body = super::trigger_macro(0x68);
        let host = crate::profiles::GameProfile { button_macros: [(8, body)].into(), ..Default::default() };
        view.profiles.set(super::HOST_PROFILE, "046d:c54f", host, false);
        assert!(view.has_takeover_macro(8) && !view.has_takeover_macro(16));
        assert_eq!(super::split_place("@host/046d:c54f/8"), Some((Some("@host"), "046d:c54f", 8)));
        let r = set(&mut view, "Host", true);
        let spec = view.button_macro_spec(&r).unwrap();
        assert_eq!(view.place(&spec, 195).as_deref(), Some("046d:c54f/195"));
        assert!(!view.has_takeover_macro(8));
    }

    #[test]
    fn in_host_mode_every_button_is_shown_and_back_and_forward_open_a_macro() {
        let _guard = crate::i18n::language_test_guard(crate::i18n::Language::English);
        let host_view = |model: &str| {
            let mut view = onboard_view(2, &["Left click", "Right click", "Middle click", "Keyboard: A", "Forward"]);
            view.devices.tiles[0].default_name = model.into();
            let super::TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
            r.mode = Some("Host".into());
            r.onboard_profiles_writable = true;
            r.tabs.macros = serde_json::from_value(super::json!({
                "slots": [], "buttons": [{ "value": 3, "label": "Button 4" }], "maxSteps": 10, "modifiers": true, "mouse": false, "readable": false, "warning": null,
                "note": "Stored on the mouse.", "takeover": false, "inline": true, "gameButtons": [{ "value": 8, "label": "Back" }, { "value": 16, "label": "Forward" }],
            }))
            .ok();
            let r = r.clone();
            (view, r)
        };
        for (model, rows, printed) in [("PRO X 3 SUPERSTRIKE", [0, 1, 2, 3, 4], [1, 2, 3, 4, 5]), ("G502 X PLUS", [0, 1, 2, 3, 5], [1, 2, 3, 4, 5])] {
            let (mut view, mut r) = host_view(model);
            let host = crate::profiles::GameProfile { button_macros: [(16, super::trigger_macro(0x68))].into(), ..Default::default() };
            view.profiles.set(super::HOST_PROFILE, "046d:c54f", host, false);
            let buttons = view.host_buttons(&view.button_macro_spec(&r).unwrap());
            assert_eq!(buttons.iter().map(|b| b.n).collect::<Vec<_>>(), rows, "{model}");
            assert_eq!(buttons.iter().map(|b| b.printed).collect::<Vec<_>>(), printed, "{model}");
            let offered: Vec<_> = buttons.iter().map(|b| b.offer.as_ref().map(|(_, target, name)| (*target, name.as_str()))).collect();
            assert_eq!(offered, [None, None, None, Some((8, "Back")), Some((16, "Forward"))], "{model}");
            assert_eq!(buttons.iter().map(|b| b.shown.as_str()).collect::<Vec<_>>(), ["Left click", "Right click", "Middle click", "Back", "Macro"], "{model}");
            assert_eq!(view.host_hint(&r, &buttons), Some("Only Back and Forward can have a macro here. Onboard memory mode allows more buttons."));
            r.onboard_profiles_writable = false;
            assert_eq!(view.host_hint(&r, &buttons), Some("Only Back and Forward can have a macro here."));
            let shown = |names: &[&str]| {
                let maps = names.iter().map(|name| (std::path::PathBuf::from(name), super::super::button_map::map_for(std::path::Path::new(name)).unwrap())).collect();
                super::super::button_map::with_offers(maps, &buttons).len()
            };
            assert_eq!(shown(&["logitech-g502.png"]), 0, "{model}");
            assert_eq!(shown(&["logitech-pro-x3-superstrike.png"]), 1, "{model}");
            let mut buttons = view.host_buttons(&view.button_macro_spec(&r).unwrap());
            buttons[2].offer = buttons[3].offer.clone().map(|(spec, _, name)| (spec, 4, name));
            assert_eq!(view.host_hint(&r, &buttons), None);
        }
    }

    #[test]
    fn a_place_tells_the_game_and_take_over_buttons_from_the_ones_on_the_mouse() {
        assert_eq!(super::split_place("steam-730/046d:c54f/8"), Some((Some("steam-730"), "046d:c54f", 8)));
        assert_eq!(super::split_place("046d:b034/195"), Some((None, "046d:b034", 195)));
        assert_eq!(super::split_place("046d:c54f/1/3"), None);
    }

    #[test]
    fn a_wait_at_the_start_takes_no_step_and_both_parts_on_the_mouse_share_the_limit() {
        let spec = |takeover| MacroPanel { max_steps: 4, ..spec(takeover) };
        let wait = || crate::macro_runner::player::Step { key: super::PAUSE.into(), down: false, delay: 300 };
        let mut editor = MacroEditor { steps: vec![wait()], mode: Some(Mode::Sequence), ..Default::default() };
        editor.record("A", &[], &spec(false));
        editor.record("B", &[], &spec(false));
        assert_eq!((editor.count(&spec(false)), editor.steps.len()), (4, 5));
        assert!(editor.error.is_none());
        editor.parts[0] = std::mem::take(&mut editor.steps);
        editor.part = 2;
        assert_eq!((editor.count(&spec(false)), editor.count(&spec(true))), (4, 0));
        editor.record("C", &[], &spec(false));
        assert!(editor.error.is_some() && editor.steps.is_empty());
        editor.record("C", &[], &spec(true));
        assert!(editor.error.is_none());
    }

    #[test]
    fn a_typed_delay_is_whole_milliseconds_up_to_a_minute() {
        assert_eq!(typed_delay(" 125 "), Some(125));
        assert_eq!(typed_delay("0"), Some(0));
        assert_eq!(typed_delay("99999"), Some(60_000));
        assert_eq!(typed_delay(""), None);
        assert_eq!(typed_delay("-5"), None);
    }

    #[test]
    fn a_stored_button_row_shows_the_app_macro_that_replaces_it() {
        let mut game = spec(true);
        game.buttons = choices(&[0x08, 0x10]);
        let has = |target: i64| target == 0x08;
        assert_eq!(row_label(Some((&game, 0x08)), has, "Back".into()), "Macro");
        assert_eq!(row_label(Some((&game, 0x10)), has, "Forward".into()), "Forward");
        assert_eq!(row_label(None, has, "Back".into()), "Back");
        assert_eq!(row_label(Some((&spec(false), 0x08)), has, "Back".into()), "Back");
    }

    fn choices(values: &[i64]) -> Vec<MacroChoice> {
        values.iter().map(|v| MacroChoice { value: *v, label: String::new() }).collect()
    }

    #[test]
    fn onboard_rows_carry_their_own_macro_slot() {
        let mut onboard = spec(false);
        onboard.buttons = choices(&[2, 3, 4, 5]);
        assert_eq!(row_target(&onboard, 0), None);
        assert_eq!(row_target(&onboard, 1), None);
        assert_eq!(row_target(&onboard, 3), Some(3));
        assert_eq!(control_target(&onboard, 3), None);
    }

    #[test]
    fn every_stored_button_but_left_and_right_takes_a_game_macro() {
        let mut view = onboard_view(1, &["Left click"; 11]);
        let super::TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
        r.tabs.macros = serde_json::from_value(super::json!({
            "slots": [], "buttons": [{ "value": 2, "label": "Button 3" }], "maxSteps": 10, "modifiers": true, "mouse": false, "readable": false, "warning": null,
            "note": "Stored on the mouse.", "takeover": false, "inline": true, "gameButtons": [{ "value": 8, "label": "Back" }, { "value": 16, "label": "Forward" }],
        }))
        .ok();
        r.onboard_profiles_writable = true;
        let offered = |view: &super::AppView| -> Vec<usize> {
            let super::TileStatus::Connected(r) = &view.devices.tiles[0].status else { unreachable!() };
            let spec = view.button_macro_spec(r).unwrap();
            assert!(spec.takeover);
            (0..20).filter(|row| row_target(&spec, *row) == Some(1 << row)).collect()
        };
        view.page = super::Page::Games;
        view.profile_editor = Some("steam-1".into());
        assert_eq!(offered(&view), (2..11).collect::<Vec<_>>());
        let set = |view: &mut super::AppView, mode: &str, writable: bool| {
            let super::TileStatus::Connected(r) = &mut view.devices.tiles[0].status else { unreachable!() };
            (r.mode, r.onboard_profiles_writable) = (Some(mode.into()), writable);
        };
        set(&mut view, "Host", true);
        assert_eq!(offered(&view), [3, 4]);
        set(&mut view, "Onboard", true);
        assert_eq!(offered(&view), (2..11).collect::<Vec<_>>());
        set(&mut view, "Onboard", false);
        assert_eq!(offered(&view), [3, 4]);
    }

    fn one_more_game_macro(set: impl FnOnce(&mut crate::profiles::GameProfile, &mut crate::hid::OnboardProfile, usize, u8)) -> (usize, Option<usize>) {
        use crate::macro_runner::triggers::game_room;
        let mouse = "046d:c54f";
        let room = game_room(mouse, &Default::default());
        let key = (0x68..0x74).find(|key| game_room(mouse, &[*key].into()) < room).unwrap();
        let last = 1 + room;
        let mut view = onboard_view(1, &["Left click"; 16]);
        let mut profile = crate::profiles::GameProfile { button_macros: (2..last).map(|row| (1 << row, Default::default())).collect(), ..Default::default() };
        set(&mut profile, &mut view.devices.onboard.as_mut().unwrap().profiles[0], last, key);
        view.profiles.set("steam-1", mouse, profile, false);
        (room, view.full_for_macro("steam-1", mouse, 1 << last))
    }

    #[test]
    fn a_command_the_new_macro_replaces_takes_no_spare_key() {
        let command = |row: usize, key: u8| (format!("logi.button.primary.{row}"), super::json!(format!("Keyboard: {}", crate::macro_runner::triggers::key_name(key))));
        assert_eq!(one_more_game_macro(|_, _, _, _| {}).1, None);
        assert_eq!(one_more_game_macro(|profile, _, last, key| profile.controls.extend([command(last, key)])).1, None);
        let (room, full) = one_more_game_macro(|profile, _, last, key| profile.controls.extend([command(last + 1, key)]));
        assert_eq!(full, Some(room - 1));
    }

    #[test]
    fn a_spare_key_on_the_g_shift_layer_leaves_one_macro_less() {
        let (room, full) = one_more_game_macro(|_, mouse, _, key| mouse.g_shift_assignments = vec![super::json!({ "raw": [0x80, 2, 0, key] })]);
        assert_eq!(full, Some(room - 1));
    }

    #[test]
    fn a_mouse_with_take_over_buttons_keeps_them_in_a_game() {
        let mut mx = spec(true);
        mx.game_buttons = choices(&[0xc3]);
        let game = super::with_stored_rows(for_game_profile(&mx).unwrap(), Some(11));
        assert_eq!(game.buttons.iter().map(|b| b.value).collect::<Vec<_>>(), [0xc3]);
    }

    #[test]
    fn host_side_buttons_sit_on_the_back_and_forward_rows() {
        let mut host = spec(true);
        host.buttons = choices(&[0x08, 0x10]);
        assert_eq!(row_target(&host, 3), Some(0x08));
        assert_eq!(row_target(&host, 4), Some(0x10));
        assert_eq!(row_target(&host, 2), None);
    }

    #[test]
    fn take_over_buttons_are_matched_by_control_id() {
        let mut mx = spec(true);
        mx.buttons = choices(&[0x00c3]);
        assert_eq!(control_target(&mx, 0x00c3), Some(0x00c3));
        assert_eq!(control_target(&mx, 0x0050), None);
        assert_eq!(row_target(&mx, 3), None);
    }

    #[test]
    fn a_fresh_macro_keeps_the_button_window_on_its_macro_tab() {
        let mut editor = MacroEditor::default();
        editor.offer = Some((spec(false), 3, "Back".into()));
        editor.tab = true;
        editor.steps.push(crate::macro_runner::player::Step { key: "A".into(), down: true, delay: 20 });
        editor.fresh();
        assert!(editor.offer.is_some());
        assert!(editor.tab);
        assert!(editor.steps.is_empty());
    }

    #[test]
    fn the_list_shows_the_type_and_each_pressed_key_once() {
        let step = |key: &str, down| crate::macro_runner::player::Step { key: key.into(), down, delay: 20 };
        let body = |steps| crate::macro_runner::TakeoverMacro { steps, mode: Mode::Toggle, hold: vec![], release: vec![] };
        assert_eq!(super::summary(&body(vec![step("Ctrl", true), step("C", true), step("C", false), step("Ctrl", false)])), "Toggle · Ctrl, C");
        let long: Vec<_> = (0..30).map(|_| step("Space", true)).collect();
        assert!(super::summary(&body(long)).ends_with('…'));
    }

    #[test]
    fn a_toggle_on_the_mouse_stores_a_press_of_its_spare_key() {
        let step = |key: &str, down, delay| crate::macro_runner::player::Step { key: key.into(), down, delay };
        let stored = super::trigger_macro(0x69);
        assert_eq!(stored.mode, Mode::Once);
        assert_eq!(stored.steps, vec![step("F14", true, 0), step("F14", false, 20)]);
    }

    #[test]
    fn only_a_sequence_keeps_its_hold_and_release_parts() {
        let step = |key: &str| vec![crate::macro_runner::player::Step { key: key.into(), down: true, delay: 0 }];
        let parts = || [vec![], step("B"), step("C")];
        let toggle = super::assemble(Mode::Toggle, step("A"), parts()).unwrap();
        assert!(toggle.hold.is_empty() && toggle.release.is_empty());
        let sequence = super::assemble(Mode::Sequence, vec![], parts()).unwrap();
        assert_eq!((sequence.hold, sequence.release), (step("B"), step("C")));
        assert!(super::assemble(Mode::Once, vec![], parts()).is_none());
    }

    #[test]
    fn game_profiles_use_take_over_buttons() {
        let mut onboard = spec(false);
        assert!(for_game_profile(&onboard).is_none());
        onboard.game_buttons = vec![MacroChoice { value: 8, label: "Back".into() }];
        let game = for_game_profile(&onboard).unwrap();
        assert!(game.takeover);
        assert_eq!(game.buttons.iter().map(|b| b.value).collect::<Vec<_>>(), vec![8]);
        assert_eq!(game.note, "Plays while the game runs.");
        assert!(game.max_steps > 0);
    }

    #[test]
    fn mode_picker_only_for_takeover() {
        assert!(modes(&spec(false)).is_empty());
        let offered: Vec<Mode> = modes(&spec(true)).iter().map(|(m, _)| *m).collect();
        assert_eq!(offered, vec![Mode::Once, Mode::Hold, Mode::Toggle]);
    }

    #[test]
    fn a_recorded_combination_wraps_the_key_in_its_modifiers() {
        let mut editor = MacroEditor::default();
        editor.record("C", &["Ctrl", "Shift"], &spec(true));
        let shape: Vec<(String, bool)> = editor.steps.iter().map(|s| (s.key.clone(), s.down)).collect();
        let want = [("Ctrl", true), ("Shift", true), ("C", true), ("C", false), ("Shift", false), ("Ctrl", false)];
        assert_eq!(shape, want.map(|(k, d)| (k.to_string(), d)));
        assert!(editor.steps.iter().all(|s| s.delay == 20));
    }

    #[test]
    fn a_dragged_delay_moves_after_the_key_it_lands_on_and_adds_to_its_wait() {
        let mut editor = MacroEditor::default();
        editor.delay = Some(0);
        editor.record("A", &[], &spec(true));
        editor.record("B", &[], &spec(true));
        editor.steps[1].delay = 100;
        editor.steps[2].delay = 5;
        assert_eq!(editor.move_delay(1, Some(2)), Some(2));
        assert_eq!(editor.steps.iter().map(|s| s.delay).collect::<Vec<_>>(), [0, 0, 105, 0]);
        assert_eq!(editor.move_delay(2, Some(0)), Some(0));
        assert_eq!(editor.steps.iter().map(|s| s.delay).collect::<Vec<_>>(), [105, 0, 0, 0]);
        assert_eq!(editor.move_delay(0, Some(9)), None);
        assert_eq!(editor.steps[0].delay, 105);
        assert_eq!(editor.move_delay(0, None), Some(0));
        assert!(super::is_pause(&editor.steps[0]));
        assert_eq!(editor.steps.iter().map(|s| s.delay).collect::<Vec<_>>(), [105, 0, 0, 0, 0]);
        assert_eq!(editor.move_delay(0, None), None);
        assert_eq!(editor.move_delay(0, Some(2)), Some(1));
        let left: Vec<(&str, u32)> = editor.steps.iter().map(|s| (s.key.as_str(), s.delay)).collect();
        assert_eq!(left, [("A", 0), ("A", 105), ("B", 0), ("B", 0)]);
    }

    #[test]
    fn a_full_macro_refuses_more_rather_than_cutting_a_key_in_half() {
        let mut editor = MacroEditor::default();
        let small = MacroPanel { max_steps: 3, ..spec(true) };
        editor.record("A", &[], &small);
        editor.record("B", &[], &small);
        assert_eq!(editor.steps.len(), 2);
        assert!(editor.error.is_some());
    }
}
