//! Native GPUI Razer Tartarus V2 20-Key + Thumb + 8-Way D-Pad + Scroll Wheel
//! interactive keymap & profile editor.

use super::device_page::divider;
use super::widgets::{panel, segmented};
use super::*;
use crate::tartarus::{self, MacroDraftStep, ProfileLedColor, TartarusAction};
use gpui_kit::component::input::{Input, InputEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BindCategory {
    Default,
    Keyboard,
    Turbo,
    Mouse,
    Macro,
    Profile,
    Disabled,
}

impl BindCategory {
    const ALL: [Self; 7] = [
        Self::Default,
        Self::Keyboard,
        Self::Turbo,
        Self::Mouse,
        Self::Macro,
        Self::Profile,
        Self::Disabled,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Keyboard => "keyboard",
            Self::Turbo => "turbo",
            Self::Mouse => "mouse",
            Self::Macro => "macro",
            Self::Profile => "profile",
            Self::Disabled => "disabled",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Keyboard => "Keyboard",
            Self::Turbo => "Turbo",
            Self::Mouse => "Mouse",
            Self::Macro => "Macro",
            Self::Profile => "Profile",
            Self::Disabled => "Disabled",
        }
    }

    fn from_action(action: &TartarusAction) -> Self {
        match action {
            TartarusAction::Default => Self::Default,
            TartarusAction::Key { .. } => Self::Keyboard,
            TartarusAction::Repeat { .. } => Self::Turbo,
            TartarusAction::MouseButton { .. } | TartarusAction::MouseWheel { .. } => Self::Mouse,
            TartarusAction::Macro { .. } => Self::Macro,
            TartarusAction::SwitchProfile { .. } | TartarusAction::CycleProfile => Self::Profile,
            TartarusAction::Disabled => Self::Disabled,
        }
    }
}

const KEY_GROUPS: &[&str] = &["Letters", "Numbers", "Function", "Special", "Navigation", "Numpad", "Media"];

pub(super) struct TartarusUiState {
    pub(super) selected_key: &'static str,
    pub(super) category: Option<BindCategory>,
    pub(super) key_group: &'static str,
    pub(super) mod_ctrl: bool,
    pub(super) mod_shift: bool,
    pub(super) mod_alt: bool,
    pub(super) mod_meta: bool,
    pub(super) turbo_interval_ms: u32,
    pub(super) macro_draft_mode: crate::macro_runner::player::Mode,
    pub(super) macro_draft_delay_ms: u32,
    pub(super) macro_live_timing: bool,
    pub(super) macro_draft_steps: Vec<MacroDraftStep>,
    pub(super) macro_recorder: Option<FocusHandle>,
    pub(super) macro_recording: bool,
    pub(super) macro_last_key_at: Option<std::time::Instant>,
    pub(super) macro_name_input: Option<(Entity<InputState>, Subscription)>,
    pub(super) installing_perm: bool,
}

impl Default for TartarusUiState {
    fn default() -> Self {
        Self {
            selected_key: "k01",
            category: None,
            key_group: "Letters",
            mod_ctrl: false,
            mod_shift: false,
            mod_alt: false,
            mod_meta: false,
            turbo_interval_ms: 50,
            macro_draft_mode: crate::macro_runner::player::Mode::Once,
            macro_draft_delay_ms: 50,
            macro_live_timing: false,
            macro_draft_steps: Vec::new(),
            macro_recorder: None,
            macro_recording: false,
            macro_last_key_at: None,
            macro_name_input: None,
            installing_perm: false,
        }
    }
}

