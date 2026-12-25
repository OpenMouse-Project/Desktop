//! Shows the on-screen card when a mouse changes DPI with its own button.
//! Follows the game toast's switch: overlay off means nothing on the screen.

use super::*;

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
                let selected_matches = v.devices.tiles.get(v.devices.selected).is_some_and(|t| t.key == change.key);
                let mut updated = false;
                if let Some(Tile { status: TileStatus::Connected(r), .. }) =
                    v.devices.tiles.iter_mut().find(|t| t.key == change.key)
                {
                    if let Some(dpi) = change.dpi {
                        r.dpi = Some(dpi as f64);
                        r.dpi_y = Some(dpi as f64);
                    }
                    // The stages panel marks "Active" from perf.dpiStage; Razer names only
                    // the DPI, so find the stage holding it.
                    let controls: Vec<_> = r.tabs.performance.iter_mut().flat_map(|s| s.controls.iter_mut()).collect();
                    let stage = change.stage.map(|s| s as usize).or_else(|| {
                        let dpi = change.dpi?;
                        controls.iter().filter_map(|c| c.id.strip_prefix("perf.stage.x.").map(|i| (i, c)))
                            .find(|(_, c)| c.current.as_f64() == Some(dpi as f64))
                            .and_then(|(i, _)| i.parse().ok())
                    });
                    if let (Some(stage), Some(active)) = (stage, controls.into_iter().find(|c| c.id == "perf.dpiStage")) {
                        active.current = serde_json::json!(stage);
                        if selected_matches {
                            v.devices.stage_picked = None;
                        }
                    }
                    updated = true;
                }
                if updated {
                    v.refresh_presence(cx);
                    cx.notify();
                }
                if !v.settings.overlay_enabled {
                    return;
                }
                let name = v.devices.tiles.iter().find(|t| t.key == change.key).map(|t| t.name.clone());
                let corner = v.settings.overlay_corner;
                v.overlay = crate::overlay::show_dpi(cx, v.overlay.take(), name, change.dpi, change.stage, corner);
            });
            if shown.is_err() {
                return;
            }
        })
        .detach();
    }
}
