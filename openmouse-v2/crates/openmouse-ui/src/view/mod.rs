pub mod advanced_cards;
pub mod bento;
pub mod control;
pub mod device;
pub mod devices_home;
pub mod diagnostics_tab;
pub mod dpi_curve;
pub mod games_catalog_view;
pub mod icons;
pub mod keyboard_panels;
pub mod keyboard_view;
pub mod lab;
pub mod lab_verification;
pub mod macro_lighting;
pub mod mouse_map;
pub mod overlays;
pub mod overlays_shell;
pub mod overlays_tools;
pub mod overview_bento;
pub mod perf_extras;
pub mod profiles;
pub mod settings;
pub mod settings_extras;
pub mod settings_updates;
pub mod shell;
pub mod usb_cards;
pub mod usb_extras;
pub mod usb_model;
pub mod usb_routing;
pub mod usb_wires;
pub mod widgets;

use crate::state::AppState;
use crate::theme::{META, MICRO, MONO_META, hex_color};
use openmouse_core::engine::EngineCmd;
use rune::{Color, El, col, el, row, text};
use openmouse_protocol::DeviceReadout;
use openmouse_core::GameProfile;
use rune_kit::{Button, Kit};
use serde_json::Value;

/// One underline-tab action (see `underline_tabs`).
pub type TabAction = Box<dyn Fn(&mut AppState) + Send + Sync>;

/// Control IDs that belong on the Advanced tab (including speculative/future
/// IDs a driver may expose later). `advanced_cards` groups by these IDs, and
/// `tab_enabled` uses them so Advanced only enables with a real backing control.
pub const ADVANCED_CONTROL_IDS: &[&str] = &[
    "dongle_led", "sleep_seconds", "sleep_timeout", "x.shark.deep_sleep", "deep_sleep",
    "motion_sync", "angle_snap", "angle_snapping", "ripple_control", "competitive_mode",
    "long_range", "lod", "lift_off", "debounce", "multiclick_filter", "egg_spdt",
    "left_handed", "reverse_scroll", "tmr_actuation", "egg_8k_divider",
];

pub fn has_led_control(ro: &DeviceReadout) -> bool {
    ro.controls.iter().any(|c| c.id == "led" || c.id.starts_with("led_") || c.tab == "Lighting")
}

/// Single source of truth for tab availability: Overview/Diagnostics are
/// device-agnostic chrome (always enabled); Macros/Lighting require positive
/// control evidence (stable across connect_fast -> enrich_step, since drivers
/// either expose them from the start or never); all other tabs enable when a
/// control declares them (they may appear as enrichment adds controls).
pub fn tab_enabled(ro: &DeviceReadout, tab: &str) -> bool {
    match tab {
        "Overview" | "Diagnostics" => true,
        "Macros" => ro.control("macro_slot").is_some(),
        "Lighting" => has_led_control(ro),
        "Keyboard" => ro.is_keyboard,
        "Advanced" => {
            ro.tabs.iter().any(|t| t == "Advanced")
                || ro.controls.iter().any(|c| ADVANCED_CONTROL_IDS.contains(&c.id.as_str()))
        }
        _ => ro.tabs.iter().any(|t| t == tab),
    }
}

/// Rendered tab list with enabled flags: control-derived tabs first, then the
/// framework extras (Overview/Macros/Lighting/Advanced/Diagnostics, or the
/// keyboard set) appended if absent — same order as before, extras now gated.
pub fn device_tabs(ro: &DeviceReadout) -> Vec<(String, bool)> {
    let mut tabs = ro.tabs.clone();
    let extras: &[&str] = if ro.is_keyboard {
        &["Keyboard", "Overview", "Macros", "Lighting", "Diagnostics"]
    } else {
        &["Overview", "Macros", "Lighting", "Advanced", "Diagnostics"]
    };
    for extra in extras {
        if !tabs.iter().any(|t| t == extra) {
            tabs.push((*extra).to_string());
        }
    }
    tabs.iter().map(|t| (t.clone(), tab_enabled(ro, t))).collect()
}

pub fn enabled_tabs(ro: &DeviceReadout) -> Vec<String> {
    device_tabs(ro).into_iter().filter(|(_, e)| *e).map(|(t, _)| t).collect()
}

