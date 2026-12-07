use crate::state::AppState;
use crate::theme::{META, MONO_META, TITLE};
use crate::view::{micro, surface_card};
use openmouse_core::AppSettings;
use rune::{El, col, el, row, text};
use rune_kit::{Button, Kit, ScrollBar, SegmentedControl, Slider, Switch};

fn slider_row(
    kit: &Kit,
    key: &str,
    label: &str,
    value: f32,
    min: f32,
    max: f32,
    apply: fn(&mut AppSettings, f32),
) -> El {
    let slider = Slider::new(format!("om/settings/{key}"), value)
        .label(label.to_string())
        .hide_label()
        .range(min..=max)
        .step(1.0)
        .width(260.0)
        .on_change(move |s: &mut AppState, v: f32, finished: bool| {
            if finished {
                s.mutate_settings(|st| apply(st, v));
            }
        })
        .build(kit);
    row()
        .key(format!("om/settings/{key}/row"))
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            text(label.to_string())
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base)
                .w(180.0),
        )
        .child(el().grow(1.0))
        .child(slider)
        .child(text(format!("{value:.0}")).font(MONO_META).color(kit.c.text_base).w(44.0))
}

fn switch_row(
    kit: &Kit,
    key: &str,
    label: &str,
    desc: Option<String>,
    checked: bool,
    disabled: bool,
    apply: fn(&mut AppSettings),
) -> El {
    let mut left = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(label.to_string())
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base),
        );
    if let Some(d) = desc {
        left = left.child(text(d).font(META).color(kit.c.text_muted));
    }
    row()
        .key(key.to_string())
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(left)
        .child(
            Switch::new(checked)
                .disabled(disabled)
                .label(label.to_string())
                .hide_label()
                .on_toggle(move |s: &mut AppState| s.mutate_settings(apply))
                .build(kit)
                .key(format!("{key}/switch")),
        )
}

fn value_row(kit: &Kit, key: &str, label: &str, value: String) -> El {
    row()
        .key(key.to_string())
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            text(label.to_string())
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base),
        )
        .child(el().grow(1.0))
        .child(text(value).font(MONO_META).color(kit.c.text_muted))
}

/// One settings group as a surface card: `bg.surface` fill, 1px hairline, 8pt radius.
fn section_card(kit: &Kit, key: &str, title: &str, rows: Vec<El>) -> El {
    let mut inner = col()
        .key(format!("om/settings/{key}_inner"))
        .w_full()
        .child(col().pb(8.0).child(micro(kit, title)));
    for r in rows {
        inner = inner.child(r);
    }
    surface_card(kit).key(format!("om/settings/{key}")).child(inner)
}

fn theme_source_row(s: &AppState, kit: &Kit) -> El {
    // Never zero selections: Omarchy-sync configured but undetected highlights the
    // fallback actually rendering (`kit.dark`), not an empty control.
    let selected = Some(if s.settings.sync_omarchy_theme && s.omarchy_theme.is_some() {
        0
    } else if let Some(dark) = s.settings.theme_force_dark {
        if dark { 1 } else { 2 }
    } else if kit.dark {
        1
    } else {
        2
    });
    let control = SegmentedControl::new(&["Omarchy", "Dark", "Light"], selected)
        .fit()
        .on_pick(|st: &mut AppState, idx: usize, _tx: &mut rune::Tx| {
            st.mutate_settings(|x| match idx {
                0 => {
                    x.sync_omarchy_theme = true;
                    x.theme_force_dark = None;
                }
                1 => {
                    x.sync_omarchy_theme = false;
                    x.theme_force_dark = Some(true);
                }
                _ => {
                    x.sync_omarchy_theme = false;
                    x.theme_force_dark = Some(false);
                }
            });
        })
        .build(kit)
        .key("om/settings/theme_source")
        .label("Theme source");
    row()
        .key("om/settings/theme_source_row")
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            text("Theme source")
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base)
                .grow(1.0),
        )
        .child(control)
}

