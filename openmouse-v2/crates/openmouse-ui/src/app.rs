use crate::state::AppState;
use openmouse_core::engine::EngineCmd;
use rune::{Cx, El, Key, KeyEvent, Tx};

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let kit = crate::theme::build_kit(s, cx.system_dark());
    let mut layer: Vec<El> = Vec::new();
    let body = crate::view::shell::view(s, &kit, &mut layer);
    crate::view::overlays::mount(s, &kit, &mut layer);
    rune_kit::root(body, layer)
}

pub fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        s.palette_open = !s.palette_open;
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
            false
        }
        Key::Down => {
            if tx.focused().is_none() {
                s.cycle_device(1);
                true
            } else {
                false
            }
        }
        Key::Up => {
            if tx.focused().is_none() {
                s.cycle_device(-1);
                true
            } else {
                false
            }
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
                "j" => {
                    s.cycle_device(1);
                    true
                }
                "k" => {
                    s.cycle_device(-1);
                    true
                }
                "[" => {
                    s.cycle_tab(-1);
                    true
                }
                "]" => {
                    s.cycle_tab(1);
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}