/// Fixed left-rail width (pt). The staged dock offsets by this to center in the main canvas.
pub const RAIL_W: f32 = 248.0;

pub fn device_list_key(key: &str) -> String {
    key.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

/// 1pt horizontal hairline across the available width.
pub fn hairline(kit: &Kit) -> El {
    el().key("hairline").h(1.0).w_full().fill(kit.c.border_weak)
}

/// Uppercase section micro-header (10.5pt semibold, letter-spaced, muted).
pub fn micro(kit: &Kit, label: &str) -> El {
    text(label.to_uppercase())
        .font(MICRO)
        .color(kit.c.text_muted)
        .key(format!("om/micro/{label}"))
}

/// Small circular status dot (6pt default).
pub fn dot(color: Color) -> El {
    el().size(6.0, 6.0).radius(3.0).fill(color)
}

/// Card surface (`bg.surface`): 8pt radius, 16px padding, 1px `border.subtle`.
/// Hierarchy comes from the surface step + hairline, never shadows.
pub fn surface_card(kit: &Kit) -> El {
    el()
        .radius(8.0)
        .fill(kit.c.layer_01)
        .border(1.0, kit.c.border_weak)
        .px(16.0)
        .py(12.0)
}

/// Solid destructive button (`danger.solid` #C42B3B, white text — never a red-text
/// ghost button). Disabled state is measurably dimmed and leaves the tab order.
pub fn danger_button<F>(kit: &rune_kit::Kit, label: &str, key: &str, disabled: bool, action: F) -> El
where
    F: Fn(&mut AppState) + Send + Sync + 'static,
{
    let mut skin = rune_kit::ButtonSkin::for_variant(kit, rune_kit::ButtonVariant::Danger);
    skin.fill = crate::theme::hex_color(crate::theme::DANGER_SOLID_HEX);
    skin.hover = crate::theme::hex_color(crate::theme::DANGER_HOVER_HEX);
    skin.pressed = crate::theme::hex_color("#8e1b27");
    skin.ink = Color::WHITE;
    skin.icon = Color::WHITE;
    skin.ring = Some((1.0, kit.c.danger.border));
    let mut base = el()
        .h(28.0)
        .px(12.0)
        .radius(6.0)
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font(rune::TextStyle::new(13.0, 500.0).lh(16.0)).color(skin.ink));
    if !disabled {
        base = base.on_press(action);
    }
    let state = if disabled { rune_kit::State::Disabled } else { rune_kit::State::Rest };
    let painted = skin.paint(kit, base, state, !disabled);
    let painted = if disabled { painted.opacity(0.45) } else { painted };
    painted
        .role("button")
        .label(label.to_string())
        .focusable(!disabled)
        .key(key.to_string())
}

pub fn with_specular(kit: &Kit, el: El) -> El {
    el.box_shadow(rune::Shadow {
        x: 0.0,
        y: 1.0,
        blur: 0.0,
        spread: 0.0,
        color: crate::theme::specular_top(kit),
        inset: true,
    })
}

/// Recessed plot surface color (DPI curve, lab scopes): near-black on dark, pale grey on light.
pub fn plot_bg(kit: &Kit) -> Color {
    if kit.dark {
        hex_color("#0d0d13")
    } else {
        hex_color("#e6e9ef")
    }
}