fn font_smoothing_row(s: &AppState, kit: &Kit) -> El {
    let selected = match s.settings.font_smoothing.as_str() {
        "windfoil-chromium" => Some(1),
        "windfoil-rgb" => Some(2),
        _ => Some(0),
    };
    let control = SegmentedControl::new(&["Windfoil", "WindfoilChromium", "WindfoilRgb"], selected)
        .fit()
        .on_pick(|st: &mut AppState, idx: usize, tx: &mut rune::Tx| {
            let (value, mode) = match idx {
                1 => ("windfoil-chromium", rune::FontSmoothing::WindfoilChromium),
                2 => ("windfoil-rgb", rune::FontSmoothing::WindfoilRgb),
                _ => ("windfoil", rune::FontSmoothing::Windfoil),
            };
            st.mutate_settings(|x| x.font_smoothing = value.to_string());
            tx.set_font_smoothing(mode);
        })
        .build(kit)
        .key("om/settings/font_smoothing")
        .label("Font smoothing");
    row()
        .key("om/settings/font_smoothing_row")
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            text("Font smoothing")
                .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                .color(kit.c.text_base)
                .grow(1.0),
        )
        .child(control)
}

/// Debug animation-clock slider (drives `Cx::time_scale` in the view; not persisted).
/// Debug builds only — production builds must not show debug controls (S-Class §1.1).
#[cfg(debug_assertions)]
fn anim_speed_row(s: &AppState, kit: &Kit) -> El {
    let pct = (s.anim_speed * 100.0).round();
    let slider = Slider::new("om/settings/anim_speed", pct)
        .label("Animation speed (debug)")
        .hide_label()
        .range(20.0..=100.0)
        .step(1.0)
        .width(260.0)
        .on_change(move |st: &mut AppState, v: f32, finished: bool| {
            if finished {
                st.anim_speed = (v / 100.0).clamp(0.2, 1.0);
            }
        })
        .build(kit);
    row()
        .key("om/settings/anim_speed_row")
        .h(48.0)
        .w_full()
        .items_center()
        .gap(16.0)
        .px(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], kit.c.border_weak)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Animation speed (debug)")
                        .font(rune::TextStyle::new(13.0, 400.0).lh(16.0))
                        .color(kit.c.text_base),
                )
        )
        .child(slider)
        .child(text(format!("{pct:.0}%")).font(MONO_META).color(kit.c.text_base).w(44.0))
}

fn daemon_status() -> String {
    match crate::state::lab_mode() {
        "LIVE" => "Daemon connected".into(),
        "EMBEDDED" => format!("Embedded worker (PID {})", std::process::id()),
        _ => "Mock (in-process)".into(),
    }
}