impl AppView {
    pub(super) fn prepare_tartarus_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target_idx = if self.editing_profile().is_some() {
            self.profile_target()
        } else {
            Some(self.devices.selected)
        };
        let on_tartarus_keys = target_idx
            .and_then(|i| self.devices.tiles.get(i))
            .is_some_and(|t| t.is_tartarus())
            && self.devices.tab == DeviceTab::Keys;
        if !on_tartarus_keys {
            self.tartarus_ui.macro_recording = false;
            return;
        }
        if self.tartarus_ui.macro_recorder.is_none() {
            self.tartarus_ui.macro_recorder = Some(cx.focus_handle());
        }
        if self.tartarus_ui.macro_name_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Macro name (optional, e.g. Quick Loot)…"));
            let sub = cx.subscribe_in(&input, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.tartarus_ui.macro_name_input = Some((input, sub));
        }
    }

    fn active_tartarus_profile(&self) -> tartarus::TartarusProfile {
        if let Some((gid, dev)) = self.editing_profile() {
            if let Some(prof) = self
                .profile_for(&gid, &dev)
                .and_then(|p| p.controls.get(tartarus::GAME_KEYMAP_CONTROL_ID).cloned())
                .and_then(|v| serde_json::from_value::<tartarus::TartarusProfile>(v).ok())
            {
                return prof;
            }
            return tartarus::TartarusProfile {
                name: self.game_name(&gid),
                led_color: ProfileLedColor::Green,
                bindings: std::collections::BTreeMap::new(),
            };
        }
        tartarus::global().config().current_profile().clone()
    }

    fn set_tartarus_binding(&mut self, key_id: &str, action: TartarusAction, cx: &mut Context<Self>) {
        if let Some((gid, dev)) = self.editing_profile() {
            let mut prof = self.active_tartarus_profile();
            if matches!(action, TartarusAction::Default) {
                prof.bindings.remove(key_id);
            } else {
                prof.bindings.insert(key_id.to_string(), action);
            }
            let val = serde_json::to_value(&prof).ok();
            self.edit_profile(
                &gid,
                &dev,
                move |p| {
                    p.controls.remove(tartarus::GAME_PROFILE_CONTROL_ID);
                    if let Some(v) = val {
                        p.controls.insert(tartarus::GAME_KEYMAP_CONTROL_ID.into(), v);
                    }
                },
                cx,
            );
            return;
        }
        tartarus::global().set_binding(key_id, action);
    }

    fn set_tartarus_led(&mut self, color: ProfileLedColor, cx: &mut Context<Self>) {
        if let Some((gid, dev)) = self.editing_profile() {
            let mut prof = self.active_tartarus_profile();
            prof.led_color = color;
            if let Ok(val) = serde_json::to_value(&prof) {
                self.edit_profile(
                    &gid,
                    &dev,
                    move |p| {
                        p.controls.remove(tartarus::GAME_PROFILE_CONTROL_ID);
                        p.controls.insert(tartarus::GAME_KEYMAP_CONTROL_ID.into(), val);
                    },
                    cx,
                );
            }
            return;
        }
        tartarus::global().set_profile_led(color);
    }

    fn reset_tartarus_profile(&mut self, cx: &mut Context<Self>) {
        if let Some((gid, dev)) = self.editing_profile() {
            self.edit_profile(
                &gid,
                &dev,
                |p| {
                    p.controls.remove(tartarus::GAME_KEYMAP_CONTROL_ID);
                    p.controls.remove(tartarus::GAME_PROFILE_CONTROL_ID);
                },
                cx,
            );
            return;
        }
        tartarus::global().reset_current_profile();
    }

    fn copy_overview_to_game_tartarus(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some((gid, dev)) = self.editing_profile() else { return };
        let cfg = tartarus::global().config();
        let Some(src) = cfg.profiles.get(idx).cloned() else { return };
        let prof = tartarus::TartarusProfile {
            name: self.game_name(&gid),
            led_color: src.led_color,
            bindings: src.bindings,
        };
        if let Ok(val) = serde_json::to_value(&prof) {
            self.edit_profile(
                &gid,
                &dev,
                move |p| {
                    p.controls.remove(tartarus::GAME_PROFILE_CONTROL_ID);
                    p.controls.insert(tartarus::GAME_KEYMAP_CONTROL_ID.into(), val);
                },
                cx,
            );
        }
    }

    fn select_tartarus_key(&mut self, key_id: &'static str) {
        let action = self.active_tartarus_profile().action_for(key_id);
        self.tartarus_ui.selected_key = key_id;
        self.tartarus_ui.category = Some(BindCategory::from_action(&action));
        match action {
            TartarusAction::Key { ctrl, shift, alt, meta, .. } => {
                self.tartarus_ui.mod_ctrl = ctrl;
                self.tartarus_ui.mod_shift = shift;
                self.tartarus_ui.mod_alt = alt;
                self.tartarus_ui.mod_meta = meta;
            }
            TartarusAction::Repeat { interval_ms, .. } => {
                self.tartarus_ui.mod_ctrl = false;
                self.tartarus_ui.mod_shift = false;
                self.tartarus_ui.mod_alt = false;
                self.tartarus_ui.mod_meta = false;
                self.tartarus_ui.turbo_interval_ms = interval_ms;
            }
            _ => {
                self.tartarus_ui.mod_ctrl = false;
                self.tartarus_ui.mod_shift = false;
                self.tartarus_ui.mod_alt = false;
                self.tartarus_ui.mod_meta = false;
            }
        }
    }

    fn render_tartarus_key_tile(
        &self,
        key_id: &'static str,
        width: f32,
        height: f32,
        profile: &tartarus::TartarusProfile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;

        let Some(spec) = tartarus::key_spec(key_id) else {
            return div().w(px(width)).h(px(height)).into_any_element();
        };
        let action = profile.action_for(key_id);
        let is_selected = self.tartarus_ui.selected_key == key_id;
        let is_custom = action.is_custom();
        let mapped_text = action.short_label(spec.default_label);

        let bg_col = if is_selected {
            Hsla { a: 0.22, ..accent }
        } else if is_custom {
            Hsla { a: 0.11, ..accent }
        } else {
            Hsla { a: 0.04, ..fg }
        };
        let border_col = if is_selected {
            accent
        } else if is_custom {
            Hsla { a: 0.55, ..accent }
        } else {
            Hsla { a: 0.6, ..border }
        };

        div()
            .id(SharedString::from(format!("tartarus-key-{key_id}")))
            .cursor_pointer()
            .w(px(width))
            .h(px(height))
            .px_1p5()
            .py_0p5()
            .rounded_md()
            .border(px(if is_selected { 2.0 } else { 1.0 }))
            .border_color(border_col)
            .bg(bg_col)
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(if is_selected || is_custom { accent } else { Hsla { a: 0.72, ..muted } })
                    .child(spec.badge),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(if is_custom || is_selected { FontWeight::BOLD } else { FontWeight::MEDIUM })
                    .text_color(if matches!(action, TartarusAction::Disabled) {
                        muted
                    } else if is_custom || is_selected {
                        fg
                    } else {
                        Hsla { a: 0.88, ..fg }
                    })
                    .truncate()
                    .child(mapped_text),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_tartarus_key(key_id);
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn render_tartarus_keys_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;
        let warn: Hsla = rgb(0xf59e0b).into();

        let engine = tartarus::global();
        let cfg = engine.config();
        let st = engine.status();
        let editing_game = self.editing_profile().is_some();
        let profile = self.active_tartarus_profile();
        let selected_id = self.tartarus_ui.selected_key;
        let selected_spec = tartarus::key_spec(selected_id).unwrap_or(&tartarus::TARTARUS_KEYS[0]);
        let selected_action = profile.action_for(selected_id);
        let active_cat = self.tartarus_ui.category.unwrap_or_else(|| BindCategory::from_action(&selected_action));

        let status_label = if st.running {
            format!("Remapper Live · {} input node(s)", st.grabbed_nodes)
        } else if st.needs_input_permission {
            "Input Permission Needed".into()
        } else if cfg.enabled {
            "Remapper Inactive".into()
        } else {
            "Remapper Off".into()
        };
        let status_tone = if st.running {
            accent
        } else if st.needs_input_permission {
            warn
        } else {
            muted
        };

        // 1) Engine & Profile header card
        let mut profile_chips = h_flex().gap_1p5().flex_wrap();
        for (i, p) in cfg.profiles.iter().enumerate() {
            let active = !editing_game && i == cfg.active_profile;
            let dot_col: Hsla = rgb(p.led_color.hex_u32()).into();
            let count = p.custom_count();
            let label = if count > 0 {
                format!("{} ({count})", p.name)
            } else {
                p.name.clone()
            };
            profile_chips = profile_chips.child(
                div()
                    .id(SharedString::from(format!("tartarus-prof-{i}")))
                    .cursor_pointer()
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { accent } else { border })
                    .bg(if active { Hsla { a: 0.16, ..accent } } else { Hsla { a: 0.03, ..fg } })
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().size(px(8.)).rounded_full().bg(dot_col))
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(if active { fg } else { muted }).child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if editing_game {
                            this.copy_overview_to_game_tartarus(i, cx);
                            this.select_tartarus_key(this.tartarus_ui.selected_key);
                            this.tartarus_ui.category = None;
                            this.show_toast(format!("Copied Profile {} into this game profile", i + 1), false, cx);
                        } else {
                            tartarus::global().select_profile(i);
                            this.select_tartarus_key(this.tartarus_ui.selected_key);
                            this.tartarus_ui.category = None;
                            cx.notify();
                        }
                    })),
            );
        }

        let mut led_chips = h_flex().gap_1p5().flex_wrap();
        for col in ProfileLedColor::ALL {
            let active = profile.led_color == col;
            let dot: Hsla = rgb(col.hex_u32()).into();
            led_chips = led_chips.child(
                div()
                    .id(SharedString::from(format!("tartarus-led-{}", col.label())))
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(if active { dot } else { border })
                    .bg(if active { Hsla { a: 0.18, ..dot } } else { Hsla { a: 0.02, ..fg } })
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().size(px(7.)).rounded_full().bg(dot))
                    .child(div().text_xs().text_color(if active { fg } else { muted }).child(col.label()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_tartarus_led(col, cx);
                        cx.notify();
                    })),
            );
        }

        let mut header_card = panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(if editing_game {
                                "Game Keymap & Macros · Razer Tartarus V2"
                            } else {
                                "Razer Tartarus V2 · 20-Key Remapper"
                            }))
                            .child(div().text_xs().text_color(muted).child(if editing_game {
                                "Edit keys and macros specifically for this game. Separate from Overview — restored automatically when the game closes."
                            } else {
                                "Remaps keys 01–20, thumb key, 8-way D-pad, and scroll wheel in real time."
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(Hsla { a: 0.45, ..status_tone })
                                    .bg(Hsla { a: 0.12, ..status_tone })
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(status_tone)
                                    .child(status_label),
                            )
                            .child(
                                Switch::new("tartarus-remapper-toggle")
                                    .checked(cfg.enabled)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        let on = *checked;
                                        cx.spawn(async move |view, cx| {
                                            cx.background_executor()
                                                .spawn(async move { tartarus::global().set_enabled(on) })
                                                .await;
                                            let _ = view.update(cx, |_, cx| cx.notify());
                                        })
                                        .detach();
                                        let _ = this;
                                    })),
                            ),
                    ),
            );

        if st.needs_input_permission {
            let installing = self.tartarus_ui.installing_perm;
            header_card = header_card.child(
                div()
                    .w_full()
                    .p_2p5()
                    .rounded_md()
                    .border_1()
                    .border_color(Hsla { a: 0.45, ..warn })
                    .bg(Hsla { a: 0.08, ..warn })
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(fg)
                                    .child("Linux needs a udev rule granting seat access (uaccess) to the Tartarus V2 input nodes (1532:022b)."),
                            )
                            .child(
                                Button::new("tartarus-fix-perm")
                                    .compact()
                                    .label(if installing { "Installing…" } else { "Fix Input Permissions" })
                                    .disabled(installing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.tartarus_ui.installing_perm = true;
                                        cx.notify();
                                        cx.spawn(async move |view, cx| {
                                            let res = cx
                                                .background_executor()
                                                .spawn(async move {
                                                    let r = tartarus::install_input_udev_rule();
                                                    if r.is_ok() {
                                                        tartarus::global().start_if_enabled();
                                                    }
                                                    r
                                                })
                                                .await;
                                            let _ = view.update(cx, |v, cx| {
                                                v.tartarus_ui.installing_perm = false;
                                                match res {
                                                    Ok(()) => v.show_toast("Tartarus V2 input permissions installed!", false, cx),
                                                    Err(e) => v.show_toast(e, true, cx),
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    })),
                            ),
                    ),
            );
        } else if let Some(err) = &st.error {
            header_card = header_card.child(div().text_xs().text_color(warn).child(err.clone()));
        }

        header_card = header_card
            .child(divider(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(if editing_game {
                        "Copy Starting Layout from Overview Profile (optional)"
                    } else {
                        "Active Profile"
                    }))
                    .child(profile_chips),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(if editing_game {
                        "Game Side Profile LED Color"
                    } else {
                        "Side Profile LED Color"
                    }))
                    .child(led_chips),
            );

        // 2) Visual Razer Tartarus V2 Keypad Layout (matches physical 01..19 + Scroll + Thumb + D-Pad + 20)
        const KW: f32 = 58.0;
        const KH: f32 = 46.0;
        let row1 = h_flex()
            .gap_1p5()
            .child(self.render_tartarus_key_tile("k01", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k02", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k03", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k04", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k05", KW, KH, &profile, cx));
        let row2 = h_flex()
            .gap_1p5()
            .child(self.render_tartarus_key_tile("k06", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k07", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k08", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k09", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k10", KW, KH, &profile, cx));
        let row3 = h_flex()
            .gap_1p5()
            .child(self.render_tartarus_key_tile("k11", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k12", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k13", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k14", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k15", KW, KH, &profile, cx));
        let wheel_col = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.render_tartarus_key_tile("wheel_up", KW, 40.0, &profile, cx))
            .child(self.render_tartarus_key_tile("wheel_click", KW, 40.0, &profile, cx))
            .child(self.render_tartarus_key_tile("wheel_down", KW, 40.0, &profile, cx));
        let row4 = h_flex()
            .gap_1p5()
            .items_start()
            .child(self.render_tartarus_key_tile("k16", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k17", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k18", KW, KH, &profile, cx))
            .child(self.render_tartarus_key_tile("k19", KW, KH, &profile, cx))
            .child(wheel_col);

        let main_grid = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("Main Keypad (01–19) & Scroll Wheel"))
            .child(row1)
            .child(row2)
            .child(row3)
            .child(row4);

        let dpad_cross = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(self.render_tartarus_key_tile("dpad_up", 58.0, 46.0, &profile, cx))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(self.render_tartarus_key_tile("dpad_left", 58.0, 46.0, &profile, cx))
                    .child(
                        div()
                            .size(px(28.))
                            .rounded_full()
                            .border_1()
                            .border_color(border)
                            .bg(Hsla { a: 0.05, ..fg })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(muted)
                            .child("8W"),
                    )
                    .child(self.render_tartarus_key_tile("dpad_right", 58.0, 46.0, &profile, cx)),
            )
            .child(self.render_tartarus_key_tile("dpad_down", 58.0, 46.0, &profile, cx));

        let thumb_module = div()
            .flex()
            .flex_col()
            .gap_2()
            .items_center()
            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child("Thumb Module & Key 20"))
            .child(self.render_tartarus_key_tile("thumb", 150.0, 46.0, &profile, cx))
            .child(dpad_cross)
            .child(self.render_tartarus_key_tile("k20", 150.0, 46.0, &profile, cx));

        let keypad_card = panel(cx)
            .child(
                h_flex()
                    .gap_6()
                    .items_start()
                    .flex_wrap()
                    .child(main_grid)
                    .child(thumb_module),
            );

        // 3) Key Binding Inspector for the clicked key
        let mut cat_bar = segmented(cx);
        for cat in BindCategory::ALL {
            cat_bar = cat_bar.child(self.chip(
                format!("tartarus-cat-{}", cat.id()),
                cat.label().into(),
                active_cat == cat,
                cx,
                move |this, cx| {
                    this.tartarus_ui.category = Some(cat);
                    match cat {
                        BindCategory::Default => {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Default, cx);
                        }
                        BindCategory::Disabled => {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Disabled, cx);
                        }
                        _ => {}
                    }
                    cx.notify();
                },
            ));
        }

        let mut inspector = panel(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(format!("Key {} · Default: {}", selected_spec.badge, selected_spec.default_label)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(accent)
                                    .child(format!("Current binding: {}", selected_action.short_label(selected_spec.default_label))),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("tartarus-reset-key")
                                    .compact()
                                    .ghost()
                                    .label("Reset Key")
                                    .disabled(!selected_action.is_custom())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Default, cx);
                                        this.tartarus_ui.category = Some(BindCategory::Default);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("tartarus-reset-profile")
                                    .compact()
                                    .ghost()
                                    .label("Reset Profile")
                                    .disabled(profile.custom_count() == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reset_tartarus_profile(cx);
                                        this.tartarus_ui.category = None;
                                        this.show_toast("Tartarus V2 profile reset to defaults", false, cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(cat_bar);

        match active_cat {
            BindCategory::Default => {
                inspector = inspector.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("Sends the standard factory key ({}). Pick Keyboard, Mouse, Profile, or Disabled above to remap.", selected_spec.default_label)),
                );
            }
            BindCategory::Disabled => {
                inspector = inspector.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("This input is disabled and will be ignored while the remapper is active."),
                );
            }
            BindCategory::Keyboard => {
                let (cur_code, cur_ctrl, cur_shift, cur_alt, cur_meta) = match selected_action {
                    TartarusAction::Key { code, ctrl, shift, alt, meta } => (Some(code), ctrl, shift, alt, meta),
                    _ => (
                        None,
                        self.tartarus_ui.mod_ctrl,
                        self.tartarus_ui.mod_shift,
                        self.tartarus_ui.mod_alt,
                        self.tartarus_ui.mod_meta,
                    ),
                };

                let mod_row = h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_wrap()
                    .child(div().text_xs().text_color(muted).child("Modifiers:"))
                    .child(self.chip("tartarus-mod-ctrl".into(), "Ctrl".into(), self.tartarus_ui.mod_ctrl, cx, move |this, cx| {
                        this.tartarus_ui.mod_ctrl = !this.tartarus_ui.mod_ctrl;
                        if let Some(code) = cur_code {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Key {
                                code,
                                ctrl: this.tartarus_ui.mod_ctrl,
                                shift: this.tartarus_ui.mod_shift,
                                alt: this.tartarus_ui.mod_alt,
                                meta: this.tartarus_ui.mod_meta,
                            }, cx);
                        }
                        cx.notify();
                    }))
                    .child(self.chip("tartarus-mod-shift".into(), "Shift".into(), self.tartarus_ui.mod_shift, cx, move |this, cx| {
                        this.tartarus_ui.mod_shift = !this.tartarus_ui.mod_shift;
                        if let Some(code) = cur_code {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Key {
                                code,
                                ctrl: this.tartarus_ui.mod_ctrl,
                                shift: this.tartarus_ui.mod_shift,
                                alt: this.tartarus_ui.mod_alt,
                                meta: this.tartarus_ui.mod_meta,
                            }, cx);
                        }
                        cx.notify();
                    }))
                    .child(self.chip("tartarus-mod-alt".into(), "Alt".into(), self.tartarus_ui.mod_alt, cx, move |this, cx| {
                        this.tartarus_ui.mod_alt = !this.tartarus_ui.mod_alt;
                        if let Some(code) = cur_code {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Key {
                                code,
                                ctrl: this.tartarus_ui.mod_ctrl,
                                shift: this.tartarus_ui.mod_shift,
                                alt: this.tartarus_ui.mod_alt,
                                meta: this.tartarus_ui.mod_meta,
                            }, cx);
                        }
                        cx.notify();
                    }))
                    .child(self.chip("tartarus-mod-meta".into(), "Super".into(), self.tartarus_ui.mod_meta, cx, move |this, cx| {
                        this.tartarus_ui.mod_meta = !this.tartarus_ui.mod_meta;
                        if let Some(code) = cur_code {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Key {
                                code,
                                ctrl: this.tartarus_ui.mod_ctrl,
                                shift: this.tartarus_ui.mod_shift,
                                alt: this.tartarus_ui.mod_alt,
                                meta: this.tartarus_ui.mod_meta,
                            }, cx);
                        }
                        cx.notify();
                    }));

                let mut group_row = h_flex().gap_1p5().flex_wrap();
                for &grp in KEY_GROUPS {
                    group_row = group_row.child(self.chip(
                        format!("tartarus-grp-{grp}"),
                        grp.into(),
                        self.tartarus_ui.key_group == grp,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.key_group = grp;
                            cx.notify();
                        },
                    ));
                }

                let mut key_grid = h_flex().gap_1p5().flex_wrap();
                for kc in tartarus::KEY_CATALOG.iter().filter(|k| k.group == self.tartarus_ui.key_group) {
                    let is_bound = cur_code == Some(kc.code)
                        && cur_ctrl == self.tartarus_ui.mod_ctrl
                        && cur_shift == self.tartarus_ui.mod_shift
                        && cur_alt == self.tartarus_ui.mod_alt
                        && cur_meta == self.tartarus_ui.mod_meta;
                    let code = kc.code;
                    key_grid = key_grid.child(self.chip(
                        format!("tartarus-bind-k-{code}"),
                        kc.label.into(),
                        is_bound,
                        cx,
                        move |this, cx| {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Key {
                                code,
                                ctrl: this.tartarus_ui.mod_ctrl,
                                shift: this.tartarus_ui.mod_shift,
                                alt: this.tartarus_ui.mod_alt,
                                meta: this.tartarus_ui.mod_meta,
                            }, cx);
                            cx.notify();
                        },
                    ));
                }

                inspector = inspector.child(mod_row).child(group_row).child(key_grid);
            }
            BindCategory::Turbo => {
                let cur_rep = match selected_action {
                    TartarusAction::Repeat { code, interval_ms } => Some((code, interval_ms)),
                    _ => None,
                };
                let iv = cur_rep.map(|(_, ms)| ms).unwrap_or(self.tartarus_ui.turbo_interval_ms);
                let mut iv_row = h_flex().gap_1p5().items_center().flex_wrap().child(div().text_xs().text_color(muted).child("Repeat interval:"));
                for ms in [25u32, 50, 100, 200, 500] {
                    iv_row = iv_row.child(self.chip(
                        format!("tartarus-turbo-iv-{ms}"),
                        format!("{ms} ms"),
                        iv == ms,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.turbo_interval_ms = ms;
                            if let Some((code, _)) = cur_rep {
                                this.set_tartarus_binding(
                                    this.tartarus_ui.selected_key,
                                    TartarusAction::Repeat { code, interval_ms: ms },
                                    cx,
                                );
                            }
                            cx.notify();
                        },
                    ));
                }
                let mut group_row = h_flex().gap_1p5().flex_wrap();
                for &grp in KEY_GROUPS {
                    group_row = group_row.child(self.chip(
                        format!("tartarus-tgrp-{grp}"),
                        grp.into(),
                        self.tartarus_ui.key_group == grp,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.key_group = grp;
                            cx.notify();
                        },
                    ));
                }
                let mut key_grid = h_flex().gap_1p5().flex_wrap();
                for kc in tartarus::KEY_CATALOG.iter().filter(|k| k.group == self.tartarus_ui.key_group) {
                    let code = kc.code;
                    let effective_ms = cur_rep.map(|(_, ms)| ms).unwrap_or(self.tartarus_ui.turbo_interval_ms);
                    key_grid = key_grid.child(self.chip(
                        format!("tartarus-tbind-{code}"),
                        kc.label.into(),
                        cur_rep.is_some_and(|(c, _)| c == code),
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.turbo_interval_ms = effective_ms;
                            this.set_tartarus_binding(
                                this.tartarus_ui.selected_key,
                                TartarusAction::Repeat { code, interval_ms: effective_ms },
                                cx,
                            );
                            cx.notify();
                        },
                    ));
                }
                inspector = inspector
                    .child(div().text_xs().text_color(warn).child("Hold-to-Repeat taps the chosen key repeatedly while held. Check your game's anti-cheat rules before enabling."))
                    .child(iv_row)
                    .child(group_row)
                    .child(key_grid);
            }
            BindCategory::Macro => {
                let macros = tartarus::list_library_macros();
                let bound_id = match &selected_action {
                    TartarusAction::Macro { macro_id, .. } => Some(*macro_id),
                    _ => None,
                };
                let mut lib_row = h_flex().gap_1p5().flex_wrap();
                for m in &macros {
                    let mid = m.id;
                    let mname = m.name.clone();
                    let is_bound = bound_id == Some(mid);
                    let mode_tag = match m.body.mode {
                        crate::macro_runner::player::Mode::Once => "Once",
                        crate::macro_runner::player::Mode::Hold => "Hold",
                        crate::macro_runner::player::Mode::Toggle => "Toggle",
                        crate::macro_runner::player::Mode::Sequence => "Seq",
                    };
                    let step_count = (m.body.steps.len() / 2).max(1);
                    lib_row = lib_row.child(
                        h_flex()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(if is_bound { accent } else { border })
                            .bg(if is_bound { Hsla { a: 0.16, ..accent } } else { Hsla { a: 0.03, ..fg } })
                            .child(
                                div()
                                    .id(SharedString::from(format!("tartarus-lib-macro-{mid}")))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(if is_bound { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .text_color(if is_bound { fg } else { Hsla { a: 0.85, ..fg } })
                                    .child(format!("{} · {mode_tag} ({step_count})", m.name))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_tartarus_binding(
                                            this.tartarus_ui.selected_key,
                                            TartarusAction::Macro { macro_id: mid, name: mname.clone() },
                                            cx,
                                        );
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("tartarus-del-macro-{mid}")))
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_1()
                                    .text_xs()
                                    .text_color(muted)
                                    .hover(|s| s.text_color(rgb(0xef4444)))
                                    .child("×")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        tartarus::delete_library_macro(mid);
                                        if bound_id == Some(mid) {
                                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::Default, cx);
                                        }
                                        this.show_toast("Macro deleted from library", false, cx);
                                        cx.notify();
                                    })),
                            ),
                    );
                }

                // Live Click-to-Record Macro Builder
                let draft_mode = self.tartarus_ui.macro_draft_mode;
                let draft_delay = self.tartarus_ui.macro_draft_delay_ms;
                let live_timing = self.tartarus_ui.macro_live_timing;
                let recording = self.tartarus_ui.macro_recording;
                let rec_red: Hsla = rgb(0xef4444).into();

                let mut mode_row = h_flex().gap_1p5().items_center().flex_wrap().child(div().text_xs().text_color(muted).child("Mode:"));
                for (m, lbl) in [
                    (crate::macro_runner::player::Mode::Once, "Play Once"),
                    (crate::macro_runner::player::Mode::Hold, "While Held"),
                    (crate::macro_runner::player::Mode::Toggle, "Toggle"),
                ] {
                    mode_row = mode_row.child(self.chip(
                        format!("tartarus-mmode-{lbl}"),
                        lbl.into(),
                        draft_mode == m,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.macro_draft_mode = m;
                            cx.notify();
                        },
                    ));
                }

                let mut delay_row = h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_wrap()
                    .child(div().text_xs().text_color(muted).child("Timing:"))
                    .child(self.chip(
                        "tartarus-mlive".into(),
                        "Live Timing".into(),
                        live_timing,
                        cx,
                        |this, cx| {
                            this.tartarus_ui.macro_live_timing = true;
                            cx.notify();
                        },
                    ));
                for ms in [25u32, 50, 100, 250] {
                    delay_row = delay_row.child(self.chip(
                        format!("tartarus-mdelay-{ms}"),
                        format!("{ms} ms"),
                        !live_timing && draft_delay == ms,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.macro_live_timing = false;
                            this.tartarus_ui.macro_draft_delay_ms = ms;
                            cx.notify();
                        },
                    ));
                }

                let mut pause_row = h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_wrap()
                    .child(div().text_xs().text_color(muted).child("Insert pause:"));
                for ms in [100u32, 250, 500, 1000] {
                    pause_row = pause_row.child(self.chip(
                        format!("tartarus-mpause-{ms}"),
                        format!("+{ms}ms"),
                        false,
                        cx,
                        move |this, cx| {
                            this.tartarus_ui.macro_draft_steps.push(MacroDraftStep::Pause { delay_ms: ms });
                            this.tartarus_ui.macro_last_key_at = None;
                            cx.notify();
                        },
                    ));
                }

                // Focusable click-to-record box: click inside and press any keys / shortcuts!
                let recorder_box: AnyElement = if let Some(handle) = self.tartarus_ui.macro_recorder.clone() {
                    let focus = handle.clone();
                    div()
                        .id("tartarus-macro-recorder")
                        .track_focus(&handle)
                        .w_full()
                        .px_3()
                        .py_3()
                        .rounded_lg()
                        .border(px(if recording { 2.0 } else { 1.0 }))
                        .border_color(if recording { rec_red } else { Hsla { a: 0.55, ..accent } })
                        .bg(if recording { Hsla { a: 0.10, ..rec_red } } else { Hsla { a: 0.05, ..accent } })
                        .focus(move |style| style.border_color(rec_red).bg(Hsla { a: 0.10, ..rec_red }))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .size(px(9.))
                                        .rounded_full()
                                        .bg(if recording { rec_red } else { accent }),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(if recording {
                                            "Recording… press any keys or shortcuts now (click outside when done)"
                                        } else {
                                            "Click here and press the keys you want in your macro"
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(if recording { "Listening" } else { "Click to Record" }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&focus, cx);
                            this.tartarus_ui.macro_recording = true;
                            this.tartarus_ui.macro_last_key_at = None;
                            cx.notify();
                        }))
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            if this.tartarus_ui.macro_recording {
                                this.tartarus_ui.macro_recording = false;
                                this.tartarus_ui.macro_last_key_at = None;
                                cx.notify();
                            }
                        }))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            cx.stop_propagation();
                            if event.is_held {
                                return;
                            }
                            let Some(text) = super::receiver_panel::combination(&event.keystroke) else { return };
                            let mut parts: Vec<String> = text
                                .trim_start_matches("Keyboard: ")
                                .split('+')
                                .map(str::to_string)
                                .collect();
                            let Some(key) = parts.pop() else { return };
                            let now = std::time::Instant::now();
                            if this.tartarus_ui.macro_live_timing {
                                if let Some(prev_at) = this.tartarus_ui.macro_last_key_at {
                                    // Subtract the fixed 20 ms key-hold duration added during playback
                                    // so recorded key-down intervals match playback timing accurately.
                                    let elapsed = now
                                        .duration_since(prev_at)
                                        .as_millis()
                                        .saturating_sub(20)
                                        .clamp(10, 5000) as u32;
                                    if let Some(MacroDraftStep::Combo { delay_ms, .. }) = this.tartarus_ui.macro_draft_steps.last_mut() {
                                        *delay_ms = elapsed;
                                    }
                                }
                                this.tartarus_ui.macro_last_key_at = Some(now);
                            }
                            let delay_ms = this.tartarus_ui.macro_draft_delay_ms;
                            this.tartarus_ui.macro_draft_steps.push(MacroDraftStep::Combo {
                                modifiers: parts,
                                key,
                                delay_ms,
                            });
                            this.tartarus_ui.macro_recording = true;
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    div().into_any_element()
                };

                // Interactive step timeline (click any pill to remove that step)
                let mut seq_pills = h_flex().gap_1p5().flex_wrap().items_center();
                if self.tartarus_ui.macro_draft_steps.is_empty() {
                    seq_pills = seq_pills.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("No steps recorded yet — supports single keys, combos (Ctrl+C, Shift+E, Alt+Tab), and pauses."),
                    );
                } else {
                    for (i, step) in self.tartarus_ui.macro_draft_steps.iter().enumerate() {
                        let is_pause = matches!(step, MacroDraftStep::Pause { .. });
                        seq_pills = seq_pills.child(
                            div()
                                .id(SharedString::from(format!("tartarus-step-rm-{i}")))
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .border_color(if is_pause { border } else { Hsla { a: 0.45, ..accent } })
                                .bg(if is_pause { Hsla { a: 0.05, ..fg } } else { Hsla { a: 0.12, ..accent } })
                                .hover(|s| s.border_color(rec_red))
                                .text_xs()
                                .text_color(if is_pause { muted } else { fg })
                                .child(format!("{}. {}  ×", i + 1, step.display_label()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if i < this.tartarus_ui.macro_draft_steps.len() {
                                        this.tartarus_ui.macro_draft_steps.remove(i);
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                }

                let has_steps = !self.tartarus_ui.macro_draft_steps.is_empty();
                let name_input = self.tartarus_ui.macro_name_input.as_ref().map(|(i, _)| i.clone());
                let builder_box = div()
                    .w_full()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(Hsla { a: 0.03, ..fg })
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Record New Macro"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        Button::new("tartarus-m-undo")
                                            .compact()
                                            .ghost()
                                            .label("Undo")
                                            .disabled(!has_steps)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.tartarus_ui.macro_draft_steps.pop();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tartarus-m-clear")
                                            .compact()
                                            .ghost()
                                            .label("Clear")
                                            .disabled(!has_steps)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.tartarus_ui.macro_draft_steps.clear();
                                                this.tartarus_ui.macro_last_key_at = None;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(recorder_box)
                    .child(seq_pills)
                    .child(mode_row)
                    .child(delay_row)
                    .child(pause_row)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().min_w_0().children(name_input.map(|inp| Input::new(&inp))))
                            .child(
                                Button::new("tartarus-m-save")
                                    .compact()
                                    .label("Save & Bind Macro")
                                    .disabled(!has_steps)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let typed = this
                                            .tartarus_ui
                                            .macro_name_input
                                            .as_ref()
                                            .map(|(inp, _)| inp.read(cx).value().to_string())
                                            .unwrap_or_default();
                                        let mode = this.tartarus_ui.macro_draft_mode;
                                        let steps = this.tartarus_ui.macro_draft_steps.clone();
                                        match tartarus::save_recorded_macro(&typed, mode, &steps) {
                                            Ok((id, name)) => {
                                                this.set_tartarus_binding(
                                                    this.tartarus_ui.selected_key,
                                                    TartarusAction::Macro { macro_id: id, name: name.clone() },
                                                    cx,
                                                );
                                                this.tartarus_ui.macro_draft_steps.clear();
                                                this.tartarus_ui.macro_recording = false;
                                                this.tartarus_ui.macro_last_key_at = None;
                                                if let Some((inp, _)) = &this.tartarus_ui.macro_name_input {
                                                    inp.update(cx, |s, cx| s.set_value("", window, cx));
                                                }
                                                this.show_toast(format!("Saved & bound {name}"), false, cx);
                                            }
                                            Err(e) => this.show_toast(e, true, cx),
                                        }
                                        cx.notify();
                                    })),
                            ),
                    );

                inspector = inspector
                    .child(builder_box)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(if macros.is_empty() {
                                "Saved OpenMouse Macro Library (empty — record your first macro above):"
                            } else {
                                "Saved OpenMouse Macro Library (click to bind, × to delete):"
                            }))
                            .child(lib_row),
                    );
            }
            BindCategory::Mouse => {
                let mouse_opts: &[(&str, TartarusAction)] = &[
                    ("Left Click (LMB)", TartarusAction::MouseButton { code: tartarus::EV_BTN_LEFT }),
                    ("Right Click (RMB)", TartarusAction::MouseButton { code: tartarus::EV_BTN_RIGHT }),
                    ("Middle Click (MMB)", TartarusAction::MouseButton { code: tartarus::EV_BTN_MIDDLE }),
                    ("Mouse Back", TartarusAction::MouseButton { code: tartarus::EV_BTN_SIDE }),
                    ("Mouse Forward", TartarusAction::MouseButton { code: tartarus::EV_BTN_EXTRA }),
                    ("Scroll Up", TartarusAction::MouseWheel { delta: 1 }),
                    ("Scroll Down", TartarusAction::MouseWheel { delta: -1 }),
                ];
                let mut row = h_flex().gap_1p5().flex_wrap();
                for (i, (lbl, act)) in mouse_opts.iter().enumerate() {
                    let act_clone = act.clone();
                    row = row.child(self.chip(
                        format!("tartarus-bind-m-{i}"),
                        (*lbl).into(),
                        selected_action == *act,
                        cx,
                        move |this, cx| {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, act_clone.clone(), cx);
                            cx.notify();
                        },
                    ));
                }
                inspector = inspector.child(row);
            }
            BindCategory::Profile => {
                let mut row = h_flex().gap_1p5().flex_wrap();
                row = row.child(self.chip(
                    "tartarus-bind-p-cycle".into(),
                    "Cycle Next Profile".into(),
                    selected_action == TartarusAction::CycleProfile,
                    cx,
                    |this, cx| {
                        this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::CycleProfile, cx);
                        cx.notify();
                    },
                ));
                for (i, p) in cfg.profiles.iter().enumerate() {
                    let act = TartarusAction::SwitchProfile { index: i };
                    row = row.child(self.chip(
                        format!("tartarus-bind-p-{i}"),
                        format!("Switch to {}", p.name),
                        selected_action == act,
                        cx,
                        move |this, cx| {
                            this.set_tartarus_binding(this.tartarus_ui.selected_key, TartarusAction::SwitchProfile { index: i }, cx);
                            cx.notify();
                        },
                    ));
                }
                inspector = inspector.child(row);
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .min_w_0()
            .child(header_card)
            .child(keypad_card)
            .child(inspector)
            .into_any_element()
    }
}