/// Underline tab bar sized to its labels (never truncates): label row + full-width hairline.
/// `actions[i]` runs when tab i is pressed; the active tab gets a 2pt accent underline.
/// `disabled[i]` tabs stay visible (same key/role/label) but are muted,
/// non-focusable, and carry no press handler (danger_button pattern, mod.rs above).
pub fn underline_tabs(
    kit: &Kit,
    labels: &[String],
    selected: usize,
    key_prefix: &str,
    actions: Vec<TabAction>,
    disabled: &[bool],
) -> El {
    let mut tabs = row().key(key_prefix.to_string()).gap(24.0).px(2.0);
    for (i, (label, action)) in labels.iter().zip(actions).enumerate() {
        let is_disabled = disabled.get(i).copied().unwrap_or(false);
        let active = i == selected && !is_disabled;
        let label_el = text(label.clone())
            .font(rune::TextStyle::new(13.0, if active { 500.0 } else { 400.0 }).lh(16.0))
            .color(if active {
                kit.c.text_base
            } else if is_disabled {
                kit.c.text_faint
            } else {
                kit.c.text_muted
            });
        // Text-only hover: brighten toward base on dark, darken toward base on
        // light. No background fill is ever painted behind a tab label.
        let label_el = if is_disabled {
            label_el
        } else {
            label_el.hover_brightness(if kit.dark { 1.45 } else { 0.65 })
        };
        let mut tab = col()
            .key(format!("{key_prefix}/tab_{i}"))
            .role("tab")
            .label(label.clone())
            .focusable(!is_disabled)
            .focus_selected(active)
            .h(30.0)
            .justify_end()
            .gap(5.0)
            .child(label_el)
            .child(
                el().h(2.0)
                    .w_full()
                    .radius(1.0)
                    .fill(if active { kit.c.bg_accent } else { Color::TRANSPARENT }),
            );
        if is_disabled {
            tab = tab.opacity(0.45);
        } else {
            tab = tab.on_press_tx(move |st: &mut AppState, _tx: &mut rune::Tx| (*action)(st));
        }
        tabs = tabs.child(tab);
    }
    col().w_full().child(tabs).child(hairline(kit))
}

/// 2-column hardware specification strip for the Device tab (above the power rows).
fn spec_strip(kit: &Kit, ro: &DeviceReadout) -> El {
    let (vid, pid) = openmouse_protocol::DeviceKey::parse(ro.key.as_str()).unwrap_or((0, 0));
    let conn = if ro.battery_pct.is_some() { "Wireless" } else { "Wired" };
    let ver = if ro.values_verified { "Verified" } else { "Write-only" };
    let items: [(&str, String); 5] = [
        ("Vendor / Product ID", format!("{vid:04x}:{pid:04x}")),
        ("Driver / Protocol", ro.driver.clone()),
        ("Connection", conn.to_string()),
        ("Verification", ver.to_string()),
        ("Firmware / Model", ro.name.clone()),
    ];
    let mut strip = col()
        .key("om/device/spec_strip")
        .w_full()
        .border_sides([1.0, 0.0, 1.0, 0.0], kit.c.border_weak);
    let chunks = items.chunks(2).len();
    for (ci, pair) in items.chunks(2).enumerate() {
        let mut r = row().w_full().h(48.0).items_center().gap(16.0).px(2.0);
        if ci + 1 < chunks {
            r = r.border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak);
        }
        for (label, value) in pair {
            r = r.child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(micro(kit, label))
                    .child(text(value.clone()).font(MONO_META).color(kit.c.text_base)),
            );
        }
        strip = strip.child(r);
    }
    strip
}

/// Centered empty state (no devices): mouse glyph, title, helper, one Rescan button.
pub fn empty_state(kit: &Kit) -> El {
    let glyph = col()
        .key("om/empty/glyph")
        .size(46.0, 70.0)
        .radius(23.0)
        .border(1.5, kit.c.text_faint)
        .items_center()
        .child(el().mt(10.0).size(3.0, 12.0).radius(1.5).fill(kit.c.text_faint));
    col()
        .key("om/empty")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(10.0)
        .child(glyph)
        .child(
            text("No supported devices detected")
                .font(rune::TextStyle::new(16.0, 600.0).lh(20.0))
                .color(kit.c.text_base),
        )
        .child(
            text("Plug in a mouse or check udev permissions")
                .font(META)
                .color(kit.c.text_muted)
                .wrap()
                .w(300.0),
        )
        .child(
            Button::new("Rescan Devices")
                .on_press(|st: &mut AppState| {
                    st.send(EngineCmd::Rescan);
                })
                .build(kit)
                .key("om/empty/rescan"),
        )
}

pub fn profile_human_label(id: &str) -> String {
    match id {
        "dpi" => "DPI".into(),
        "dpi_y" => "DPI Y".into(),
        "polling" | "polling_rate" => "Polling".into(),
        "lod" => "LOD".into(),
        "surface" => "Surface".into(),
        "led" => "LED".into(),
        other => crate::state::staged_control_label(other),
    }
}

