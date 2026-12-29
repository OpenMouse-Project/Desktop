//! Shows the on-screen card when a mouse changes DPI with its own button.
//! Follows the game toast's switch: overlay off means nothing on the screen.

use super::*;

/// Returns whether the stage editor can follow a known active stage.
fn apply_button_dpi(
    r: &mut DeviceReadout,
    stage: Option<u32>,
    dpi: Option<u32>,
    dpi_y: Option<u32>,
    onboard: Option<&crate::hid::OnboardProfile>,
) -> bool {
    // A scalar notification cannot distinguish two stages with the same X.
    let stage = stage.or_else(|| {
        let x = f64::from(dpi?);
        let mut matches = r.tabs.controls().filter_map(|c| {
            let index = c.id.strip_prefix("perf.stage.x.")?;
            (c.current.as_f64()? == x).then_some(index)
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        first.parse().ok()
    });

    // A device read takes precedence. Use the stage cache only for missing
    // axes, and never replace an independent Y with a scalar X notification.
    let cached = |axis: &str| {
        let index = stage?;
        // Logitech keeps its table in the running profile, outside the generic stage editor.
        if let Some(profile) = onboard {
            return profile.dpi_stages.get(index as usize)?[axis].as_f64().filter(|v| *v > 0.);
        }
        let id = format!("perf.stage.{axis}.{index}");
        r.tabs.controls().find(|c| c.id == id)?.current.as_f64()
    };
    r.dpi = dpi.map(f64::from).or_else(|| cached("x"));
    r.dpi_y = if !r.separate_axes {
        r.dpi
    } else if dpi.is_some() && (onboard.is_some() || r.mode.as_deref() == Some("Onboard")) {
        // The running profile can change outside the app. Only a live pair is safe.
        dpi_y.map(f64::from)
    } else {
        dpi_y.map(f64::from).or_else(|| cached("y")).or(r.dpi_y)
    };

    let Some(active) = r.tabs.controls_mut().find(|c| c.id == "perf.dpiStage") else { return false };
    // Null is the panel's unknown state. Keep any manual selection in that case.
    active.current = serde_json::json!(stage);
    stage.is_some()
}

impl AppView {
    pub(super) fn watch_dpi_changes(&mut self, cx: &mut Context<Self>) {
        let service = self.hid_service();
        cx.spawn(async move |view, cx| loop {
            let Ok(Ok(change)) = service.next_dpi_change().await else {
                // The runtime stopped or the call failed; do not spin on it.
                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                continue;
            };
            let shown = view.update(cx, |v: &mut Self, cx| {
                let Some((index, tile)) = v.devices.tiles.iter_mut().enumerate().find(|(_, t)| t.key == change.key) else {
                    return;
                };
                let TileStatus::Connected(r) = &mut tile.status else { return };
                let onboard = v.devices.onboard.as_ref()
                    .filter(|_| v.devices.onboard_key.as_ref() == Some(&change.key) && r.mode.as_deref() == Some("Onboard"))
                    .and_then(|list| list.profiles.iter().find(|p| p.is_current && p.crc_valid));
                if apply_button_dpi(r, change.stage, change.dpi, change.dpi_y, onboard) && index == v.devices.selected {
                    v.devices.stage_picked = None;
                }
                let name = tile.name.clone();
                v.refresh_presence(cx);
                cx.notify();
                if !v.settings.overlay_enabled {
                    return;
                }
                let corner = v.settings.overlay_corner;
                v.overlay = crate::overlay::show_dpi(cx, v.overlay.take(), Some(name), change.dpi, change.stage, corner);
            });
            if shown.is_err() {
                return;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_button_dpi, DeviceReadout};
    use serde_json::json;

    fn mouse(separate: bool) -> DeviceReadout {
        let tabs = serde_json::from_value(json!({
            "performance": [{"title": "Stages", "controls": [
                {"id": "perf.dpiStage", "kind": "choice", "label": "Active", "current": 0},
                {"id": "perf.stage.x.0", "kind": "number", "label": "X", "current": 800},
                {"id": "perf.stage.x.1", "kind": "number", "label": "X", "current": 1600},
                {"id": "perf.stage.y.1", "kind": "number", "label": "Y", "current": 1700},
                {"id": "perf.stage.x.2", "kind": "number", "label": "X", "current": 800}
            ]}]
        })).unwrap();
        DeviceReadout::from_status(&json!({"dpi": 800, "dpiY": 900, "supportsSeparateDpiAxes": separate}), None, tabs)
    }

    #[test]
    fn stage_only_uses_cached_axes_and_live_x_wins() {
        let mut r = mouse(true);
        assert!(apply_button_dpi(&mut r, Some(1), None, None, None));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), Some(1700.)));
        assert!(apply_button_dpi(&mut r, Some(1), Some(1650), None, None));
        assert_eq!((r.dpi, r.dpi_y), (Some(1650.), Some(1700.)));
    }

    #[test]
    fn duplicate_x_does_not_guess_a_stage_or_overwrite_y() {
        let mut r = mouse(true);
        assert!(!apply_button_dpi(&mut r, None, Some(800), None, None));
        assert!(r.tabs.performance[0].controls[0].current.is_null());
        assert_eq!(r.dpi_y, Some(900.));
        assert!(apply_button_dpi(&mut r, Some(2), Some(800), None, None));
        assert_eq!(r.tabs.performance[0].controls[0].current, json!(2));
        assert_eq!(r.dpi_y, Some(900.));
    }

    #[test]
    fn unique_x_identifies_stage_and_linked_axes_follow_x() {
        let mut r = mouse(false);
        assert!(apply_button_dpi(&mut r, None, Some(1600), None, None));
        assert_eq!(r.tabs.performance[0].controls[0].current, json!(1));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), Some(1600.)));
    }

    #[test]
    fn logitech_stage_uses_running_profile_without_editor_controls() {
        let mut r = mouse(true);
        r.tabs.performance.clear();
        let profile = serde_json::from_value(json!({
            "sector": 1, "enabled": true, "isCurrent": true,
            "dpiStages": [{"x": 400, "y": 450}, {"x": 1000, "y": 1200}]
        })).unwrap();
        apply_button_dpi(&mut r, Some(1), None, None, Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1200.)));
        apply_button_dpi(&mut r, Some(1), Some(1000), Some(1200), Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1200.)));
        // An external profile switch can change Y even when X stays the same.
        apply_button_dpi(&mut r, Some(1), Some(1000), Some(1400), Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1000.), Some(1400.)));
        apply_button_dpi(&mut r, Some(1), Some(1600), None, Some(&profile));
        assert_eq!((r.dpi, r.dpi_y), (Some(1600.), None));
    }
}
