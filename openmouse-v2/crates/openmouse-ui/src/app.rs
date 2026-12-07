use crate::state::AppState;
use openmouse_core::engine::EngineCmd;
use rune::{Cx, El, Key, KeyEvent, Tx};

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // Reduce Motion (Settings): every spring in this commit snaps to target.
    cx.reduced_motion(s.settings.reduce_motion);
    // Debug animation-speed (Settings): slow the whole animation clock for spring inspection.
    if (s.anim_speed - 1.0).abs() > 0.001 {
        cx.time_scale(s.anim_speed);
    }
    let kit = crate::theme::build_kit(s, cx.system_dark());
    let mut layer: Vec<El> = Vec::new();
    let body = crate::view::shell::view(s, &kit, &mut layer);
    crate::view::overlays::mount(s, &kit, &mut layer);
    rune_kit::root(body, layer)
}

pub fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        s.palette_open = !s.palette_open;
        if s.palette_open {
            s.palette_sel = 0;
        }
        return true;
    }
    if ev.is_command('r') {
        s.send(EngineCmd::Rescan);
        return true;
    }
    if ev.is_command('i') || (ev.key == Key::Tab && ev.mods.ctrl) {
        s.inspector_open = !s.inspector_open;
        return true;
    }
    if ev.is_command('b') {
        s.mutate_settings(|st| st.sidebar_collapsed = !st.sidebar_collapsed);
        return true;
    }
    if ev.is_command('/') {
        s.modal = if matches!(s.modal, crate::state_extras::ActiveModal::HelpFaq { .. }) {
            crate::state_extras::ActiveModal::None
        } else {
            crate::state_extras::ActiveModal::HelpFaq { expanded: Some(0) }
        };
        return true;
    }
    if s.palette_open && ev.is_command('n') {
        s.palette_navigate(true, tx);
        return true;
    }
    if s.palette_open && ev.is_command('p') {
        s.palette_navigate(false, tx);
        return true;
    }
    // Ctrl+Enter applies all staged changes (pre-flight may raise the confirm modal).
    // With the palette open, Enter (with or without Ctrl) executes the selected row.
    let primary_enter = ev.key == Key::Enter && (ev.mods.ctrl || ev.mods.cmd || ev.mods.logo);
    if primary_enter && !s.palette_open {
        if !s.staged_writes.is_empty() {
            s.apply_staged();
            return true;
        }
        return false;
    }
    match &ev.key {
        Key::Escape => {
            if s.palette_open {
                s.palette_open = false;
                return true;
            }
            if s.pending_warning.is_some() {
                s.pending_warning = None;
                return true;
            }
            if !matches!(s.modal, crate::state_extras::ActiveModal::None) {
                s.modal = crate::state_extras::ActiveModal::None;
                return true;
            }
            if s.inspector_open {
                s.inspector_open = false;
                return true;
            }
            if !s.staged_writes.is_empty() {
                s.discard_staged();
                return true;
            }
            false
        }
        Key::Down => {
            if s.palette_open {
                s.palette_navigate(true, tx);
                return true;
            }
            if tx.focused().is_none() {
                s.cycle_device(1);
                true
            } else {
                false
            }
        }
        Key::Up => {
            if s.palette_open {
                s.palette_navigate(false, tx);
                return true;
            }
            if tx.focused().is_none() {
                s.cycle_device(-1);
                true
            } else {
                false
            }
        }
        Key::Enter => {
            if s.palette_open {
                return s.execute_palette_selected(tx);
            }
            false
        }
        Key::Text(t) => {
            if tx.focused().is_some() {
                return false;
            }
            match t.as_str() {
                "1" => {
                    s.active_nav = crate::state::Nav::Devices;
                    true
                }
                "2" => {
                    s.active_nav = crate::state::Nav::Profiles;
                    true
                }
                "3" => {
                    s.active_nav = crate::state::Nav::Lab;
                    true
                }
                "4" => {
                    s.active_nav = crate::state::Nav::Settings;
                    true
                }
                "5" => {
                    s.active_nav = crate::state::Nav::UsbRouting;
                    true
                }
                "r" => {
                    if s.active_nav == crate::state::Nav::UsbRouting {
                        s.rescan_usb();
                        true
                    } else {
                        false
                    }
                }
                "j" => {
                    s.cycle_device(1);
                    true
                }
                "k" => {
                    s.cycle_device(-1);
                    true
                }
                "u" => s.undo_staged(),
                "[" => {
                    s.cycle_tab(-1);
                    true
                }
                "]" => {
                    s.cycle_tab(1);
                    true
                }
                "," if s.active_nav == crate::state::Nav::Devices => s.cycle_dpi_stage(-1),
                "." if s.active_nav == crate::state::Nav::Devices => s.cycle_dpi_stage(1),
                "-" if s.active_nav == crate::state::Nav::Devices => s.nudge_active_dpi(-1),
                "=" | "+" if s.active_nav == crate::state::Nav::Devices => s.nudge_active_dpi(1),
                _ => false,
            }
        }
        _ => false,
    }
}