/// Serialize one profile to TOML for export (`[profile]` + `[overrides]`).
pub fn profile_export_toml(game: &str, device_key: &str, profile: &GameProfile) -> String {
    let mut out = format!("# OpenMouse profile: {game}\n# device: {device_key}\n\n[profile]\nauto_apply = {}\n\n[overrides]\n", profile.auto_apply);
    for (k, v) in &profile.values {
        match v {
            Value::Null => {}
            Value::String(s) => out.push_str(&format!("{k} = {}\n", serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()))),
            Value::Bool(b) => out.push_str(&format!("{k} = {b}\n")),
            Value::Number(n) => out.push_str(&format!("{k} = {n}\n")),
            other => out.push_str(&format!("{k} = {}\n", serde_json::to_string(&other.to_string()).unwrap_or_else(|_| "\"\"".into()))),
        }
    }
    out
}

/// Persist the inspector executable-path edit into the profile via the engine.
pub fn save_profile_executable(st: &mut crate::state::AppState, game: &str, device_key: &str, edit_key: &str) {
    let text = st.text_edits.get(edit_key).map(|e| e.text.trim().to_string()).unwrap_or_default();
    let Some(cur) = st.profiles.get(game, device_key).cloned() else { return };
    let mut next = cur.clone();
    if text.is_empty() {
        next.values.remove("executable");
    } else {
        next.values.insert("executable".into(), serde_json::json!(text));
    }
    st.send(openmouse_core::engine::EngineCmd::SetProfile {
        game: game.to_string(),
        device_key: device_key.to_string(),
        profile: next,
    });
}

/// Inspector executable-path input row (S-Class §2.3): seeded draft, saves on change/blur.
pub fn executable_input_row(
    s: &crate::state::AppState,
    kit: &rune_kit::Kit,
    game: &str,
    device_key: &str,
    edit_key: &str,
) -> El {
    let blank = rune::TextEdit::new("");
    let edit = s.text_edits.get(edit_key).unwrap_or(&blank);
    let g1 = game.to_string();
    let d1 = device_key.to_string();
    let k1 = edit_key.to_string();
    let g2 = game.to_string();
    let d2 = device_key.to_string();
    let k2 = edit_key.to_string();
    let k3 = edit_key.to_string();
    let input = rune_kit::TextInput::new(edit)
        .label("Executable")
        .placeholder("Not recorded \u{2014} e.g. /usr/bin/valorant")
        .width(Some(280.0))
        .on_edit(move |st: &mut crate::state::AppState| {
            st.text_edits.entry(k1.clone()).or_insert_with(|| rune::TextEdit::new(""))
        })
        .on_change(move |st: &mut crate::state::AppState, _tx: &mut rune::Tx| {
            save_profile_executable(st, &g1, &d1, &k2);
        })
        .on_blur(move |st: &mut crate::state::AppState, _tx: &mut rune::Tx| {
            save_profile_executable(st, &g2, &d2, &k3);
        })
        .build(kit)
        .key("om/profiles/executable_input");
    row()
        .key("om/profiles/executable")
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(text("Executable").font(rune::TextStyle::new(13.0, 400.0).lh(16.0)).color(kit.c.text_base).grow(1.0))
        .child(input)
}

/// Write one profile's TOML export to disk and toast the outcome (inspector button + row right-click).
pub fn export_profile_toml_file(st: &mut crate::state::AppState, game: &str, device_key: &str, profile: &GameProfile) {
    let toml = profile_export_toml(game, device_key, profile);
    let dir = openmouse_core::settings::config_base_dir().join("openmouse/profiles-export");
    let file = format!("{}.toml", device_list_key(game));
    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(&file), toml)) {
        Ok(()) => st.toasts.push(format!("Exported {game} profile to {}/profiles-export/{file}", std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| "~/.config".into()))),
        Err(e) => st.toasts.push(format!("Export failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::profile_export_toml;
    use openmouse_core::GameProfile;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn export_toml_serializes_overrides() {
        let p = GameProfile { values: BTreeMap::from([("dpi".into(), json!(1600)), ("polling_rate".into(), json!(1000))]), auto_apply: true };
        let out = profile_export_toml("VALORANT", "046d:c547", &p);
        assert!(out.contains("[profile]"), "{out}");
        assert!(out.contains("auto_apply = true"), "{out}");
        assert!(out.contains("dpi = 1600"), "{out}");
        assert!(out.contains("polling_rate = 1000"), "{out}");
    }
}
