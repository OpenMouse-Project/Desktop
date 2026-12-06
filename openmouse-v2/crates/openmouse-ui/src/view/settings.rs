use crate::state::AppState;
use crate::theme::{META, MONO_META, TITLE};
use crate::view::micro;
use openmouse_core::AppSettings;
use rune::{El, col, el, row, text};
use rune_kit::{Button, Kit, ScrollBar, Slider, Switch};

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
                .on_toggle(move |s: &mut AppState| s.mutate_settings(apply))
                .build(kit),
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

pub fn view(s: &AppState, kit: &Kit) -> El {
    let st = s.settings.clone();
    let theme_status = match &s.omarchy_theme {
        Some(seed) if st.sync_omarchy_theme => format!("Omarchy: {} \u{00B7} live", seed.theme_name),
        _ => "Not detected \u{2014} using fallback".to_string(),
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

    let list = col()
        .key("om/settings/list")
        .w_full()
        .max_w(680.0)
        .self_center()
        .pb(16.0)
        .child(micro(kit, "Appearance & Omarchy"))
        .child(switch_row(kit, "om/settings/sync_omarchy", "Sync with Omarchy theme", Some(theme_status), st.sync_omarchy_theme, |x| x.sync_omarchy_theme = !x.sync_omarchy_theme))
        .child(switch_row(kit, "om/settings/compact_density", "Compact density", None, st.compact_density, |x| x.compact_density = !x.compact_density))
        .child(switch_row(kit, "om/settings/reduce_motion", "Reduce motion", Some("Calm theme transitions".to_string()), st.reduce_motion, |x| x.reduce_motion = !x.reduce_motion))
        .child(slider_row(kit, "opacity", "Opacity", st.opacity as f32, 40.0, 100.0, |x, v| x.opacity = (v.round() as i32).clamp(40, 100) as u8))
        .child(slider_row(kit, "blur", "Blur", st.blur as f32, 0.0, 80.0, |x, v| x.blur = (v.round() as i32).clamp(0, 80) as u8))
        .child(col().pt(18.0).child(micro(kit, "Hardware")))
        .child(slider_row(kit, "low_battery", "Low-battery threshold", st.low_battery_threshold as f32, 5.0, 50.0, |x, v| x.low_battery_threshold = (v.round() as i32).clamp(5, 50) as u8))
        .child(switch_row(kit, "om/settings/battery_saver", "Battery-adaptive polling", None, st.battery_saver_polling, |x| x.battery_saver_polling = !x.battery_saver_polling))
        .child(slider_row(kit, "battery_saver_threshold", "Battery saver below (%)", st.battery_saver_threshold as f32, 10.0, 50.0, |x, v| x.battery_saver_threshold = (v.round() as i32).clamp(10, 50) as u8))
        .child(col().pt(18.0).child(micro(kit, "System")))
        .child(switch_row(kit, "settings/autostart", "Launch at login", None, st.autostart, |x| x.autostart = !x.autostart))
        .child(switch_row(kit, "om/settings/conflict_alerts", "Conflict app alerts", None, st.always_alert_conflicts, |x| x.always_alert_conflicts = !x.always_alert_conflicts))
        .child(switch_row(kit, "om/settings/apply_instantly", "Apply changes instantly", None, st.apply_instantly, |x| x.apply_instantly = !x.apply_instantly))
        .child(switch_row(kit, "om/settings/focus_switching", "Focus-aware profile switching", None, st.focus_switching, |x| x.focus_switching = !x.focus_switching))
        .child(col().pt(18.0).child(micro(kit, "Updates & Diagnostics")))
        .child(value_row(kit, "om/settings/version", "Version", format!("OpenMouse {}", env!("CARGO_PKG_VERSION"))))
        .child(
            row()
                .key("om/settings/update_row")
                .w_full()
                .gap(8.0)
                .py(10.0)
                .child(check_updates)
                .child(open_logs),
        )
        .child(value_row(kit, "om/settings/session", "Marketplace session", st.marketplace_session.clone().unwrap_or_else(|| "none".to_string())));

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