pub fn view(s: &AppState, kit: &Kit, layer: &mut Vec<El>) -> El {
    let st = s.settings.clone();
    // Undetected Omarchy: switch renders OFF + disabled (never a bright ON for a missing theme).
    let omarchy_detected = s.omarchy_theme.is_some();
    let theme_status = match &s.omarchy_theme {
        Some(seed) if st.sync_omarchy_theme => format!("Omarchy: {} \u{00B7} live", seed.theme_name),
        Some(seed) => format!("Omarchy: {}", seed.theme_name),
        None => "Not detected".to_string(),
    };

    let check_updates = Button::new("Check for Updates")
        .on_press(|st: &mut AppState| {
            st.toasts.push("Checking for updates\u{2026}".into());
            let current = env!("CARGO_PKG_VERSION").to_string();
            std::thread::spawn(move || {
                let agent = openmouse_platform::http::agent();
                let message = match openmouse_platform::updater::check_for_update(&agent, &current) {
                    Ok(Some(info)) => format!("Update available: v{} (you have v{current})", info.version),
                    Ok(None) => format!("You are up to date (v{current})."),
                    Err(e) => format!("Update check failed: {e}"),
                };
                if let Some(q) = crate::state::shared_event_queue() {
                    if let Ok(mut guard) = q.lock() {
                        guard.push_back(openmouse_core::EngineEvent::Toast(message));
                    }
                }
                crate::state::wake_from_anywhere();
            });
        })
        .build(kit)
        .key("om/settings/check_updates");
    let open_logs = Button::new("Open Logs Folder")
        .on_press(|st: &mut AppState| {
            let dir = std::env::var("OPENMOUSE_LOG_DIR").unwrap_or_else(|_| {
                format!("{}/.local/state/openmouse", std::env::var("HOME").unwrap_or_default())
            });
            st.toasts.push(format!("Logs: {dir}"));
        })
        .build(kit)
        .key("om/settings/open_logs");

    let controls_count = s
        .selected_readout()
        .map(|ro| format!("{} controls", ro.controls.len()))
        .unwrap_or_else(|| "\u{2014}".into());

    #[allow(unused_mut)]
    let mut appearance_rows = vec![
        theme_source_row(s, kit),
        switch_row(kit, "om/settings/sync_omarchy", "Sync with Omarchy theme", Some(theme_status), omarchy_detected && st.sync_omarchy_theme, !omarchy_detected, |x| x.sync_omarchy_theme = !x.sync_omarchy_theme),
        switch_row(kit, "om/settings/compact_density", "Compact density", None, st.compact_density, false, |x| x.compact_density = !x.compact_density),
        switch_row(kit, "om/settings/reduce_motion", "Reduce motion", None, st.reduce_motion, false, |x| x.reduce_motion = !x.reduce_motion),
        font_smoothing_row(s, kit),
        slider_row(kit, "opacity", "Opacity", st.opacity as f32, 40.0, 100.0, |x, v| x.opacity = (v.round() as i32).clamp(40, 100) as u8),
        slider_row(kit, "blur", "Blur", st.blur as f32, 0.0, 80.0, |x, v| x.blur = (v.round() as i32).clamp(0, 80) as u8),
    ];
    #[cfg(debug_assertions)]
    appearance_rows.insert(5, anim_speed_row(s, kit));
    let appearance = section_card(kit, "appearance", "Appearance", appearance_rows);
    let mut system_rows = vec![
        slider_row(kit, "low_battery", "Low-battery threshold", st.low_battery_threshold as f32, 5.0, 50.0, |x, v| x.low_battery_threshold = (v.round() as i32).clamp(5, 50) as u8),
        switch_row(kit, "om/settings/battery_saver", "Battery-adaptive polling", None, st.battery_saver_polling, false, |x| x.battery_saver_polling = !x.battery_saver_polling),
        slider_row(kit, "battery_saver_threshold", "Battery saver below (%)", st.battery_saver_threshold as f32, 10.0, 50.0, |x, v| x.battery_saver_threshold = (v.round() as i32).clamp(10, 50) as u8),
        switch_row(kit, "settings/autostart", "Launch at login", None, st.autostart, false, |x| x.autostart = !x.autostart),
        switch_row(kit, "om/settings/conflict_alerts", "Conflict app alerts", None, st.always_alert_conflicts, false, |x| x.always_alert_conflicts = !x.always_alert_conflicts),
        switch_row(kit, "om/settings/apply_instantly", "Apply changes instantly", None, st.apply_instantly, false, |x| x.apply_instantly = !x.apply_instantly),
        switch_row(kit, "om/settings/focus_switching", "Focus-aware profile switching", None, st.focus_switching, false, |x| x.focus_switching = !x.focus_switching),
    ];
    system_rows.extend(crate::view::settings_extras::locale_and_behaviour_rows(s, kit, layer));
    let system = section_card(kit, "system", "System & Behaviour", system_rows);
    let themes_card = crate::view::settings_extras::themes_grid_card(s, kit);
    let omk1_card = crate::view::settings_extras::profile_key_card(s, kit);
    let about = section_card(kit, "about", "About", vec![
        value_row(kit, "om/settings/version", "Version", format!("OpenMouse {}", env!("CARGO_PKG_VERSION"))),
        value_row(kit, "om/settings/daemon", "Daemon", daemon_status()),
        value_row(kit, "om/settings/controls", "Device controls", controls_count),
        row()
            .key("om/settings/update_row")
            .w_full()
            .gap(8.0)
            .py(10.0)
            .child(check_updates)
            .child(open_logs),
        value_row(kit, "om/settings/session", "Marketplace session", st.marketplace_session.clone().unwrap_or_else(|| "none".to_string())),
        crate::view::settings_extras::reset_preferences_row(kit),
    ]);

    let list = col()
        .key("om/settings/list")
        .w_full()
        .max_w(680.0)
        .self_center()
        .gap(12.0)
        .pb(16.0)
        .child(appearance)
        .child(themes_card)
        .child(system)
        .child(omk1_card)
        .child(crate::view::settings_updates::updates_card(s, kit))
        .child(about);

    col()
        .key("om/settings")
        .h_full()
        .min_h(0.0)
        .grow(1.0)
        .w_full()
        .gap(14.0)
        .child(text("Settings").font(TITLE).color(kit.c.text_base))
        .child(
            col()
                .child(list)
                .key("om/settings/scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(crate::view::device::scroll_spec())
                .scroll_bar(kit),
        )
}