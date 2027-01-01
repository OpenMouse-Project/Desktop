//! Per-game profiles: applying them as games start and stop, and their 1:1
//! device settings editor (reusing `render_device_body` directly with the
//! profile's saved overrides overlaid on top of the connected device).

use super::*;
use crate::macro_runner::triggers;
use crate::profiles::{HOME_MODE, STORED_DPI, STORED_RATE};
use std::collections::{BTreeMap, BTreeSet};

/// Reflects the values a profile apply confirmed (`applied`, from JS — see
/// `applyProfile` in `js/entry.ts`) onto a tile's tab controls, so the next
/// snapshot/restore reads what the device holds without a re-read.
fn patch_applied_controls(view: &mut AppView, key: &str, applied: &serde_json::Value) {
    let mut patches: std::collections::BTreeMap<String, serde_json::Value> = applied
        .get("controls")
        .and_then(|c| c.as_object())
        .map(|c| c.iter().map(|(id, value)| (id.clone(), value.clone())).collect())
        .unwrap_or_default();
    let Some(tile) = view.devices.tiles.iter_mut().find(|t| t.key == key) else { return };
    let TileStatus::Connected(r) = &mut tile.status else { return };
    // A dpi write changes the ACTIVE stage's value (setDpi semantics), which
    // is what its stage control shows; keep it in step or a later
    // snapshot/restore would offer the pre-apply value as current. Only as
    // a fallback: a confirmed perf.stage.x value for that stage was written
    // after the dpi write and must not be overwritten by it.
    if let Some(dpi) = applied.get("dpi").and_then(|d| d.as_f64()) {
        if let Some(active) = r.tabs.controls().find(|c| c.id == "perf.dpiStage").and_then(|c| c.current.as_u64()) {
            let stage_id = format!("perf.stage.x.{active}");
            if !patches.contains_key(&stage_id) {
                patches.insert(stage_id, serde_json::json!(dpi));
            }
        }
    }
    if patches.is_empty() {
        return;
    }
    // The readout's headline DPI is the final active stage's value: a stage
    // switch, an active-stage edit, or a dpi write can each change it, and
    // patch_readout only saw the dpi field. Snapshots read r.dpi, so
    // refresh it from the confirmed stage table (patched values first,
    // then the tile's existing stage rows).
    let final_active = patches
        .get("perf.dpiStage")
        .and_then(|v| v.as_u64())
        .or_else(|| r.tabs.controls().find(|c| c.id == "perf.dpiStage").and_then(|c| c.current.as_u64()));
    if let Some(active) = final_active {
        let stage_id = format!("perf.stage.x.{active}");
        let value = patches
            .get(&stage_id)
            .and_then(|v| v.as_f64())
            .or_else(|| r.tabs.controls().find(|c| c.id == stage_id).and_then(|c| c.current.as_f64()));
        if let Some(value) = value {
            r.dpi = Some(value);
        }
    }
    for section in [
        &mut r.tabs.performance,
        &mut r.tabs.buttons,
        &mut r.tabs.advanced,
        &mut r.tabs.receiver,
        &mut r.tabs.keyboard_lighting,
    ] {
        for s in section.iter_mut() {
            for c in s.controls.iter_mut() {
                if let Some(value) = patches.get(&c.id) {
                    c.current = value.clone();
                }
            }
        }
    }
    // Sliders cache their position (and slider_live) at creation and prefer
    // it over c.current, so drop this device's cached sliders to rebuild
    // them from the confirmed values, as show_read_back does.
    view.reset_sliders(key);
}

fn snapshot_lighting(spec: &crate::hid::LightingSpec) -> Option<serde_json::Value> {
    let mut obj = serde_json::Map::new();
    obj.insert("mode".into(), serde_json::json!(spec.mode.as_ref()?));
    if let Some(c) = &spec.color {
        obj.insert("color".into(), serde_json::json!(c));
    }
    if let Some(c2) = &spec.color2 {
        obj.insert("color2".into(), serde_json::json!(c2));
    }
    if let Some(s) = spec.speed {
        obj.insert("speed".into(), serde_json::json!(s));
    }
    if let Some(b) = spec.brightness {
        obj.insert("brightness".into(), serde_json::json!(b));
    }
    Some(serde_json::Value::Object(obj))
}

/// Returns a clone of `tile` with `profile`'s saved overrides overlaid onto its
/// readout so `render_device_body` displays the profile's exact settings 1:1.
fn tile_with_profile(tile: &Tile, profile: &crate::profiles::GameProfile) -> Tile {
    let mut copy = tile.clone();
    let TileStatus::Connected(r) = &mut copy.status else {
        return copy;
    };
    if let Some(dpi) = profile.dpi {
        r.dpi = Some(dpi);
        r.dpi_y = r.dpi_y.map(|_| dpi);
    }
    if let Some(dpi_y) = profile.dpi_y {
        r.dpi_y = Some(dpi_y);
    }
    if let Some(hz) = profile.polling {
        r.polling_hz = Some(hz as f64);
    }
    if let Some(lod) = &profile.lod {
        r.lod = Some(lod.clone());
    }
    if let Some(surface) = &profile.surface {
        r.surface = Some(surface.clone());
    }
    for control in r.tabs.controls_mut() {
        if let Some(val) = profile.controls.get(&control.id) {
            control.current = val.clone();
        }
    }
    if let (Some(spec), Some(obj)) = (&mut r.tabs.lighting, profile.lighting.as_ref().and_then(|v| v.as_object())) {
        spec.brightness = obj.get("brightness").and_then(|v| v.as_f64()).or_else(|| spec.kept_brightness());
        if let Some(m) = obj.get("mode").and_then(|v| v.as_str()) {
            spec.mode = Some(m.to_string());
        }
        if let Some(c) = obj.get("color").and_then(|v| v.as_str()) {
            spec.color = Some(c.to_string());
        }
        if let Some(c2) = obj.get("color2").and_then(|v| v.as_str()) {
            spec.color2 = Some(c2.to_string());
        }
        if let Some(s) = obj.get("speed").and_then(|v| v.as_f64()) {
            spec.speed = Some(s);
        }
    }
    if let Some(mag) = &mut r.tabs.magnetic {
        let apply_mag = |buttons: &mut [crate::hid::MagneticButton], field: &str, target: &str, val: &serde_json::Value| {
            let indices: Vec<usize> = match target {
                "both" => (0..buttons.len()).collect(),
                other => other.parse::<usize>().ok().filter(|&i| i < buttons.len()).into_iter().collect(),
            };
            for i in indices {
                let b = &mut buttons[i];
                match field {
                    "switch" => b.switch_type = val.as_str().map(str::to_string),
                    "trigger" => b.trigger_point = val.as_i64(),
                    "release" => b.release_point = val.as_i64(),
                    "rtOn" => {
                        if let Some(on) = val.as_bool() {
                            b.rapid_trigger_enabled = on;
                        }
                    }
                    "rt" => b.rapid_trigger = val.as_i64(),
                    _ => {}
                }
            }
        };
        // Apply `both` overrides first so per-button (`0`/`1`) overrides win on top.
        for pass_both in [true, false] {
            for (id, val) in &profile.controls {
                let Some(rest) = id.strip_prefix("mag.") else { continue };
                let Some((field, target)) = rest.split_once('.') else { continue };
                if (target == "both") == pass_both {
                    apply_mag(&mut mag.buttons, field, target, val);
                }
            }
        }
    }
    copy
}

pub(super) struct ProfileOverride {
    pub(super) game_id: String,
    pub(super) game_name: String,
    /// The device the profile was applied to (and will be restored on).
    pub(super) device: String,
    /// Whether this applied override actually wrote Windows' global pointer speed.
    pub(super) pointer_speed: bool,
    /// Pointer speed whose write was deferred because another device owned the
    /// OS-global setting when this override landed; promoted once no sibling
    /// holds ownership.
    pub(super) pending_pointer_speed: Option<u8>,
    pub(super) buttons_only: bool,
    again: bool,
    left_out: bool,
}

const FOCUS_SETTLE: Duration = Duration::from_millis(400);
const ENTER_SETTLE: Duration = Duration::from_millis(150);
const LEAVE_SETTLE: Duration = Duration::from_millis(1500);
const ART_RETRY_COOLDOWN: Duration = Duration::from_secs(60);
const ART_MANUAL_RETRY_COOLDOWN: Duration = Duration::from_secs(15);
const ART_MAX_AUTO_ATTEMPTS: u32 = 3;

struct ArtAttempt {
    last_attempt: std::time::Instant,
    attempts: u32,
    in_flight: bool,
    token: u64,
}

/// Bounded retry state for discovered game artwork downloads so covers that
/// fail offline or appear later in launcher metadata are retried after a
/// cooldown without repeatedly fetching permanently missing covers.
#[derive(Default)]
pub(super) struct ArtRetryTracker {
    entries: std::collections::HashMap<(String, String), ArtAttempt>,
    next_token: u64,
}

impl ArtRetryTracker {
    pub(super) fn select_due(
        &mut self,
        games: &[Game],
        manual: bool,
        now: std::time::Instant,
        is_cached: impl Fn(&Game) -> bool,
    ) -> (u64, Vec<Game>) {
        let active_keys: std::collections::HashSet<(String, String)> = games
            .iter()
            .filter(|g| g.discovered && g.installed)
            .filter_map(|g| g.art_url().map(|url| (g.id.clone(), url)))
            .collect();
        self.entries.retain(|k, _| active_keys.contains(k));

        self.next_token = self.next_token.wrapping_add(1);
        let token = self.next_token;
        let mut due = Vec::new();
        for game in games.iter().filter(|g| g.discovered && g.installed) {
            let Some(url) = game.art_url() else { continue };
            let key = (game.id.clone(), url);
            if is_cached(game) {
                self.entries.remove(&key);
                continue;
            }
            let eligible = match self.entries.get(&key) {
                None => true,
                Some(state) if state.in_flight => false,
                Some(state) if manual => {
                    now.saturating_duration_since(state.last_attempt) >= ART_MANUAL_RETRY_COOLDOWN
                }
                Some(state) => {
                    state.attempts < ART_MAX_AUTO_ATTEMPTS
                        && now.saturating_duration_since(state.last_attempt) >= ART_RETRY_COOLDOWN
                }
            };
            if eligible {
                let entry = self.entries.entry(key).or_insert(ArtAttempt {
                    last_attempt: now,
                    attempts: 0,
                    in_flight: false,
                    token,
                });
                entry.last_attempt = now;
                entry.attempts = entry.attempts.saturating_add(1);
                entry.in_flight = true;
                entry.token = token;
                due.push(game.clone());
            }
        }
        (token, due)
    }

    pub(super) fn finish_batch(
        &mut self,
        token: u64,
        batch: &[Game],
        now: std::time::Instant,
        is_cached: impl Fn(&Game) -> bool,
    ) {
        for game in batch {
            let Some(url) = game.art_url() else { continue };
            let key = (game.id.clone(), url);
            if is_cached(game) {
                self.entries.remove(&key);
            } else if let Some(state) = self.entries.get_mut(&key) {
                if state.token == token {
                    state.in_flight = false;
                    state.last_attempt = now;
                }
            }
        }
    }
}

impl AppView {
    pub(super) fn leave_missing_tab(&mut self) {
        let tab = self.devices.tab;
        if let Some(tile) = self.devices.tiles.get(self.devices.selected) {
            if matches!(tile.status, TileStatus::Connected(_)) {
                let allowed = tile.tabs(true);
                if !allowed.contains(&tab) {
                    self.devices.tab = allowed.first().copied().unwrap_or(DeviceTab::Performance);
                    return;
                }
            }
        }
        if matches!(tab, DeviceTab::Overview | DeviceTab::Profiles) {
            self.devices.tab = DeviceTab::Performance;
        }
    }

    pub(super) fn follow_profile_target(&mut self) {
        let Some(target) = self.profile_target() else { return };
        self.devices.selected = target;
        self.profile_receiver &= self.profile_cable(target).is_some();
        let tiles = &self.devices.tiles;
        for tile in tiles {
            if let Some(unit) = super::mouse_twins::unit_id(tile) {
                self.profile_units.insert(tile.key.clone(), unit.clone());
            }
        }
        let tile = &tiles[target];
        if !matches!(tile.status, TileStatus::Connected(_)) {
            return;
        }
        if self.profile_device.is_none() && !tile.keyboard {
            self.profile_device = Some(tile.key.clone());
        }
        if self.profile_device.as_deref() == Some(tile.key.as_str()) {
            let wireless = (0..tiles.len()).find(|&i| self.profile_cable(i) == Some(target));
            let unplugged = |(wired, wireless): &(String, String)| *wired == tile.key && !tiles.iter().any(|t| t.key == *wireless);
            if wireless.is_some() || !self.profile_twin.as_ref().is_some_and(unplugged) {
                self.profile_twin = wireless.map(|i| (tile.key.clone(), tiles[i].key.clone()));
            }
        }
    }

    pub(super) fn idle_profile_mouse(&self) -> Option<String> {
        let (_, device) = self.editing_profile()?;
        let tile = self.devices.tiles.iter().find(|t| t.key == device)?;
        matches!(tile.status, TileStatus::Idle).then_some(device)
    }

    pub(super) fn edited_profile(&self) -> Option<crate::profiles::GameProfile> {
        let (game, device) = self.editing_profile()?;
        self.profile_for(&game, &device)
    }

    /// Returns `(game_id, device_key)` when the Games profile editor is active,
    /// so device controls route edits into the profile instead of hardware.
    pub(super) fn editing_profile(&self) -> Option<(String, String)> {
        if self.page != Page::Games {
            return None;
        }
        let game_id = self.profile_editor.clone()?;
        let device = self.devices.tiles.get(self.profile_target()?)?.key.clone();
        Some((game_id, device))
    }

    /// Seeds a `LightEdit` from a game profile's saved lighting override (or the
    /// device's current lighting).
    pub(super) fn profile_light_edit(
        &self,
        game_id: &str,
        device: &str,
        spec: &crate::hid::LightingSpec,
    ) -> LightEdit {
        let obj = self
            .profile_for(game_id, device)
            .and_then(|p| p.lighting)
            .and_then(|v| v.as_object().cloned());
        LightEdit {
            mode: obj
                .as_ref()
                .and_then(|o| o.get("mode"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| spec.mode.clone()),
            color: obj
                .as_ref()
                .and_then(|o| o.get("color"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| spec.color.clone()),
            color2: obj
                .as_ref()
                .and_then(|o| o.get("color2"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| spec.color2.clone()),
            speed: obj
                .as_ref()
                .and_then(|o| o.get("speed"))
                .and_then(|v| v.as_f64())
                .or(spec.speed),
            brightness: obj
                .as_ref()
                .and_then(|o| o.get("brightness"))
                .and_then(|v| v.as_f64())
                .or(spec.kept_brightness()),
        }
    }

    pub(crate) fn apply_game_updates(
        &mut self,
        updates: &[crate::game_watcher::GameUpdate],
        cx: &mut Context<Self>,
    ) {
        // Edges, found by comparing with what was known before this batch.
        let mut started = Vec::new();
        let mut closed = Vec::new();
        for update in updates {
            let Some(running) = update.running else { continue };
            let was = self.games.iter().find(|g| g.id == update.id).map(|g| g.running);
            match (was, running) {
                (Some(false), true) => started.push(update.id.clone()),
                (Some(true), false) => closed.push(update.id.clone()),
                _ => {}
            }
        }
        if crate::game_watcher::apply_updates(&mut self.games, updates) {
            if crate::game_watcher::clear_stopped_uninstalled_dirs(&mut self.games) {
                if let Some(watcher) = &self._game_watcher {
                    watcher.sync_catalog(self.games.clone());
                }
            }
            cx.notify();
            self.refresh_presence(cx);
        }
        for id in closed {
            self.on_game_closed(&id, cx);
        }
        for id in started {
            self.on_game_started(&id, cx);
        }
    }

    pub(crate) fn apply_install_scan(
        &mut self,
        scan: crate::game_watcher::InstallScan,
        manual: bool,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !crate::game_watcher::accept_install_scan(&mut self.last_install_scan_seq, scan.seq) {
            if manual {
                let (token, to_fetch) = self.art_retries.select_due(
                    &self.games,
                    true,
                    std::time::Instant::now(),
                    |g| crate::games::card_art_path(g).is_some(),
                );
                if !to_fetch.is_empty() {
                    self.prefetch_discovered_art(token, to_fetch, cx);
                }
            }
            return None;
        }
        let outcome = crate::game_watcher::reconcile_install_scan(&mut self.games, scan, |id| {
            self.profiles.has_any(id) || self.profile_editor.as_deref() == Some(id)
        });
        if outcome.matcher_dirty {
            if let Some(watcher) = &self._game_watcher {
                watcher.sync_catalog(self.games.clone());
            }
        }
        let _ = (&outcome.newly_discovered, &outcome.art_updated);
        let (token, to_fetch) = self.art_retries.select_due(
            &self.games,
            manual,
            std::time::Instant::now(),
            |g| crate::games::card_art_path(g).is_some(),
        );
        if !to_fetch.is_empty() {
            self.prefetch_discovered_art(token, to_fetch, cx);
        }
        if outcome.changed {
            cx.notify();
        }
        Some(outcome.updated_count)
    }

    fn prefetch_discovered_art(&self, token: u64, to_fetch: Vec<Game>, cx: &mut Context<Self>) {
        if to_fetch.is_empty() {
            return;
        }
        cx.spawn(async move |view, cx| {
            // Fetch in small batches so cover art populates progressively on
            // large Steam libraries instead of waiting for every download.
            for chunk in to_fetch.chunks(8) {
                let batch = chunk.to_vec();
                let completed = batch.clone();
                cx.background_executor()
                    .spawn(async move { crate::games::prefetch_art(&batch) })
                    .await;
                if view
                    .update(cx, |this, cx| {
                        this.art_retries.finish_batch(
                            token,
                            &completed,
                            std::time::Instant::now(),
                            |g| crate::games::card_art_path(g).is_some(),
                        );
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    // ── toasts ───────────────────────────────────────────────────────────

    /// The device that inherits a profile saved before profiles were per-device:
    /// the first mouse-like (has a DPI) connected one.
    pub(super) fn legacy_heir(&self) -> Option<String> {
        self.connected_devices().into_iter().find(|(_, r)| r.dpi.is_some()).map(|(k, _)| k)
    }

    /// The profile a game has for this device (its own, or the inherited legacy one).
    pub(super) fn profile_for(&self, game_id: &str, device: &str) -> Option<crate::profiles::GameProfile> {
        let heir = self.legacy_heir().as_deref() == Some(device);
        self.profiles.effective(game_id, device, heir).cloned()
    }

    pub(super) fn game_name(&self, id: &str) -> String {
        self.games.iter().find(|g| g.id == id).map(|g| g.name.clone()).unwrap_or_else(|| id.to_string())
    }

    /// A game launched: announce profiles that don't auto-apply, and apply the
    /// ones that do.
    pub(super) fn on_game_started(&mut self, id: &str, cx: &mut Context<Self>) {
        let notice = self
            .connected_devices()
            .iter()
            .filter_map(|(key, _)| self.profile_for(id, key))
            .any(|p| p.is_meaningful() && !p.auto_apply);
        if notice {
            let text = crate::i18n::tf("{name} has a profile - apply it in Games", &[("name", &self.game_name(id))]);
            self.announce(text, false, true, cx);
        }
        // A focused game launching with a focus-only auto-apply profile
        // applies immediately: the user is looking at the game, and the
        // 400 ms focus debounce exists for focus *transitions*, not for
        // first entry. Focus is normally already on the game by the time
        // its process appears, but accept the live foreground window too
        // so a launch that wins the race against the 2 s focus poll is not
        // left waiting for the next poll.
        if self.focused_game.as_deref() != Some(id) && self.foreground_names_game(id) {
            // Replacing an already-focused game: run its departure cleanup
            // first (restore its focus-only override now, via
            // apply_focus_settle, which also commits the new focus), then
            // invalidate any pending settle timer for the old focus.
            if self.focused_game.is_some() {
                self.apply_focus_settle(Some(id.to_string()), cx);
            } else {
                self.focused_game = Some(id.to_string());
                self.note_outranked();
            }
            self.focus_gen += 1;
        }
        self.sync_running_profiles(cx);
    }

    /// True when the foreground window's process is this game, by the
    /// watcher's own recognition rules: executable basename, plus - for
    /// discovered games - install-directory path scoping (with the
    /// watcher's drive-root requirement to match a catalogued executable).
    /// Delegates to `game_watcher::foreground_names_game` so the rules
    /// cannot drift apart.
    fn foreground_names_game(&self, game_id: &str) -> bool {
        crate::game_watcher::foreground_names_game(&self.games, game_id)
    }

    /// Applies every auto-apply profile that should be in force: for each game
    /// that is running and each connected device, unless that pair is already
    /// applied or being applied. Safe to call whenever a game starts or a
    /// device connects - a device that shows up after the game launched is
    /// picked up here too.
    pub(super) fn sync_running_profiles(&mut self, cx: &mut Context<Self>) {
        self.profile_failed.clear();
        self.sync_profiles(None, cx);
    }

    pub(super) fn resync_profiles(&mut self, cx: &mut Context<Self>) {
        self.sync_profiles(None, cx);
    }

    fn in_force(&self, game: &str, profile: &crate::profiles::GameProfile) -> bool {
        profile.in_force(self.games.iter().any(|g| g.id == game && g.running), self.focused_game.as_deref() == Some(game))
    }

    fn follows_focus(&self, game: &str) -> bool {
        self.devices.tiles.iter().any(|t| self.profile_for(game, &t.key).is_some_and(|p| p.auto_apply && p.focus_only))
    }

    fn waits_for_window(&self, game: &str, profile: &crate::profiles::GameProfile) -> bool {
        crate::foreground::REPORTED && profile.focus_only && !game.is_empty() && self.in_force(game, profile) && !self.foreground_names_game(game)
    }

    pub(crate) fn set_focused_game(&mut self, focused: Option<String>, cx: &mut Context<Self>) {
        // Debounce focus flicks (quick alt-tab away and back): each real
        // transition starts a profile apply/restore whose config writes
        // visibly stall the mouse, so a sub-second round trip should never
        // start one. The settle only runs the transition it was scheduled
        // for; a newer focus change supersedes it via the generation.
        self.focus_gen += 1;
        let gen = self.focus_gen;
        let leaves_profile = self.focused_game.as_deref().is_some_and(|game| self.follows_focus(game));
        let settle = focus_settle(leaves_profile, focused.is_some(), crate::foreground::REPORTED);
        let entered = focused.clone().filter(|_| !leaves_profile);
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let reported = std::time::Instant::now();
            executor.timer(settle).await;
            while let Some(game) = entered.as_ref().filter(|_| reported.elapsed() < FOCUS_SETTLE) {
                let waiting = view.update(cx, |v: &mut Self, _| v.focus_gen == gen && !v.foreground_names_game(game));
                if !waiting.unwrap_or(false) {
                    break;
                }
                executor.timer(Duration::from_millis(100)).await;
            }
            let settled = std::time::Instant::now();
            while leaves_profile && mouse_is_busy(settled, false) {
                executor.timer(Duration::from_millis(100)).await;
            }
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.focus_gen != gen {
                    return;
                }
                // Revalidate against a fresh foreground observation, not
                // just the generation and the previously committed
                // `focused_game`. The watcher polls every 2 s, so a flick
                // that departs and returns between polls never advances the
                // generation, and a departure that returns *after* the
                // timer but before the next poll would still look
                // committed. At settle time, ask the OS which process is
                // in front now:
                // - back on the game being left: suppress for now, but do
                //   not drop the transition - if focus later leaves again
                //   and stays away, the watcher reports it and a fresh
                //   settle is scheduled then. A suppressed departure whose
                //   target is never re-reported (the game was already the
                //   committed focus) needs no retry: there is nothing to
                //   restore while it remains focused.
                // - still away (or on another game): process the sustained
                //   departure through apply_focus_settle, which restores
                //   the left game's settings and applies the newly focused
                //   game's profile.
                // Where focus cannot be observed (Linux), the observation
                // is unknown and the settle proceeds as before.
                let left = v.focused_game.clone();
                if let Some(game) = &left {
                    if v.foreground_names_game(game) {
                        // Focus is back on the game being left: suppress the
                        // stale departure rather than re-committing it later;
                        // if focus leaves again, the watcher reports the new
                        // foreground and schedules a fresh settle.
                        return;
                    }
                }
                v.mouse_wait_from = Some(settled);
                v.apply_focus_settle(focused, cx);
                v.mouse_wait_from = None;
            });
        })
        .detach();
    }

    fn note_outranked(&self) {
        let Some(game) = &self.focused_game else { return };
        let macros = self.devices.tiles.iter().any(|t| self.profile_for(game, &t.key).is_some_and(|p| !p.button_macros.is_empty()));
        if macros && self.foreground_names_game(game) && crate::proc::foreground_pid().is_some_and(crate::proc::outranks_us) {
            crate::logging::log(&format!("[macros] {} runs with more rights than OpenMouse, so Windows can keep button macros from working in it", self.game_name(game)));
        }
    }

    fn apply_focus_settle(&mut self, focused: Option<String>, cx: &mut Context<Self>) {
        self.profile_failed.clear();
        let Some(left) = std::mem::replace(&mut self.focused_game, focused) else {
            self.note_outranked();
            self.sync_profiles(None, cx);
            self.reconcile_battery_autopilot(cx);
            return;
        };
        let gone: Vec<String> = self
            .profile_overrides
            .iter()
            .filter(|o| o.game_id == left && self.profile_for(&left, &o.device).is_some_and(|p| !self.in_force(&left, &p)))
            .map(|o| o.device.clone())
            .collect();
        self.profile_overrides.retain(|o| !(o.game_id == left && gone.contains(&o.device)));
        let name = self.game_name(&left);
        self.note_outranked();
        self.sync_profiles((!gone.is_empty()).then_some((name.as_str(), "in background")), cx);
        self.reconcile_battery_autopilot(cx);
    }

    fn sync_profiles(&mut self, closed: Option<(&str, &str)>, cx: &mut Context<Self>) {
        if crate::macro_runner::leaving() {
            return;
        }
        self.set_aside_other_mice();
        let mut overrides = std::mem::take(&mut self.profile_overrides);
        overrides.retain(|o| self.profile_for(&o.game_id, &o.device).is_none_or(|p| self.in_force(&o.game_id, &p)));
        self.profile_overrides = overrides;
        self.check_modes(cx);
        let relit: Vec<String> = self.reachable().into_iter().filter(|d| self.light_is_due(d)).collect();
        self.profile_overrides.retain(|o| !relit.contains(&o.device));
        self.sync_game_macros(cx);
        let running: Vec<String> = self.games.iter().filter(|g| g.running).map(|g| g.id.clone()).collect();
        let devices = self.reachable();
        let listed: Vec<String> = self.connected_devices().into_iter().map(|(k, _)| k).collect();
        // If an active override had its pointer-speed write deferred while
        // another device owned the OS setting, promote it once no sibling holds
        // ownership — before starting new applies or restoring defaults.
        if let Some((idx, device, speed)) = self.next_deferred_pointer_speed(&running, &listed) {
            let all_restores = crate::profiles::restores();
            let mut entry = all_restores.get(&device).cloned().unwrap_or_default();
            if entry.pointer_speed.is_none() {
                entry.pointer_speed = all_restores
                    .values()
                    .find_map(|saved| saved.pointer_speed)
                    .or_else(crate::pointer_speed::get);
                if entry.is_meaningful() {
                    crate::profiles::set_restore(&device, Some(entry));
                }
            }
            match crate::pointer_speed::set(speed) {
                Ok(_) => {
                    self.profile_overrides[idx].pointer_speed = true;
                    self.profile_overrides[idx].pending_pointer_speed = None;
                }
                Err(err) => {
                    crate::logging::log(&format!(
                        "[profiles] couldn't apply deferred Windows pointer speed {speed} on {device}: {err}"
                    ));
                }
            }
        }
        for game in running {
            for device in &listed {
                let Some(profile) = self.profile_for(&game, device).and_then(|p| self.automatic(device, p)) else { continue };
                if !profile.is_meaningful() || !self.in_force(&game, &profile) {
                    continue;
                }
                if relit.contains(device) || !devices.contains(device) && (profile.has_device_overrides() || !profile.button_macros.is_empty()) {
                    continue;
                }
                let pair = (game.clone(), device.clone());
                let taken = self.applied(&game, device, &profile) || self.profile_failed.contains(&pair);
                if taken || self.profile_inflight.contains(&pair) || self.profile_inflight.contains(&(String::new(), device.clone())) {
                    continue;
                }
                let keyed = self.in_session(device) || !self.keyed_rows(device).is_empty() || self.acts(device, &profile);
                if keyed && self.applying(device) || self.holders(device).iter().any(|h| self.applying(h)) {
                    continue;
                }
                self.apply_profile(&game, device, profile, true, cx);
            }
        }
        self.refresh_game_buttons(cx);
        let connected: BTreeSet<&str> = devices.iter().map(String::as_str).collect();
        // Restore Windows' global pointer speed right away whenever a device's
        // full HID restore will be skipped — either because the mouse was
        // unplugged, or because another non-pointer-speed game override is
        // still active/in-flight on the same mouse — while keeping any
        // HID-level restore fields intact.
        for (device, mut restore) in crate::profiles::restores() {
            let has_override_or_inflight = self.profile_overrides.iter().any(|o| o.device == device)
                || self.profile_inflight.iter().any(|(_, d)| d == &device);
            let skip_connected_restore = !connected.contains(device.as_str()) || has_override_or_inflight;
            if !skip_connected_restore {
                continue;
            }
            if self.profile_inflight.contains(&(String::new(), device.clone())) {
                continue;
            }
            let device_wants_speed = self.device_owns_pointer_speed(&device)
                || self
                    .profile_overrides
                    .iter()
                    .any(|o| o.device == device && o.pending_pointer_speed.is_some());
            if device_wants_speed {
                continue;
            }
            let Some(orig) = restore.pointer_speed else { continue };
            if self.other_device_overrides_pointer_speed(&device) {
                restore.pointer_speed = None;
                crate::profiles::set_restore(&device, restore.is_meaningful().then_some(restore));
            } else if let Err(err) = crate::pointer_speed::set(orig) {
                crate::logging::log(&format!(
                    "[profiles] couldn't restore Windows pointer speed to {orig} for {device}: {err}"
                ));
            } else {
                restore.pointer_speed = None;
                crate::profiles::set_restore(&device, restore.is_meaningful().then_some(restore));
            }
        }
        self.follow_mice(&devices);
        let restores = crate::profiles::restores();
        for device in devices {
            let Some(mut restore) = restores.get(&device).cloned() else { continue };
            if self.game_owns(&device) || self.profile_failed.iter().any(|(_, d)| d == &device) {
                continue;
            }
            let own_macros = !self.own_macros(&device).is_empty();
            if own_macros && restore.controls.remove(HOME_MODE).is_some() {
                crate::profiles::set_restore(&device, Some(restore.clone()));
            }
            if own_macros && restore.live_settings() {
                if restore.stored_records() {
                    (restore.dpi, restore.dpi_y, restore.polling, restore.lod) = Default::default();
                } else if !self.held_in_host(&device) {
                    continue;
                }
            }
            if restore.pointer_speed.is_some() && self.other_device_overrides_pointer_speed(&device) {
                restore.pointer_speed = None;
            }
            if self.host_chosen(&device) && restore.controls.remove(HOME_MODE).is_some() {
                crate::profiles::set_restore(&device, Some(restore.clone()));
            }
            if !restore.is_meaningful() {
                crate::profiles::set_restore(&device, None);
                continue;
            }
            if restore.lighting.is_some() && self.starts_onboard(&device) {
                restore.controls.insert(HOME_MODE.into(), serde_json::json!("Onboard"));
            }
            let returns_later = self.lent_to_game.contains_key(&device) && restore.controls.remove(HOME_MODE).is_some();
            if returns_later && !restore.is_meaningful() {
                continue;
            }
            let quiet = own_macros && closed.is_none()
                || restore.controls.keys().all(|id| id == HOME_MODE)
                    && restore.pointer_speed.is_none()
                    && !crate::profiles::GameProfile { controls: Default::default(), ..restore.clone() }.has_device_overrides();
            let text = match closed {
                Some((name, why)) => crate::i18n::tf(
                    "{name} {why} - defaults restored",
                    &[("name", name), ("why", crate::i18n::lookup(why).unwrap_or(why))],
                ),
                None => crate::i18n::t("Defaults restored").to_string(),
            };
            self.profile_inflight.push((String::new(), device.clone()));
            self.apply_profile_inner("", closed.map_or("default", |(name, _)| name), &device, restore, None, (!quiet).then_some(text), true, cx);
        }
    }

    /// Finds the most recently applied active override whose pointer speed was
    /// deferred (or superseded by a newer game on the same device) and is now
    /// eligible to claim OS pointer speed.
    fn next_deferred_pointer_speed(&self, running: &[String], devices: &[String]) -> Option<(usize, String, u8)> {
        if self.profile_overrides.iter().any(|o| o.pointer_speed) || !self.pointer_speed_inflight.is_empty() {
            return None;
        }
        for (idx, o) in self.profile_overrides.iter().enumerate().rev() {
            if o.pending_pointer_speed.is_none() {
                continue;
            }
            if !running.iter().any(|g| g == &o.game_id) || !devices.iter().any(|d| d == &o.device) {
                continue;
            }
            if self.profile_inflight.iter().any(|(_, d)| d == &o.device) {
                continue;
            }
            let Some(profile) = self.profile_for(&o.game_id, &o.device) else { continue };
            if !profile.auto_apply || !self.in_force(&o.game_id, &profile) {
                continue;
            }
            let Some(speed) = profile.pointer_speed else { continue };
            return Some((idx, o.device.clone(), speed));
        }
        None
    }

    /// Demotes any existing active pointer-speed override on `device` to
    /// pending so it will reapply once a superseding game on the same device
    /// departs.
    fn demote_same_device_pointer_speed(&mut self, device: &str) {
        for i in 0..self.profile_overrides.len() {
            if self.profile_overrides[i].device == device && self.profile_overrides[i].pointer_speed {
                let prev_speed = self
                    .profile_for(&self.profile_overrides[i].game_id, device)
                    .and_then(|p| p.pointer_speed);
                self.profile_overrides[i].pointer_speed = false;
                self.profile_overrides[i].pending_pointer_speed = prev_speed;
            }
        }
    }

    /// True if `device` itself holds an applied override that wrote Windows'
    /// global pointer speed, or has an in-flight pointer-speed apply whose
    /// restore baseline has already been saved.
    fn device_owns_pointer_speed(&self, device: &str) -> bool {
        self.profile_overrides.iter().any(|o| o.device == device && o.pointer_speed)
            || self.pointer_speed_inflight.iter().any(|(_, d)| d == device)
    }

    /// True if another device holds an applied override that wrote Windows'
    /// global pointer speed, or has an in-flight apply whose restore baseline
    /// has already been saved. Never inspects editable `profile_for` entries.
    fn other_device_overrides_pointer_speed(&self, excluding_device: &str) -> bool {
        let active = self
            .profile_overrides
            .iter()
            .any(|o| o.device != excluding_device && o.pointer_speed);
        let inflight = self
            .pointer_speed_inflight
            .iter()
            .any(|(_, dev)| dev != excluding_device);
        active || inflight
    }

    fn hosts(&self) -> BTreeSet<String> {
        self.devices.tiles.iter().map(|t| t.key.clone()).filter(|key| self.host_chosen(key)).collect()
    }

    pub(super) fn sync_game_macros(&mut self, cx: &mut Context<Self>) {
        let units: Vec<(String, String)> = self.devices.tiles.iter().filter_map(|t| Some((t.key.clone(), self.unit_of(&t.key)?))).collect();
        self.units.extend(units);
        let hosts = self.hosts();
        let taken: BTreeSet<String> = self.lent_to_game.keys().filter(|key| self.left_onboard(key)).cloned().collect();
        let AppMacros { all, lent, keyed, unheard } = self.app_macros(&hosts, &self.held());
        self.tell_unheard(unheard, cx);
        self.off_host = keyed.keys().filter(|key| self.left_onboard(key)).cloned().collect();
        crate::macro_runner::global(&self.hid_service()).set_games(all, hosts, keyed.keys().cloned().collect());
        triggers::play_in_games(&keyed);
        let before = std::mem::replace(&mut self.lent_to_game, lent);
        for key in before.into_keys().filter(|key| !self.lent_to_game.contains_key(key) && !self.host_chosen(key)).collect::<Vec<_>>() {
            self.forget_onboard(&key);
            let mode = self.host_readout(&key).and_then(|r| r.mode.clone()).filter(|_| !taken.contains(&key));
            self.show_handed_back(&key, mode.unwrap_or_else(|| "Onboard".into()), cx);
        }
    }

    fn tell_unheard(&mut self, unheard: BTreeSet<(String, String)>, cx: &mut Context<Self>) {
        let mut told = std::mem::take(&mut self.unheard);
        told.retain(|(_, game), _| self.games.iter().any(|g| g.running && &g.id == game));
        told.values_mut().for_each(|now| *now = false);
        self.unheard = told;
        let reachable = self.reachable();
        for (device, game) in unheard {
            if !reachable.contains(&device) || !self.host_chosen(&device) && self.mode_checked.get(&device) != Some(&true) || self.applying(&device) {
                continue;
            }
            let name = self.game_name(&game);
            if self.tell_left_out(&device, &game, &name, cx) {
                crate::logging::log(&format!("[macros] {name} on {device}: the mouse is in Host mode, so only macros on Back and Forward can play"));
            }
            self.unheard.insert((device, game), true);
        }
    }

    fn tell_left_out(&mut self, device: &str, game: &str, name: &str, cx: &mut Context<Self>) -> bool {
        let pair = (device.to_string(), game.to_string());
        let new = !self.unheard.contains_key(&pair);
        if new {
            self.unheard.insert(pair, false);
            self.announce(crate::i18n::tf("Couldn't apply {name} profile", &[("name", name)]), true, true, cx);
        }
        new
    }

    fn check_modes(&mut self, cx: &mut Context<Self>) {
        for device in self.reachable() {
            let asked = self.games.iter().filter(|g| g.running).any(|g| self.profile_for(&g.id, &device).is_some_and(|p| self.game_needs_key(&device, &p)));
            if !asked {
                self.mode_checked.remove(&device);
                continue;
            }
            let sure = self.host_chosen(&device) || !self.runs_from_software(&device);
            if sure || self.applying(&device) || self.mode_checked.contains_key(&device) {
                continue;
            }
            self.mode_checked.insert(device.clone(), false);
            let pair = (String::new(), device.clone());
            self.profile_inflight.push(pair.clone());
            let service = self.hid_service();
            cx.spawn(async move |view, cx| {
                let mut read = service.connect_battery(&device).await;
                for _ in 0..10 {
                    if !matches!(&read, Ok(Err(error)) if error.contains("busy")) {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    read = service.connect_battery(&device).await;
                }
                let onboard = matches!(&read, Ok(Ok(d)) if d.status.get("deviceMode").and_then(serde_json::Value::as_str) == Some("Onboard"));
                let _ = view.update(cx, |v: &mut Self, cx| {
                    v.profile_inflight.retain(|p| p != &pair);
                    if let Some(answered) = v.mode_checked.get_mut(&device) {
                        *answered = true;
                    }
                    if let Some(TileStatus::Connected(r)) = v.devices.tiles.iter_mut().find(|t| t.key == device).map(|t| &mut t.status).filter(|_| onboard) {
                        r.mode = Some("Onboard".into());
                    }
                    v.resync_profiles(cx);
                });
            })
            .detach();
        }
    }

    pub(super) fn runs_from_software(&self, key: &str) -> bool {
        let in_host = self.host_readout(key).is_some_and(|r| r.mode.as_deref() == Some("Host"));
        self.host_chosen(key) || in_host && !self.left_onboard(key)
    }

    fn left_onboard(&self, key: &str) -> bool {
        let unit = self.unit_of(key);
        let same = |d: &String, r: &crate::profiles::GameProfile| d == key || unit.is_some() && r.unit == unit;
        self.off_host.contains(key)
            || crate::macro_runner::HostMarks::load().devices().any(|d| d == key || unit.is_some() && self.units.get(d) == unit.as_ref())
            || crate::profiles::restores().iter().any(|(d, r)| r.controls.contains_key(HOME_MODE) && same(d, r))
    }

    fn held_in_host(&self, key: &str) -> bool {
        crate::macro_runner::HostMarks::load().get(key).is_some() || self.host_readout(key).is_some_and(|r| r.mode.as_deref() == Some("Host"))
    }

    fn starts_onboard(&self, key: &str) -> bool {
        let onboard = self.host_readout(key).is_some_and(|r| r.mode.as_deref() == Some("Onboard"));
        !self.host_chosen(key) && self.own_macros(key).is_empty() && (onboard || self.left_onboard(key))
    }

    fn held(&self) -> BTreeSet<String> {
        let keys = triggers::game_keys().into_keys();
        keys.chain(self.devices.tiles.iter().map(|t| t.key.clone()).filter(|d| !self.holders(d).is_empty())).collect()
    }

    fn keyed_rows(&self, device: &str) -> BTreeSet<usize> {
        self.app_macros(&self.hosts(), &self.held()).keyed.remove(device).unwrap_or_default().into_keys().collect()
    }

    fn automatic(&self, device: &str, profile: crate::profiles::GameProfile) -> Option<crate::profiles::GameProfile> {
        if profile.auto_apply {
            return Some(profile);
        }
        let stored = profile.button_macros.keys().any(|c| crate::macro_runner::stored_row(*c).is_some());
        (stored && !self.keyed_rows(device).is_empty())
            .then(|| crate::profiles::GameProfile { button_macros: profile.button_macros, focus_only: profile.focus_only, ..Default::default() })
    }

    fn refresh_game_buttons(&mut self, cx: &mut Context<Self>) {
        for device in self.reachable() {
            let Some(game) = self.profile_overrides.iter().rev().find(|o| o.device == device).map(|o| o.game_id.clone()) else { continue };
            let saved = self.profile_for(&game, &device);
            let focus_only = saved.as_ref().is_some_and(|p| p.focus_only);
            let profile = crate::profiles::GameProfile { focus_only, pointer_speed: None, ..saved.and_then(|p| self.automatic(&device, p)).unwrap_or_default() };
            let failed = self.profile_failed.contains(&(game.clone(), device.clone()));
            if failed || self.applying(&device) || !self.in_force(&game, &profile) {
                continue;
            }
            let rows = self.keyed_rows(&device);
            let in_control = |id: &String| self.profile_overrides.iter().any(|o| o.device == device && &o.game_id == id);
            let done = self.game_buttons.get(&device).is_some_and(|b| {
                let settled = b.written == rows || b.asked == rows && triggers::game_room(&device, &Default::default()) <= b.written.len();
                settled && b.set_by.iter().all(in_control) && self.holders(&device).is_empty()
            });
            if !done && (!rows.is_empty() || self.game_buttons.contains_key(&device)) {
                self.apply_profile(&game, &device, profile, true, cx);
            }
        }
    }

    fn applying(&self, device: &str) -> bool {
        self.profile_inflight.iter().any(|(_, d)| d == device)
    }

    fn applied(&self, game: &str, device: &str, profile: &crate::profiles::GameProfile) -> bool {
        self.profile_overrides.iter().any(|o| o.game_id == game && o.device == device && !(o.buttons_only && profile.auto_apply) && (!o.left_out || self.runs_from_software(device)))
    }

    fn waiting(&self, device: &str) -> bool {
        let restores = crate::profiles::restores();
        let unit = self.unit_of(device).or_else(|| restores.get(device)?.unit.clone());
        let same = |d: &String| d == device || unit.is_some() && self.unit_of(d) == unit;
        self.reachable().iter().filter(|d| same(d)).any(|device| {
            self.games.iter().filter(|g| g.running).any(|g| {
                let pair = (g.id.clone(), device.clone());
                let wanted = self.profile_for(&g.id, device).and_then(|p| self.automatic(device, p));
                wanted.is_some_and(|p| p.is_meaningful() && self.in_force(&g.id, &p) && !self.applied(&g.id, device, &p))
                    && !self.profile_inflight.contains(&pair)
                    && !self.profile_failed.contains(&pair)
            })
        })
    }

    fn unit_of(&self, device: &str) -> Option<String> {
        self.host_readout(device)?.unit_id.clone()
    }

    fn reachable(&self) -> Vec<String> {
        let on_cable = |key: &str| self.host_readout(key).is_some() && self.devices.tiles.iter().position(|t| t.key == key).is_some_and(|i| self.wired_twin(i).is_some());
        self.connected_devices().into_iter().map(|(key, _)| key).filter(|key| !on_cable(key)).collect()
    }

    fn in_session(&self, device: &str) -> bool {
        triggers::game_keys().contains_key(device) || crate::profiles::restores().get(device).is_some_and(|r| r.stored_settings() || r.sets_buttons() && !self.runs_from_software(device))
    }

    fn holders(&self, device: &str) -> Vec<String> {
        let Some(unit) = self.unit_of(device) else { return Vec::new() };
        let keys = triggers::game_keys();
        let holds = |d: &String, r: &crate::profiles::GameProfile| r.unit.as_ref() == Some(&unit) && (keys.contains_key(d) || r.stored_records());
        crate::profiles::restores().into_iter().filter(|(d, r)| d != device && holds(d, r)).map(|(d, _)| d).collect()
    }

    fn same_keys(&self, device: &str, buttons: &BTreeMap<String, serde_json::Value>) -> Vec<String> {
        let (unit, restores) = (self.unit_of(device), crate::profiles::restores());
        let sends = |row: &usize, key: &u8| buttons.get(&button_id(*row)).and_then(|b| triggers::key_in(b.get("raw")?)) == Some(*key);
        let unnamed = |d: &String| unit.is_none() || restores.get(d).is_none_or(|r| r.unit.is_none());
        let same = |d: &String, keys: &triggers::GameKeys| d != device && unnamed(d) && keys.iter().all(|(row, key)| sends(row, key));
        triggers::game_keys().into_iter().filter(|(d, keys)| same(d, keys)).map(|(d, _)| d).collect()
    }

    pub(super) fn holder(&self, device: &str) -> String {
        let other = (!self.in_session(device)).then(|| self.holders(device).into_iter().next()).flatten();
        other.unwrap_or_else(|| device.to_string())
    }

    fn adopt(&mut self, device: &str, holders: &[String]) {
        for holder in holders {
            crate::logging::log(&format!("[profiles] {holder} is the same mouse as {device}, which looks after its buttons now"));
            let mut all = crate::profiles::restores();
            let mut rest = all.remove(holder).unwrap_or_default();
            let kept = rest.take_stored_buttons().or(&all.remove(device).unwrap_or_default());
            crate::profiles::set_restore(device, kept.is_meaningful().then_some(kept));
            triggers::move_game_keys(holder, device);
            crate::profiles::set_restore(holder, rest.is_meaningful().then_some(rest));
            if let Some(moved) = self.game_buttons.remove(holder) {
                self.game_buttons.entry(device.to_string()).or_default().written.extend(moved.written);
            }
            self.profile_overrides.retain(|o| &o.device != holder);
        }
    }

    fn set_aside_other_mice(&mut self) {
        for device in self.reachable().iter().filter(|d| !self.applying(d)).cloned().collect::<Vec<_>>() {
            self.set_aside_other_mouse(&device);
        }
    }

    fn set_aside_other_mouse(&mut self, device: &str) {
        let Some(unit) = self.unit_of(device) else { return };
        let mut rest = crate::profiles::restores().remove(device).unwrap_or_default();
        let Some(other) = rest.unit.clone().filter(|other| *other != unit && rest.stored_records()) else { return };
        let away = format!("{device}@{other}");
        crate::logging::log(&format!("[profiles] another mouse answers as {device} now, the buttons of the first one wait for it"));
        crate::profiles::set_restore(&away, Some(rest.take_stored_buttons()));
        triggers::move_game_keys(device, &away);
        crate::profiles::set_restore(device, rest.is_meaningful().then_some(rest));
        self.game_buttons.remove(device);
        self.profile_overrides.retain(|o| o.device != device);
    }

    fn follow_mice(&mut self, devices: &[String]) {
        for device in devices.iter().filter(|d| !self.game_owns(d)).cloned().collect::<Vec<_>>() {
            let left: Vec<String> = self.holders(&device).into_iter().filter(|h| !devices.contains(h) && !self.game_owns(h)).collect();
            self.adopt(&device, &left);
        }
        let away = crate::profiles::restores().into_iter().filter(|(d, _)| !devices.contains(d));
        let route = |unit: Option<String>| devices.iter().find(|d| unit.is_some() && self.unit_of(d) == unit).cloned();
        crate::macro_runner::set_routes(away.filter_map(|(d, r)| Some((d, route(r.unit)?))).collect());
    }

    fn own_macros(&self, device: &str) -> crate::macro_runner::Macros {
        crate::macro_runner::running().map(|r| r.host_macros(device)).unwrap_or_default()
    }

    pub(super) fn show_own_buttons(&self, device: &str, list: &mut crate::hid::OnboardProfiles) {
        let holder = self.holder(device);
        let keys = triggers::game_keys().remove(&holder).unwrap_or_default();
        let saved = crate::profiles::restores().remove(&holder).unwrap_or_default();
        let Some(running) = list.profiles.iter_mut().find(|p| p.is_current) else { return };
        let sector = running.sector;
        for (row, shown) in running.button_assignments.iter_mut().enumerate() {
            let Some(key) = shown.get("raw").and_then(triggers::key_in) else { continue };
            let old = saved.controls.get(&button_id(row)).filter(|old| keys.get(&row) == Some(&key) && old["sector"] == sector);
            if let Some((raw, action)) = old.and_then(|old| Some((old.get("raw")?.clone(), old.get("action")?.clone()))) {
                shown["raw"] = raw;
                shown["action"] = action;
            }
        }
    }

    fn see_game_keys(&mut self, device: &str, list: &crate::hid::OnboardProfiles) {
        let home = crate::profiles::restores().get(device).and_then(home_sector);
        let sent = stored_profile(list, false, home).keys;
        let held = triggers::game_keys().remove(device).unwrap_or_default();
        if let Some(buttons) = self.game_buttons.get_mut(device) {
            buttons.written = held.into_iter().filter(|(row, key)| sent.contains(&(Some(*row), *key))).map(|(row, _)| row).collect();
        }
    }

    fn game_buttons_landed(&mut self, device: &str, profile: &crate::profiles::GameProfile, cx: &mut Context<Self>) {
        let back: Vec<&String> = profile.controls.iter().filter(|(id, value)| is_setting(id) && !edits(value)).map(|(id, _)| id).collect();
        if let Some(mut restore) = crate::profiles::restores().remove(device).filter(|_| !back.is_empty()) {
            restore.controls.retain(|id, _| !back.contains(&id));
            crate::profiles::set_restore(device, restore.is_meaningful().then_some(restore));
        }
        let held = triggers::game_keys().remove(device).unwrap_or_default();
        let mut changed = false;
        if !held.is_empty() || self.game_buttons.contains_key(device) {
            let written = keyed_in(profile, &held);
            let freed = written.len() < held.len();
            triggers::keep_game_keys(device, &written);
            let buttons = self.game_buttons.entry(device.to_string()).or_default();
            buttons.written = written;
            buttons.set_by = buttons.sent_by.clone();
            let asked = buttons.asked.clone();
            let short = freed && buttons.written != asked;
            self.sync_game_macros(cx);
            changed = short || self.keyed_rows(device) != asked;
        }
        if changed || self.waiting(device) {
            self.resync_profiles(cx);
        }
    }

    fn keep_lighting(&self, device: &str) {
        let saved = crate::profiles::restores().remove(device).filter(|r| !r.controls.contains_key(HOME_MODE));
        if let Some(mut restore) = saved.filter(|r| r.lighting.is_some()) {
            restore.lighting = None;
            crate::profiles::set_restore(device, restore.is_meaningful().then_some(restore));
        }
    }

    fn game_buttons_restored(&mut self, device: &str, cx: &mut Context<Self>) {
        let known = self.game_buttons.remove(device).is_some();
        if known || triggers::game_keys().contains_key(device) {
            triggers::keep_game_keys(device, &BTreeSet::new());
            self.sync_game_macros(cx);
        }
    }

    fn apply_failed(&mut self, game_id: &str, name: &str, device: &str, overlay: bool, error: &str, cx: &mut Context<Self>) {
        crate::logging::log(&format!("[profiles] couldn't apply {name} on {device}: {error}"));
        if !overlay {
            let problem = { let p = crate::write_safety::problem(error); crate::i18n::lookup(&p).map(str::to_string).unwrap_or(p) };
            self.announce(crate::i18n::tf("Couldn't apply \"{name}\" profile. {problem}", &[("name", name), ("problem", &problem)]), true, false, cx);
            return;
        }
        self.announce(crate::i18n::tf("Couldn't apply {name} profile", &[("name", name)]), true, true, cx);
        self.profile_failed.insert((game_id.to_string(), device.to_string()));
        self.sync_game_macros(cx);
        if self.waiting(device) || game_id.is_empty() && !self.reachable().iter().any(|d| d == device) {
            self.resync_profiles(cx);
        }
    }

    fn missing_game_buttons(&mut self, name: &str, device: &str, rows: &BTreeSet<usize>, known: usize, cx: &mut Context<Self>) {
        crate::logging::log(&format!("[profiles] {name} on {device}: not every button with a macro could be set, {known} of {} could be read", rows.len()));
        let text = if known == rows.len() {
            super::macro_panel::no_room(triggers::game_keys().get(device).map_or(0, BTreeMap::len))
        } else {
            crate::i18n::tf("Couldn't apply {name} profile", &[("name", name)])
        };
        self.announce(text, true, true, cx);
    }

    fn forget_onboard(&mut self, key: &str) {
        if self.devices.onboard_key.as_deref() == Some(key) {
            self.devices.onboard = None;
        }
    }

    fn wanted_controls(&self, device: &str) -> BTreeSet<String> {
        let mine = |g: &crate::games::Game| self.profile_for(&g.id, device).filter(|p| p.auto_apply && self.in_force(&g.id, p));
        self.games.iter().filter_map(mine).flat_map(|p| p.controls.into_keys()).collect()
    }

    fn light_is_due(&self, device: &str) -> bool {
        let failed = self.profile_failed.iter().any(|(_, d)| d == device);
        if failed || self.applying(device) || !self.in_session(device) {
            return false;
        }
        let playing: Vec<_> = self.games.iter().filter_map(|g| self.profile_for(&g.id, device).filter(|p| self.in_force(&g.id, p))).collect();
        playing.iter().any(|p| p.auto_apply && p.lighting.is_some()) && !playing.iter().any(|p| self.game_needs_key(device, p))
    }

    fn acts(&self, device: &str, profile: &crate::profiles::GameProfile) -> bool {
        let buttons = self.stored_buttons(device);
        let covered: BTreeSet<String> = profile.button_macros.keys().filter_map(|c| buttons.stored_row(*c)).map(button_id).collect();
        profile.auto_apply && profile.controls.keys().any(|id| id.starts_with(ONBOARD_BUTTON) && !covered.contains(id))
    }

    pub(super) fn game_needs_key(&self, device: &str, profile: &crate::profiles::GameProfile) -> bool {
        let stores = self.host_readout(device).is_none_or(|r| r.onboard_profiles_writable);
        let acts = stores && self.acts(device, profile);
        let lit = profile.auto_apply && profile.lighting.is_some();
        let buttons = if stores && !lit { self.stored_buttons(device) } else { super::button_map::StoredButtons::Standard };
        acts || profile.button_macros.keys().any(|c| buttons.needs_key(*c))
    }

    pub(super) fn app_macros(&self, hosts: &BTreeSet<String>, held: &BTreeSet<String>) -> AppMacros {
        let running: Vec<String> = self.games.iter().filter(|g| g.running).map(|g| g.id.clone()).collect();
        let devices: BTreeSet<String> = self.devices.tiles.iter().map(|t| t.key.clone()).chain(held.iter().cloned()).collect();
        let mut all: BTreeMap<String, crate::macro_runner::Macros> = hosts
            .iter()
            .filter_map(|key| Some((key.clone(), self.profile_for(crate::profiles::HOST_PROFILE, key)?.button_macros)))
            .collect();
        let mut lent = BTreeMap::new();
        let mut keyed: BTreeMap<String, BTreeMap<usize, crate::macro_runner::TakeoverMacro>> = BTreeMap::new();
        let mut unheard = BTreeSet::new();
        for device in devices.iter().filter(|d| self.mode_checked.get(*d) != Some(&false)) {
            let buttons = self.stored_buttons(device);
            let playing: Vec<(&String, crate::profiles::GameProfile)> = running
                .iter()
                .filter_map(|game| Some((game, self.profile_for(game, device).filter(|p| self.in_force(game, p))?)))
                .collect();
            let asking: Vec<_> = playing.iter().filter(|(_, profile)| self.game_needs_key(device, profile)).collect();
            let failed = !asking.is_empty() && asking.iter().all(|(game, _)| self.profile_failed.contains(&(game.to_string(), device.clone())));
            let unset = failed && self.game_buttons.get(device).is_none_or(|b| b.written.is_empty());
            let by_key = !hosts.contains(device) && !unset && (held.contains(device) || !asking.is_empty() && !self.runs_from_software(device));
            let software = !by_key && (hosts.contains(device) || self.runs_from_software(device));
            let own = if by_key { self.own_macros(device) } else { Default::default() };
            for (row, body) in own.into_iter().filter_map(|(control, body)| Some((buttons.stored_row(control)?, body))) {
                keyed.entry(device.clone()).or_default().insert(row, body);
            }
            for (game, profile) in playing {
                let macros = profile.button_macros;
                if !by_key && !hosts.contains(device) && macros.keys().any(|c| crate::macro_runner::HOST_BUTTONS.contains(c)) {
                    lent.insert(device.clone(), self.game_name(game));
                }
                for (control, body) in macros {
                    match buttons.stored_row(control) {
                        Some(row) if by_key => drop(keyed.entry(device.clone()).or_default().insert(row, body)),
                        _ if crate::macro_runner::needs_key(control) => {
                            if software {
                                unheard.insert((device.clone(), game.clone()));
                            }
                        }
                        _ => drop(all.entry(device.clone()).or_default().insert(control, body)),
                    }
                }
            }
        }
        AppMacros { all, lent, keyed, unheard }
    }

    /// The game closed: put back what each of its profiles replaced.
    pub(super) fn on_game_closed(&mut self, id: &str, cx: &mut Context<Self>) {
        self.profile_overrides.retain(|o| o.game_id != id);
        self.profile_failed.clear();
        let name = self.game_name(id);
        self.sync_profiles(Some((&name, "closed")), cx);
    }

    /// Pushes a profile to one connected device. `auto` marks a launch-triggered
    /// apply, which remembers the pre-game settings to restore on close.
    pub(super) fn apply_profile(&mut self, game_id: &str, device: &str, mut profile: crate::profiles::GameProfile, auto: bool, cx: &mut Context<Self>) {
        if auto {
            let holders = self.holders(device);
            self.adopt(device, &holders);
        }
        let holder = self.holder(device);
        let buttons = self.stored_buttons(device);
        let rows = if auto { self.keyed_rows(device) } else { BTreeSet::new() };
        let held: BTreeSet<usize> = triggers::game_keys().remove(&holder).unwrap_or_default().into_keys().collect();
        if auto {
            let own: Vec<usize> = profile.button_macros.keys().filter_map(|c| buttons.stored_row(*c)).collect();
            drop_covered_buttons(&mut profile, own.iter().chain(&rows));
        } else {
            drop_covered_buttons(&mut profile, &held);
        }
        let session = self.in_session(&holder);
        let actions = profile.sets_buttons();
        let moves = !rows.is_empty() || auto && actions && !self.runs_from_software(device);
        let stores = if auto {
            session || moves
        } else {
            profile.live_settings() && (session || (profile.lighting.is_none() || actions) && self.runs_stored_profile(device))
        };
        if !stores {
            return self.apply_profile_with(game_id, device, profile, auto, None, cx);
        }
        if !auto && self.busy(cx) {
            return;
        }
        let pair = (game_id.to_string(), device.to_string());
        self.profile_inflight.push(pair.clone());
        let service = self.hid_service();
        let away = moves && self.left_onboard(device);
        let wired = self.host_readout(device).is_some_and(|r| r.connection.as_deref() == Some("Wired"));
        let home = crate::profiles::restores().get(&holder).and_then(home_sector);
        let mouse_wait_from = self.mouse_wait_from.unwrap_or_else(std::time::Instant::now);
        let (game_id, device) = pair.clone();
        cx.spawn(async move |view, cx| {
            let mut stored: Option<StoredProfile> = None;
            let mut errors: Vec<String> = Vec::new();
            for n in 0..6 {
                if n > 0 {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                }
                if away {
                    let _ = service.onboard_action(&device, "mode", serde_json::json!("Onboard")).await;
                }
                match service.onboard_profiles(&device).await {
                    Ok(Ok(list)) => stored = Some(stored_profile(&list, wired, home)),
                    Ok(Err(error)) => errors.push(error),
                    Err(_) => errors.push("device runtime stopped".into()),
                }
                if errors.len() == 3 || stored.as_ref().is_some_and(|s| !s.buttons.is_empty()) {
                    break;
                }
            }
            let _ = view.update(cx, |v: &mut Self, cx| {
                v.profile_inflight.retain(|p| p != &pair);
                if crate::macro_runner::leaving() {
                    return;
                }
                if auto && !v.in_force(&game_id, &profile) {
                    v.resync_profiles(cx);
                    return;
                }
                let known = stored.as_ref().is_some_and(|s| !s.buttons.is_empty());
                if stored.is_none() || session && !known {
                    let error = errors.pop().unwrap_or_else(|| "The mouse did not say which profile it is running.".into());
                    v.apply_failed(&game_id, &v.game_name(&game_id), &device, auto, &error, cx);
                } else {
                    v.mouse_wait_from = Some(mouse_wait_from);
                    v.apply_profile_with(&game_id, &device, profile, auto, stored, cx);
                    v.mouse_wait_from = None;
                }
                if !auto && v.devices.writing.is_none() {
                    v.resync_profiles(cx);
                }
            });
        })
        .detach();
    }

    fn runs_stored_profile(&self, device: &str) -> bool {
        !self.host_chosen(device) && self.host_readout(device).is_some_and(|r| r.mode.as_deref() == Some("Onboard") && r.onboard_profiles_writable)
    }

    fn apply_profile_with(
        &mut self,
        game_id: &str,
        device: &str,
        mut profile: crate::profiles::GameProfile,
        auto: bool,
        stored: Option<StoredProfile>,
        cx: &mut Context<Self>,
    ) {
        if let Some(read) = stored.as_ref().filter(|_| auto) {
            let tile = self.devices.tiles.iter_mut().find(|t| t.key == device);
            if let (Some(unit), Some(TileStatus::Connected(r))) = (&read.unit, tile.map(|t| &mut t.status)) {
                r.unit_id = Some(unit.clone());
            }
            self.set_aside_other_mouse(device);
            let same = [self.holders(device), self.same_keys(device, &read.buttons)].concat();
            self.adopt(device, &same);
        }
        let Some(r) = self.connected_devices().into_iter().find(|(k, _)| k == device).map(|(_, r)| r) else {
            self.announce(crate::i18n::t("Connect this device to apply a profile.").into(), true, auto, cx);
            return;
        };
        profile.unit = r.unit_id.clone();
        let name = self.game_name(game_id);
        let described = profile.describe();
        let buttons_only = !profile.auto_apply;
        let again = auto && self.applied(game_id, device, &profile);
        let mut unstored = false;
        let mut left_alone = false;
        let mut left_out = false;
        if let Some(read) = stored.as_ref().filter(|s| !auto && !s.buttons.is_empty()) {
            let holder = self.holder(device);
            store_settings(&mut profile, read, &crate::profiles::restores().remove(&holder).unwrap_or_default(), false);
            for (_, value) in profile.controls.iter_mut().filter(|(id, _)| id.starts_with(ONBOARD_BUTTON)) {
                *value = serde_json::json!({ "sector": read.sector, "command": value });
            }
        }
        let override_ = if auto {
            let all_restores = crate::profiles::restores();
            // Pointer speed is OS-global: reuse any already-saved pre-game
            // baseline so a second overlapping profile never captures an
            // already-overridden game speed as the desktop default.
            let saved_pointer_speed = all_restores.values().find_map(|saved| saved.pointer_speed);
            let rows = self.keyed_rows(device);
            let held = triggers::game_keys().remove(device).unwrap_or_default();
            let mut stored = stored.unwrap_or_default();
            let (buttons, sent) = (std::mem::take(&mut stored.buttons), std::mem::take(&mut stored.keys));
            let session = self.in_session(device);
            let software = !session && self.runs_from_software(device);
            if software && profile.sets_buttons() {
                crate::logging::log(&format!("[profiles] {name} on {device}: buttons left alone, the mouse is in Host mode and does not use its stored buttons"));
                profile.controls.retain(|id, _| !id.starts_with(ONBOARD_BUTTON));
                (left_alone, left_out) = (true, true);
            }
            let acts = profile.sets_buttons();
            let keyed = session || (!rows.is_empty() || acts) && !buttons.is_empty();
            let saved = all_restores.get(device).cloned().unwrap_or_default();
            let known: BTreeSet<usize> = rows
                .iter()
                .copied()
                .filter(|row| {
                    let id = button_id(*row);
                    buttons.contains_key(&id) || saved.controls.contains_key(&id)
                })
                .collect();
            let in_use = sent
                .iter()
                .filter(|(row, _)| row.is_none_or(|row| !known.contains(&row) && !held.contains_key(&row)))
                .map(|(_, key)| *key)
                .chain(profile.controls.values().filter_map(|v| triggers::key_in_command(v.as_str()?)))
                .chain(saved.controls.iter().filter(|(id, _)| !known.iter().any(|row| button_id(*row) == **id)).filter_map(|(_, old)| triggers::key_in(old.get("raw")?)))
                .collect();
            let keys = triggers::take_game_keys(device, &known, &in_use);
            for (row, key) in &keys {
                profile.controls.insert(button_id(*row), serde_json::json!(key_command(*key)));
            }
            let mut set_by: BTreeSet<String> = (profile.live_settings() || acts).then(|| game_id.to_string()).into_iter().collect();
            if keyed {
                let borrowed = profile.dpi.is_none();
                for ProfileOverride { game_id: id, .. } in self.profile_overrides.iter().rev().filter(|o| o.device == device && o.game_id != game_id) {
                    let Some(other) = self.profile_for(id, device).filter(|p| p.auto_apply && self.in_force(id, p)) else { continue };
                    if other.live_settings() || self.acts(device, &other) {
                        set_by.insert(id.clone());
                    }
                    if profile.dpi.is_none() {
                        (profile.dpi, profile.dpi_y) = (other.dpi, other.dpi_y);
                    }
                    profile.polling = profile.polling.or(other.polling);
                    profile.lod = profile.lod.take().or(other.lod);
                }
                store_settings(&mut profile, &stored, &saved, again || borrowed);
                unstored = profile.live_settings();
                (profile.dpi, profile.dpi_y, profile.polling, profile.lod) = Default::default();
            }
            let snapshot = {
                let mut controls = std::collections::BTreeMap::new();
                for id in profile.controls.keys() {
                    if id == crate::tartarus::GAME_PROFILE_CONTROL_ID {
                        let cur = crate::tartarus::global().config().active_profile;
                        controls.insert(id.clone(), serde_json::json!(cur));
                    } else if id == crate::tartarus::GAME_KEYMAP_CONTROL_ID {
                        // Sentinel so closing the game triggers a restore that clears
                        // the in-memory runtime game keymap override.
                        controls.insert(id.clone(), serde_json::Value::Null);
                    } else if let Some(spec) = r.tabs.controls().find(|c| &c.id == id) {
                        if !spec.current.is_null() && spec.kind != "info" {
                            controls.insert(id.clone(), spec.current.clone());
                        }
                    } else if let (Some(rest), Some(mag)) = (id.strip_prefix("mag."), &r.tabs.magnetic) {
                        if let Some((field, target)) = rest.split_once('.') {
                            let indices: Vec<usize> = match target {
                                "both" => (0..mag.buttons.len()).collect(),
                                other => other.parse::<usize>().ok().filter(|&i| i < mag.buttons.len()).into_iter().collect(),
                            };
                            for i in indices {
                                let b = &mag.buttons[i];
                                let val = match field {
                                    "switch" => b.switch_type.as_ref().map(|s| serde_json::json!(s)),
                                    "trigger" => b.trigger_point.map(|v| serde_json::json!(v)),
                                    "release" => Some(b.release_point.map_or(serde_json::Value::Null, |v| serde_json::json!(v))),
                                    "rtOn" => Some(serde_json::json!(b.rapid_trigger_enabled)),
                                    "rt" => b.rapid_trigger.map(|v| serde_json::json!(v)),
                                    _ => None,
                                };
                                if let Some(v) = val {
                                    controls.insert(format!("mag.{field}.{i}"), v);
                                }
                            }
                        }
                    }
                }
                for (id, old) in buttons.into_iter().chain(stored.settings) {
                    if profile.controls.contains_key(&id) {
                        controls.entry(id).or_insert(old);
                    }
                }
                let live = profile.dpi.is_some() || profile.polling.is_some() || profile.lod.is_some() || profile.lighting.is_some();
                if live && !keyed && self.starts_onboard(device) {
                    controls.insert(HOME_MODE.into(), serde_json::json!("Onboard"));
                }
                let is_tartarus_dev = self.devices.tiles.iter().any(|t| t.key == device && t.is_tartarus());
                let lighting = profile.lighting.as_ref().and_then(|_| {
                    if is_tartarus_dev {
                        crate::tartarus::global()
                            .desktop_lighting()
                            .or_else(|| r.tabs.lighting.as_ref().and_then(snapshot_lighting))
                    } else {
                        r.tabs.lighting.as_ref().and_then(snapshot_lighting).or_else(|| self.host_lighting(device))
                    }
                });
                let pointer_speed = profile
                    .pointer_speed
                    .and_then(|_| saved_pointer_speed.or_else(crate::pointer_speed::get));
                crate::profiles::GameProfile {
                    dpi: profile.dpi.and(r.dpi),
                    dpi_y: profile.dpi_y.and(r.dpi_y.or(r.dpi)),
                    polling: profile.polling.and(r.polling_hz.map(|hz| hz as u32)),
                    lod: profile.lod.as_ref().and(r.lod.clone()),
                    surface: profile.surface.as_ref().and(r.surface.clone()),
                    controls,
                    lighting,
                    button_macros: Default::default(),
                    pointer_speed,
                    focus_only: false,
                    auto_apply: false,
                    unit: self.unit_of(device),
                }
            };
            let mut restore = saved.or(&snapshot);
            if profile.lighting.is_some() && restore.lighting.is_none() {
                crate::logging::log(&format!("[profiles] the lighting {device} had before the game is not known, so it is not restored"));
            }
            restore.unit = self.unit_of(device).or(restore.unit);
            if keyed && self.own_macros(device).is_empty() {
                (restore.dpi, restore.dpi_y, restore.polling, restore.lod) = Default::default();
            } else if keyed && !restore.live_settings() && r.mode.as_deref() == Some("Host") {
                (restore.dpi, restore.dpi_y, restore.polling) = (r.dpi, r.dpi_y, r.polling_hz.map(|hz| hz as u32));
            }
            if keyed {
                for (id, old) in restore.controls.iter().filter(|(id, _)| is_setting(id)) {
                    profile.controls.entry(id.clone()).or_insert_with(|| old.clone());
                }
            }
            // Switching directly to a game that doesn't override pointer speed:
            // restore the saved OS speed right away unless an active or in-flight
            // override (on this device or another) still holds one.
            if profile.pointer_speed.is_none() && !self.device_owns_pointer_speed(device) {
                if let Some(orig) = restore.pointer_speed {
                    if self.other_device_overrides_pointer_speed(device) {
                        restore.pointer_speed = None;
                    } else if let Err(err) = crate::pointer_speed::set(orig) {
                        crate::logging::log(&format!("[profiles] couldn't restore Windows pointer speed to {orig}: {err}"));
                    } else {
                        restore.pointer_speed = None;
                    }
                }
            }
            let buttons = profile.controls.len();
            profile.controls.retain(|id, _| !id.starts_with(ONBOARD_BUTTON) || restore.controls.contains_key(id));
            if profile.controls.len() < buttons {
                crate::logging::log(&format!("[profiles] {name} on {device}: buttons left alone, the profile they belong to could not be read"));
                left_alone = true;
            }
            if left_alone && !again {
                self.tell_left_out(device, game_id, &name, cx);
            }
            aim_buttons(&mut profile, &restore);
            return_buttons(&mut profile, &restore, held.keys().filter(|row| !keys.contains_key(row)));
            if keyed {
                let wanted = self.wanted_controls(device);
                for (id, old) in restore.controls.iter().filter(|(id, _)| id.starts_with(ONBOARD_BUTTON) && !wanted.contains(*id)) {
                    profile.controls.entry(id.clone()).or_insert_with(|| old.clone());
                }
            }
            if restore.is_meaningful() {
                crate::profiles::set_restore(device, Some(restore));
            } else {
                crate::profiles::set_restore(device, None);
            }
            if !rows.is_empty() || !held.is_empty() || keyed && acts || self.game_buttons.contains_key(device) {
                let buttons = self.game_buttons.entry(device.to_string()).or_default();
                buttons.sent_by = set_by;
                let before = std::mem::replace(&mut buttons.asked, rows.clone());
                if keys.len() < rows.len() && before != rows {
                    self.missing_game_buttons(&name, device, &rows, known.len(), cx);
                }
                self.sync_game_macros(cx);
            }
            if unstored && !again {
                crate::logging::log(&format!("[profiles] {name} on {device}: the running profile has no place for its speed, rate or lift-off"));
                self.announce(crate::i18n::tf("Couldn't apply {name} profile", &[("name", &name)]), true, true, cx);
            }
            Some(ProfileOverride {
                game_id: game_id.to_string(),
                game_name: name.clone(),
                device: device.to_string(),
                pointer_speed: profile.pointer_speed.is_some(),
                pending_pointer_speed: None,
                buttons_only,
                again,
                left_out,
            })
        } else {
            None
        };
        if auto {
            let pair = (game_id.to_string(), device.to_string());
            self.profile_inflight.push(pair.clone());
            // Only claim in-flight pointer-speed ownership AFTER `set_restore`
            // above has persisted the pre-game baseline, so a closing sibling
            // never drops the only baseline while an onboard-profile read is
            // still pending.
            if profile.pointer_speed.is_some() {
                self.pointer_speed_inflight.push(pair);
            }
        }
        let success = if !auto {
            Some(crate::i18n::tf("Applied \"{name}\" profile - {described}.", &[("name", &name), ("described", &described)]))
        } else {
            let whole = !left_alone && self.unheard.get(&(device.to_string(), game_id.to_string())) != Some(&true);
            (profile.auto_apply && !again && whole).then(|| crate::i18n::tf("{name} profile applied", &[("name", &name)]))
        };
        self.apply_profile_inner(game_id, &name, device, profile, override_, success, auto, cx);
    }

    pub(super) fn apply_profile_inner(
        &mut self,
        game_id: &str,
        name: &str,
        device: &str,
        profile: crate::profiles::GameProfile,
        override_: Option<ProfileOverride>,
        success: Option<String>,
        overlay: bool,
        cx: &mut Context<Self>,
    ) {
        if !overlay {
            if self.busy(cx) {
                return;
            }
            self.devices.writing = Some("profile".into());
        }
        let (game_id, name, key) = (game_id.to_string(), name.to_string(), device.to_string());
        let os_only = !profile.has_device_overrides() && profile.pointer_speed.is_some();
        let is_tartarus = self.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus());
        let buttons_first = !overlay && profile.sets_buttons() && self.runs_stored_profile(device);
        let stays = !game_id.is_empty() && (buttons_first || self.in_session(&self.holder(device)));
        let service = self.hid_service();
        let mouse_wait_from = self.mouse_wait_from;
        let short_wait = !game_id.is_empty() && writes_fast(&key);
        cx.spawn(async move |view, cx| {
            if overlay {
                if !os_only && !is_tartarus {
                    // An auto apply/restore is one confirmed device transaction
                    // the receiver stalls input for (seconds on the X11). Land
                    // it between slides, not mid-slide or mid-click: wait for
                    // the physical mouse to quiet down, capped so a constantly
                    // moving mouse cannot starve the transition forever.
                    let executor = cx.background_executor().clone();
                    let started = std::time::Instant::now();
                    while mouse_is_busy(mouse_wait_from.unwrap_or(started), short_wait)
                        || started.elapsed() < std::time::Duration::from_secs(5)
                            && view.update(cx, |v: &mut Self, _| v.waits_for_window(&game_id, &profile)).unwrap_or(false)
                    {
                        executor.timer(std::time::Duration::from_millis(if short_wait { 30 } else { 100 })).await;
                    }
                }
                // The wait can outlive the transition that queued this
                // apply (game closed, focus moved on, restore superseded):
                // revalidate before writing anything. A stale apply is
                // dropped — inflight cleared and profiles resynced, which
                // runs the restore/orphan cleanup the write would have —
                // instead of landing the old profile on the device.
                let eligible = view.update(cx, |v: &mut Self, _| {
                    let connected = v.connected_devices().iter().any(|(k, _)| *k == key);
                    let wanted = if game_id.is_empty() {
                        crate::profiles::restores().get(&key).is_some()
                            && !v.profile_overrides.iter().any(|o| o.device == key)
                    } else {
                        v.in_force(&game_id, &profile)
                    };
                    connected && wanted && !crate::macro_runner::leaving()
                });
                if !matches!(eligible, Ok(true)) {
                    let _ = view.update(cx, |v: &mut Self, cx| {
                        v.profile_inflight.retain(|(g, d)| !(g == &game_id && d == &key));
                        v.pointer_speed_inflight.retain(|(g, d)| !(g == &game_id && d == &key));
                        v.resync_profiles(cx);
                    });
                    return;
                }
            }
            let mut applied_pointer_speed = false;
            let mut deferred_pointer_speed = false;
            let mut pointer_speed_err: Option<String> = None;
            let tartarus_keymap_idx = if is_tartarus {
                profile
                    .controls
                    .get(crate::tartarus::GAME_PROFILE_CONTROL_ID)
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
            } else {
                None
            };
            let tartarus_game_keymap: Option<Option<crate::tartarus::TartarusProfile>> = if is_tartarus {
                profile.controls.get(crate::tartarus::GAME_KEYMAP_CONTROL_ID).map(|v| {
                    if v.is_null() {
                        None
                    } else {
                        serde_json::from_value::<crate::tartarus::TartarusProfile>(v.clone()).ok()
                    }
                })
            } else {
                None
            };
            let result = if os_only {
                let speed = profile.pointer_speed.unwrap();
                let (allow_speed, suppressed_by_sibling) = if !overlay {
                    (true, false)
                } else {
                    view.update(cx, |v: &mut Self, _| {
                        let sibling = v.other_device_overrides_pointer_speed(&key);
                        if game_id.is_empty() {
                            let ok = crate::profiles::restores().get(&key).is_some()
                                && !v.profile_overrides.iter().any(|o| o.device == key);
                            (ok && !sibling, false)
                        } else {
                            let ok = v.in_force(&game_id, &profile);
                            (ok && !sibling, ok && sibling)
                        }
                    })
                    .unwrap_or((false, false))
                };
                if allow_speed {
                    match crate::pointer_speed::set(speed) {
                        Ok(_) => {
                            applied_pointer_speed = true;
                            Ok(Ok(serde_json::json!({})))
                        }
                        Err(err) => Ok(Err(err)),
                    }
                } else {
                    deferred_pointer_speed = suppressed_by_sibling;
                    Ok(Ok(serde_json::json!({})))
                }
            } else {
                let mut sent = profile.to_js();
                if stays {
                    sent["stayOnboard"] = serde_json::json!(true);
                }
                if is_tartarus {
                    if game_id.is_empty() && profile.lighting.is_some() {
                        // Always restore the latest persisted Overview lighting in case
                        // the user edited Overview lighting while a game was running.
                        if let Some(latest_desktop) = crate::tartarus::global().desktop_lighting() {
                            sent["lighting"] = latest_desktop;
                        }
                    }
                    if let Some(ctrls) = sent.get_mut("controls").and_then(|v| v.as_object_mut()) {
                        ctrls.remove(crate::tartarus::GAME_PROFILE_CONTROL_ID);
                        ctrls.remove(crate::tartarus::GAME_KEYMAP_CONTROL_ID);
                        if ctrls.is_empty() {
                            if let Some(obj) = sent.as_object_mut() {
                                obj.remove("controls");
                            }
                        }
                    }
                }
                let tartarus_has_hid = !is_tartarus
                    || profile.lighting.is_some()
                    || sent.get("controls").and_then(|c| c.as_object()).is_some_and(|m| !m.is_empty());
                if let Some(override_keymap) = tartarus_game_keymap {
                    match override_keymap {
                        Some(prof) => {
                            let count = prof.custom_count();
                            crate::tartarus::global().set_game_override(Some(prof));
                            crate::logging::log(&format!(
                                "[tartarus] activated game keymap for '{name}' ({count} custom binding(s))"
                            ));
                        }
                        None => {
                            crate::tartarus::global().set_game_override(None);
                            crate::logging::log("[tartarus] restored overview keymap after game closed");
                        }
                    }
                } else if let Some(idx) = tartarus_keymap_idx {
                    crate::tartarus::global().set_game_override(None);
                    crate::tartarus::global().select_profile(idx);
                    crate::logging::log(&format!(
                        "[tartarus] keymap profile -> Profile {} ({})",
                        idx + 1,
                        if game_id.is_empty() { "restored overview" } else { name.as_str() }
                    ));
                }
                let res = if tartarus_has_hid {
                    service.apply_profile(&key, sent).await
                } else {
                    Ok(Ok(serde_json::json!({})))
                };
                if stays && !matches!(res, Ok(Ok(_))) {
                    if let Ok(Ok(list)) = service.onboard_profiles(&key).await {
                        let _ = view.update(cx, |v: &mut Self, _| v.see_game_keys(&key, &list));
                    }
                }
                if matches!(res, Ok(Ok(_))) {
                    if let Some(speed) = profile.pointer_speed {
                        // Revalidate immediately before touching Windows' global
                        // pointer speed: focus may have changed or a sibling
                        // device may have taken ownership during the HID await.
                        let (allow_speed, suppressed_by_sibling) = if !overlay {
                            (true, false)
                        } else {
                            view.update(cx, |v: &mut Self, _| {
                                let sibling = v.other_device_overrides_pointer_speed(&key);
                                if game_id.is_empty() {
                                    let ok = crate::profiles::restores().get(&key).is_some()
                                        && !v.profile_overrides.iter().any(|o| o.device == key);
                                    (ok && !sibling, false)
                                } else {
                                    let ok = v.in_force(&game_id, &profile);
                                    (ok && !sibling, ok && sibling)
                                }
                            })
                            .unwrap_or((false, false))
                        };
                        if allow_speed {
                            if let Err(err) = crate::pointer_speed::set(speed) {
                                pointer_speed_err = Some(err);
                            } else {
                                applied_pointer_speed = true;
                            }
                        } else {
                            deferred_pointer_speed = suppressed_by_sibling;
                        }
                    }
                }
                res
            };
            let _ = view.update(cx, |v: &mut Self, cx| {
                if !overlay {
                    v.devices.writing = None;
                }
                v.profile_inflight.retain(|(g, d)| !(g == &game_id && d == &key));
                v.pointer_speed_inflight.retain(|(g, d)| !(g == &game_id && d == &key));
                let restoring = game_id.is_empty();
                let running = v.in_force(&game_id, &profile);
                let same = |x: &ProfileOverride| x.game_id == game_id && x.device == key;
                let taken = override_.as_ref().is_some_and(|o| v.profile_overrides.iter().any(|x| same(x) && !x.left_out && (o.buttons_only || !x.buttons_only)));
                let left_out = override_.as_ref().is_some_and(|o| o.left_out);
                let orphaned = override_.as_ref().is_some_and(|o| !running || o.again && !taken);
                let restored = restoring && matches!(result, Ok(Ok(_))) && pointer_speed_err.is_none();
                let mut claim_deferred_speed = false;
                let mut skip_read_back = os_only;
                match result {
                    Ok(Ok(applied)) => {
                        v.profile_failed.remove(&(game_id.clone(), key.clone()));
                        let skipped: Vec<&str> = applied.get("skipped").and_then(|s| s.as_array()).into_iter().flatten().filter_map(|s| s.as_str()).collect();
                        if !skipped.is_empty() {
                            crate::logging::log(&format!("[profiles] {name} on {key}: {}", skipped.join("; ")));
                        }
                        let refused = !skipped.is_empty() && override_.as_ref().is_none_or(|o| !o.again);
                        for (field, action) in [
                            ("dpi", "dpi"),
                            ("pollingRateHz", "pollingRate"),
                            ("liftOffDistance", "liftOff"),
                            ("gamingSurfaceMode", "surface"),
                        ] {
                            if let Some(value) = applied.get(field) {
                                v.patch_readout(&key, action, value, cx);
                                if let Some(y) = applied.get("dpiY").and_then(serde_json::Value::as_f64).filter(|_| action == "dpi") {
                                    v.patch_dpi_y(&key, y);
                                }
                                if override_.is_none() && !restoring {
                                    v.remember_host(&key, action, value);
                                }
                            }
                        }
                        let is_tartarus_tile = v.devices.tiles.iter().any(|t| t.key == key && t.is_tartarus());
                        if let Some(light) = applied.get("lighting") {
                            if is_tartarus_tile {
                                if restoring {
                                    v.patch_readout(&key, "lighting", light, cx);
                                    crate::logging::log(&format!(
                                        "[tartarus] restored overview lighting: {}",
                                        crate::tartarus::format_lighting_summary(light)
                                    ));
                                } else {
                                    // Keep Overview's readout & persisted desktop_lighting
                                    // completely untouched when applying a game profile!
                                    crate::logging::log(&format!(
                                        "[tartarus] applied game profile '{}' lighting: {}",
                                        name,
                                        crate::tartarus::format_lighting_summary(light)
                                    ));
                                }
                            } else {
                                v.patch_readout(&key, "lighting", light, cx);
                            }
                        }
                        if let Some(light) = profile.lighting.as_ref().filter(|_| override_.is_none() && !restoring && !is_tartarus_tile) {
                            v.remember_host(&key, "lighting", light);
                        }
                        if !os_only && is_tartarus_tile {
                            skip_read_back = true;
                            patch_applied_controls(v, &key, &applied);
                        }
                        // X11 (wired 0xfa55 / receiver 0xfa60): the apply's
                        // batched edit was ACK-confirmed by the device and
                        // JS returned every confirmed value, so patch the
                        // tile from them and skip the read-back below. That
                        // read-back is a full connect — on this receiver a
                        // second, multi-second configuration scan right
                        // after the write, i.e. input dead for seconds after
                        // every profile landing. Lighting profiles still
                        // read back: their values are confirmed separately
                        // and are not part of `applied`. Structural
                        // stage-count changes also read back: they add or
                        // remove stage rows, which patching the tile's
                        // existing controls cannot rebuild.
                        let all_recorded = profile.controls.keys().all(|id| {
                            applied
                                .get("controls")
                                .and_then(|c| c.as_object())
                                .is_some_and(|c| c.contains_key(id))
                        });
                        if !os_only
                            && (key == "1d57:fa55" || key == "1d57:fa60")
                            && profile.lighting.is_none()
                            && all_recorded
                            && !profile.controls.contains_key("perf.stageCount")
                        {
                            skip_read_back = true;
                            patch_applied_controls(v, &key, &applied);
                        }
                        if applied_pointer_speed && override_.is_some() {
                            v.demote_same_device_pointer_speed(&key);
                        }
                        // Only take over once the write is confirmed to have landed.
                        let landed = override_.is_some();
                        if let Some(mut o) = override_.filter(|o| running && !o.again && !taken) {
                            o.pointer_speed = applied_pointer_speed;
                            o.pending_pointer_speed = profile
                                .pointer_speed
                                .filter(|_| deferred_pointer_speed);
                            claim_deferred_speed = o.pending_pointer_speed.is_some()
                                && !v.profile_overrides.iter().any(|x| x.pointer_speed)
                                && v.pointer_speed_inflight.is_empty();
                            v.profile_overrides.retain(|x| !same(x));
                            v.profile_overrides.push(o);
                        }
                        if landed {
                            if applied.get("lightingKept").is_some() {
                                v.keep_lighting(&key);
                            }
                            v.game_buttons_landed(&key, &profile, cx);
                        }
                        if restoring {
                            v.game_buttons_restored(&key, cx);
                            let mut saved = crate::profiles::restores().remove(&key).unwrap_or_default();
                            let mut remaining = crate::profiles::GameProfile { unit: saved.unit.take(), ..Default::default() };
                            if !profile.live_settings() {
                                (remaining.dpi, remaining.dpi_y, remaining.polling, remaining.lod) = (saved.dpi, saved.dpi_y, saved.polling, saved.lod.take());
                            }
                            if pointer_speed_err.is_some() {
                                // HID fields were restored, but the OS pointer
                                // speed write failed — keep only the pointer-speed
                                // baseline so a subsequent sync can retry it.
                                remaining.pointer_speed = profile.pointer_speed;
                            }
                            if !profile.controls.contains_key(HOME_MODE) || v.lent_to_game.contains_key(&key) {
                                remaining.controls.extend(saved.controls.remove_entry(HOME_MODE));
                            } else if let Some(TileStatus::Connected(r)) = v.devices.tiles.iter_mut().find(|t| t.key == key).map(|t| &mut t.status) {
                                r.mode = Some("Onboard".into());
                            }
                            crate::profiles::set_restore(&key, remaining.is_meaningful().then_some(remaining));
                            v.forget_onboard(&key);
                        }
                        if let Some(err) = pointer_speed_err {
                            crate::logging::log(&format!(
                                "[profiles] couldn't set Windows pointer speed for {name} on {key}: {err}"
                            ));
                            v.announce(
                                crate::i18n::tf("Couldn't apply {name} profile", &[("name", &name)]),
                                true,
                                overlay,
                                cx,
                            );
                        } else if refused && overlay {
                            v.announce(crate::i18n::tf("Couldn't apply {name} profile", &[("name", &name)]), true, true, cx);
                        } else if refused {
                            v.apply_failed(&game_id, &name, &key, false, &skipped.join("; "), cx);
                        } else if let Some(text) = success.filter(|_| !(os_only && deferred_pointer_speed)) {
                            let kept = applied.get("lightingKept").is_some();
                            let text = match (kept, overlay) {
                                (true, true) => crate::i18n::tf("{name} profile applied, lighting unchanged", &[("name", &name)]),
                                (true, false) => format!("{text} {}", crate::i18n::t(LIGHTING_KEPT)),
                                _ => text,
                            };
                            v.announce(text, false, overlay, cx);
                        }
                        v.refresh_presence(cx);
                        cx.notify();
                    }
                    Ok(Err(error)) => v.apply_failed(&game_id, &name, &key, overlay, &error, cx),
                    Err(_) => v.apply_failed(&game_id, &name, &key, overlay, "device runtime stopped", cx),
                }
                if orphaned || restored || claim_deferred_speed || left_out || !overlay {
                    if key.starts_with("mock:") {
                        v.resync_profiles(cx);
                    } else if skip_read_back {
                        // No read-back follows to trigger the sync; do it
                        // now, as read_back's completion would have.
                        v.devices.sync_after_read.remove(&key);
                        v.resync_profiles(cx);
                    } else {
                        v.devices.sync_after_read.insert(key.clone());
                    }
                }
                if os_only {
                    // No HID settings were written, so skip device read-back.
                } else if skip_read_back {
                    // Invalidate any older pending read-back timer so it doesn't
                    // run a scan or compare against pre-apply expectations.
                    *v.devices.write_rounds.entry(key.clone()).or_default() += 1;
                    crate::logging::log(&format!(
                        "[profiles] {name} on {key}: confirmed values patched, skipping the X11 read-back scan"
                    ));
                } else {
                    v.read_back(&key, Vec::new(), cx);
                }
                v.next_write(cx);
            });
        })
        .detach();
    }

    /// Edits (and persists) one game's profile for one device.
    pub(super) fn edit_profile(&mut self, game_id: &str, device: &str, change: impl FnOnce(&mut crate::profiles::GameProfile), cx: &mut Context<Self>) {
        let mut profile = self.profile_for(game_id, device).unwrap_or_default();
        change(&mut profile);
        let heir = self.legacy_heir().as_deref() == Some(device);
        self.profiles.set(game_id, device, profile, heir);
        self.profiles.save();
        cx.notify();
    }

    /// The device the profile screen is editing: the one picked, else the first
    /// connected, else the first listed.
    pub(super) fn profile_target(&self) -> Option<usize> {
        let tiles = &self.devices.tiles;
        let place = |key: &String| tiles.iter().position(|t| &t.key == key);
        let off_the_cable = |key: &String| self.profile_twin.as_ref().filter(|(wired, _)| wired == key).and_then(|(_, wireless)| place(wireless));
        self.profile_device
            .as_ref()
            .and_then(|key| place(key).or_else(|| off_the_cable(key)))
            .or_else(|| tiles.iter().position(|t| matches!(t.status, TileStatus::Connected(_))))
            .map(|i| self.profile_cable(i).filter(|_| !self.profile_receiver).unwrap_or(i))
            .or(if tiles.is_empty() { None } else { Some(0) })
    }

    fn profile_cable(&self, i: usize) -> Option<usize> {
        let tiles = &self.devices.tiles;
        let seen = self.profile_units.get(&tiles[i].key);
        let same = |wired: &usize| seen.zip(super::mouse_twins::unit_id(&tiles[*wired])).is_none_or(|(a, b)| a == b);
        self.wired_twin(i).filter(same)
    }

    fn profile_choices(&self, game: &str) -> Vec<usize> {
        let target = self.profile_target();
        let saved = |i: usize| self.profile_for(game, &self.devices.tiles[i].key).is_some_and(|p| p.is_meaningful());
        (0..self.devices.tiles.len()).filter(|&i| self.profile_cable(i).is_none() || target == Some(i) || saved(i)).collect()
    }

    /// One game's device profile: renders the exact 1:1 Devices page UI for the
    /// selected device, saving every edit into the game's profile instead of
    /// writing live to hardware.
    pub(super) fn render_profile_editor(
        &self,
        game_id: &str,
        view_width: f32,
        view_height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = Hsla { a: 0.55, ..cx.theme().border };
        let name = self.game_name(game_id);
        let target = self.profile_target();
        let game = self.games.iter().find(|g| g.id == game_id);
        let custom = game.is_some_and(|g| g.custom);
        let art: AnyElement = if custom {
            match crate::games::custom::icon_path(game_id).filter(|p| p.is_file()) {
                Some(path) => img(path).size(px(44.)).rounded_md().flex_none().into_any_element(),
                None => div()
                    .size(px(44.))
                    .rounded_md()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(Hsla { a: 0.14, ..cx.theme().primary })
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().primary)
                    .child(game.map(|g| g.mark().to_string()).unwrap_or_else(|| "?".into()))
                    .into_any_element(),
            }
        } else {
            match game.and_then(crate::games::card_art_path) {
                Some(path) => img(path)
                    .w(px(44.))
                    .h(px(58.))
                    .rounded_md()
                    .object_fit(ObjectFit::Cover)
                    .flex_none()
                    .into_any_element(),
                None => div()
                    .w(px(44.))
                    .h(px(58.))
                    .rounded_md()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(Hsla { a: 0.14, ..cx.theme().primary })
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().primary)
                    .child(game.map(|g| g.mark().to_string()).unwrap_or_else(|| "?".into()))
                    .into_any_element(),
            }
        };

        let target_tile = target.and_then(|i| self.devices.tiles.get(i));
        let active_profile = target_tile
            .map(|t| self.profile_for(game_id, &t.key).unwrap_or_default())
            .unwrap_or_default();
        let program = custom
            .then(|| game.and_then(|g| g.executables.first().cloned()))
            .flatten()
            .filter(|s| !s.is_empty());
        let subtitle = match (program, active_profile.is_meaningful()) {
            (Some(exe), true) => format!("{exe} · {}", active_profile.describe()),
            (Some(exe), false) => exe,
            (None, true) => active_profile.describe(),
            (None, false) => crate::i18n::t("No overrides yet").to_string(),
        };

        let mut toolbar = h_flex()
            .gap_2p5()
            .items_center()
            .flex_none()
            .px_3()
            .py_1p5()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(cx.theme().sidebar);
        let mut has_toolbar = false;
        if let Some(tile) = target_tile {
            if matches!(tile.status, TileStatus::Connected(_)) {
                has_toolbar = true;
                let device = tile.key.clone();
                let (gid_auto, dev_auto) = (game_id.to_string(), device.clone());
                let (gid_apply, dev_apply, applying) = (game_id.to_string(), device.clone(), active_profile.clone());
                let (gid_clear, dev_clear) = (game_id.to_string(), device.clone());
                toolbar = toolbar
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Auto-apply")))
                            .child(
                                Switch::new("profile-auto")
                                    .checked(active_profile.auto_apply)
                                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                        let on = *on;
                                        this.edit_profile(&gid_auto, &dev_auto, |p| p.auto_apply = on, cx)
                                    })),
                            ),
                    )
                    .when(active_profile.auto_apply && crate::proc::knows_focus(), |row| {
                        let (gid, dev) = (game_id.to_string(), device.clone());
                        row.child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(crate::i18n::t("Only while in focus")))
                                .child(
                                    Switch::new("profile-focus-only")
                                        .checked(active_profile.focus_only)
                                        .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                            let on = *on;
                                            this.edit_profile(&gid, &dev, |p| p.focus_only = on, cx);
                                            this.sync_running_profiles(cx)
                                        })),
                                ),
                        )
                    })
                    .child(div().w(px(1.)).h(px(18.)).bg(border))
                    .child(
                        Button::new("profile-apply")
                            .primary()
                            .compact()
                            .label(crate::i18n::t("Apply now"))
                            .disabled(!active_profile.is_meaningful())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if applying.is_meaningful() {
                                    this.apply_profile(&gid_apply, &dev_apply, applying.clone(), false, cx);
                                }
                            })),
                    )
                    .when(active_profile.is_meaningful(), |row| {
                        row.child(
                            Button::new("profile-clear")
                                .compact()
                                .label(crate::i18n::t("Clear"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask_before_clearing_profile(&gid_clear, &dev_clear, cx);
                                })),
                        )
                    });
            }
        }
        if custom {
            has_toolbar = true;
            let gid_remove = game_id.to_string();
            toolbar = toolbar.child(
                Button::new("custom-remove")
                    .compact()
                    .label(crate::i18n::t("Remove"))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_before_removing_game(&gid_remove, cx))),
            );
        }

        let header = h_flex()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .min_w_0()
                    .child(
                        Button::new("profile-back")
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .tooltip(crate::i18n::t("Back to games"))
                            .accessibility_label(crate::i18n::t("Back to games"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.profile_editor = None;
                                cx.notify();
                            })),
                    )
                    .child(art)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(self.render_profile_title(game_id, name, cx))
                            .child(div().text_xs().text_color(muted).truncate().child(subtitle)),
                    ),
            )
            .when(has_toolbar, |row| row.child(toolbar));

        // Device picker: only shown when there are multiple devices to choose from.
        let choices = self.profile_choices(game_id);
        let picker: Option<AnyElement> = (choices.len() > 1).then(|| {
            let mut row = segmented(cx);
            for i in choices {
                let tile = &self.devices.tiles[i];
                let key = tile.key.clone();
                let has_profile = self.profiles.get(game_id, &tile.key).is_some_and(|p| p.is_meaningful());
                let label = match (tile.name.as_str(), tile.display_brand.as_str()) {
                    ("", "") => crate::i18n::t("Unknown device").to_string(),
                    ("", brand) => crate::i18n::tf("{brand} device", &[("brand", brand)]),
                    (name, _) => name.to_string(),
                };
                let receiver = self.profile_cable(i).is_some();
                let label = if receiver { format!("{label} ({})", crate::i18n::t("Receiver")) } else { label };
                row = row.child(self.chip(
                    format!("pf-device-{}", tile.key),
                    if has_profile { format!("{label} ●") } else { label },
                    target == Some(i),
                    cx,
                    move |this, cx| {
                        this.profile_device = Some(key.clone());
                        this.profile_receiver = receiver;
                        if let Some(t) = this.devices.tiles.iter().find(|t| t.key == key) {
                            if matches!(t.status, TileStatus::Idle | TileStatus::Failed(_)) {
                                this.connect_tile(&key, false, cx);
                            }
                        }
                        cx.notify();
                    },
                ));
            }
            h_flex().child(row).into_any_element()
        });

        let body: AnyElement = match target_tile {
            None => div()
                .text_sm()
                .text_color(muted)
                .child(crate::i18n::t("No device found. Connect a mouse and it will appear here."))
                .into_any_element(),
            Some(tile) => {
                let virtual_tile = tile_with_profile(tile, &active_profile);
                self.render_device_body(&virtual_tile, view_width, view_height, true, cx)
            }
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_4()
            .overflow_hidden()
            .child(header)
            .children(picker)
            .child(body)
            // The device body's button rows open their picker here too.
            .children(self.render_button_modal(cx))
            .children(self.render_macro_modal(cx))
            .into_any_element()
    }
}

const ONBOARD_BUTTON: &str = "logi.button.primary.";
const LIGHTING_KEPT: &str = "The lighting stays as it is, because changing it would switch off the buttons.";

pub(super) struct AppMacros {
    pub(super) all: BTreeMap<String, crate::macro_runner::Macros>,
    lent: BTreeMap<String, String>,
    keyed: BTreeMap<String, BTreeMap<usize, crate::macro_runner::TakeoverMacro>>,
    unheard: BTreeSet<(String, String)>,
}

#[derive(Default)]
pub(super) struct GameButtons {
    asked: BTreeSet<usize>,
    written: BTreeSet<usize>,
    set_by: BTreeSet<String>,
    sent_by: BTreeSet<String>,
}

#[derive(Default)]
struct StoredProfile {
    unit: Option<String>,
    sector: u32,
    link: &'static str,
    buttons: BTreeMap<String, serde_json::Value>,
    settings: BTreeMap<String, serde_json::Value>,
    keys: Vec<(Option<usize>, u8)>,
}

fn writes_fast(device: &str) -> bool {
    device.starts_with("046d:")
}

fn mouse_wait(short: bool) -> (Duration, Duration) {
    let (still, longest) = if short { (100, 400) } else { (600, 2500) };
    (Duration::from_millis(still), Duration::from_millis(longest))
}

fn mouse_is_busy(since: std::time::Instant, short: bool) -> bool {
    let (still, longest) = mouse_wait(short);
    since.elapsed() < longest && !crate::active_mouse::quiet_for(still)
}

fn focus_settle(leaves_profile: bool, enters_game: bool, reported: bool) -> Duration {
    match (reported, leaves_profile, enters_game) {
        (true, true, _) => LEAVE_SETTLE,
        (true, false, true) => ENTER_SETTLE,
        _ => FOCUS_SETTLE,
    }
}

fn is_setting(id: &str) -> bool {
    [STORED_DPI, STORED_RATE].contains(&id)
}

fn edits(value: &serde_json::Value) -> bool {
    ["dpi", "lod", "hz"].iter().any(|field| value.get(field).is_some())
}

fn home_sector(restore: &crate::profiles::GameProfile) -> Option<u32> {
    let stored = restore.controls.iter().filter(|(id, _)| is_setting(id) || id.starts_with(ONBOARD_BUTTON));
    stored.filter_map(|(_, old)| u32::try_from(old.get("sector")?.as_u64()?).ok()).next()
}

fn stored_profile(list: &crate::hid::OnboardProfiles, wired: bool, home: Option<u32>) -> StoredProfile {
    let Some(running) = list.profiles.iter().find(|p| p.is_current) else { return Default::default() };
    let own = list.profiles.iter().find(|p| Some(p.sector) == home).unwrap_or(running);
    let sector = own.sector;
    let mut settings = BTreeMap::new();
    let stages: Vec<_> = own.dpi_stages.iter().filter(|s| s["x"].as_i64().is_some_and(|x| x > 0)).collect();
    if !stages.is_empty() {
        let index = own.default_dpi_index.unwrap_or(0);
        settings.insert(STORED_DPI.to_string(), serde_json::json!({ "sector": sector, "stages": stages, "defaultIndex": index, "index": own.dpi_index }));
    }
    if own.report_rate_wired.is_some() || own.report_rate_wireless.is_some() {
        let rates = serde_json::json!({ "sector": sector, "reportRateWiredHz": own.report_rate_wired, "reportRateWirelessHz": own.report_rate_wireless });
        settings.insert(STORED_RATE.to_string(), rates);
    }
    let key = |a: &serde_json::Value| a.get("raw").and_then(triggers::key_in);
    let first = own.button_assignments.iter().enumerate().filter_map(|(n, a)| Some((Some(n), key(a)?)));
    let keys = first.chain(own.g_shift_assignments.iter().filter_map(|a| Some((None, key(a)?)))).collect();
    let link = if wired { "reportRateWiredHz" } else { "reportRateWirelessHz" };
    StoredProfile { unit: list.unit_id.clone(), sector, link, buttons: onboard_buttons(own), settings, keys }
}

fn store_settings(profile: &mut crate::profiles::GameProfile, stored: &StoredProfile, saved: &crate::profiles::GameProfile, again: bool) {
    let old = |id: &str| saved.controls.get(id).or_else(|| stored.settings.get(id)).cloned();
    if let Some(mut stages) = old(STORED_DPI).filter(|_| profile.dpi.is_some() || profile.lod.is_some()) {
        if let Some(dpi) = profile.dpi.take() {
            stages["dpi"] = serde_json::json!({ "x": dpi, "y": profile.dpi_y.take().unwrap_or(dpi) });
        }
        if let Some(lod) = profile.lod.take() {
            stages["lod"] = serde_json::json!(lod);
        }
        stages["again"] = serde_json::json!(again && saved.controls.contains_key(STORED_DPI));
        profile.controls.insert(STORED_DPI.into(), stages);
    }
    if let Some(mut rate) = old(STORED_RATE).filter(|_| profile.polling.is_some()) {
        rate["hz"] = serde_json::json!(profile.polling.take());
        rate["link"] = serde_json::json!(stored.link);
        profile.controls.insert(STORED_RATE.into(), rate);
    }
}

fn button_id(row: usize) -> String {
    format!("{ONBOARD_BUTTON}{row}")
}

fn key_command(key: u8) -> String {
    format!("Keyboard: {}", triggers::key_name(key))
}

fn keyed_in(profile: &crate::profiles::GameProfile, held: &triggers::GameKeys) -> BTreeSet<usize> {
    let sent = |row: usize| profile.controls.get(&button_id(row))?.get("command")?.as_str();
    held.iter().filter(|(row, key)| sent(**row) == Some(key_command(**key).as_str())).map(|(row, _)| *row).collect()
}

fn return_buttons<'a>(profile: &mut crate::profiles::GameProfile, restore: &crate::profiles::GameProfile, rows: impl IntoIterator<Item = &'a usize>) {
    for id in rows.into_iter().map(|row| button_id(*row)) {
        if let Some(old) = restore.controls.get(&id) {
            profile.controls.entry(id).or_insert_with(|| old.clone());
        }
    }
}

fn onboard_buttons(running: &crate::hid::OnboardProfile) -> BTreeMap<String, serde_json::Value> {
    running
        .button_assignments
        .iter()
        .enumerate()
        .filter_map(|(n, a)| Some((button_id(n), serde_json::json!({ "sector": running.sector, "raw": a.get("raw")?, "action": a.get("action") }))))
        .collect()
}

fn aim_buttons(profile: &mut crate::profiles::GameProfile, restore: &crate::profiles::GameProfile) {
    for (id, value) in profile.controls.iter_mut().filter(|(id, _)| id.starts_with(ONBOARD_BUTTON)) {
        if let Some(sector) = restore.controls.get(id).and_then(|old| old.get("sector")) {
            *value = serde_json::json!({ "sector": sector, "command": value });
        }
    }
}

pub(super) fn drop_covered_buttons<'a>(profile: &mut crate::profiles::GameProfile, rows: impl IntoIterator<Item = &'a usize>) {
    for row in rows {
        profile.controls.remove(&button_id(*row));
    }
}

#[cfg(test)]
mod tests {
    use super::{aim_buttons, drop_covered_buttons, focus_settle, keyed_in, mouse_wait, return_buttons, stored_profile, writes_fast, ArtRetryTracker, BTreeMap, BTreeSet, ENTER_SETTLE, FOCUS_SETTLE, LEAVE_SETTLE};
    use crate::games::Game;
    use serde_json::json;

    #[test]
    fn lighting_a_mouse_cannot_report_is_not_kept_for_after_the_game() {
        let mut spec: crate::hid::LightingSpec =
            serde_json::from_value(json!({ "zone": "Combined", "modes": ["Off", "Static", "Cycling"], "mode": null, "color": "#00ff00", "speed": 5000, "writeOnly": true })).unwrap();
        assert_eq!(super::snapshot_lighting(&spec), None);
        spec.mode = Some("Static".into());
        assert_eq!(super::snapshot_lighting(&spec), Some(json!({ "mode": "Static", "color": "#00ff00", "speed": 5000.0 })));
    }

    #[test]
    fn a_game_profile_made_while_the_light_is_off_does_not_keep_it_dark() {
        let spec: crate::hid::LightingSpec =
            serde_json::from_value(json!({ "modes": ["Off", "Static"], "mode": "Off", "brightness": 0, "brightnessLevels": [0, 50, 100] })).unwrap();
        let mut view = super::AppView::new();
        view.devices.tiles = vec![super::Tile::test_mouse("a", Some(spec))];
        for (saved, brightness) in [(json!({ "mode": "Static" }), None), (json!({ "mode": "Static", "brightness": 50 }), Some(50.0))] {
            let profile = crate::profiles::GameProfile { lighting: Some(saved), ..Default::default() };
            view.profiles.set("one", "a", profile.clone(), false);
            let super::TileStatus::Connected(r) = super::tile_with_profile(&view.devices.tiles[0], &profile).status else { unreachable!() };
            let shown = r.tabs.lighting.unwrap();
            assert_eq!((shown.mode.as_deref(), shown.brightness), (Some("Static"), brightness));
            assert_eq!(view.profile_light_edit("one", "a", &shown).brightness, brightness);
        }
        let super::TileStatus::Connected(r) = &view.devices.tiles[0].status else { unreachable!() };
        assert_eq!(view.profile_light_edit("two", "a", r.tabs.lighting.as_ref().unwrap()).brightness, None);
    }

    #[test]
    fn a_game_remembers_the_stored_record_of_each_button_and_its_profile() {
        let profile = |sector: u32, current: bool, raw: [u8; 4]| {
            json!({ "sector": sector, "enabled": true, "isCurrent": current, "buttonAssignments": [{ "action": "Macro", "raw": raw }, { "action": "Custom", "raw": [0x90, 0x12, 0, 0] }] })
        };
        let read = |current| serde_json::from_value(json!({ "profiles": [profile(1, false, [0, 6, 0, 0]), profile(2, current, [0, 7, 0, 0])] })).unwrap();
        let buttons = stored_profile(&read(true), false, None).buttons;
        assert_eq!(buttons["logi.button.primary.0"], json!({ "sector": 2, "raw": [0, 7, 0, 0], "action": "Macro" }));
        assert_eq!(buttons["logi.button.primary.1"], json!({ "sector": 2, "raw": [0x90, 0x12, 0, 0], "action": "Custom" }));
        assert!(stored_profile(&read(false), false, Some(1)).buttons.is_empty());
        let first = stored_profile(&read(true), false, Some(1));
        assert_eq!((first.sector, &first.buttons["logi.button.primary.0"]["raw"]), (1, &json!([0, 6, 0, 0])));
        assert_eq!(stored_profile(&read(true), false, Some(9)).sector, 2);
    }

    #[test]
    fn host_mode_macros_play_only_where_host_mode_was_chosen_and_a_games_macros_go_first() {
        let macros = |key: &str| -> crate::macro_runner::Macros { serde_json::from_value(json!({ "8": { "steps": [{ "key": key, "down": true, "delay": 0 }], "delays": "after" } })).unwrap() };
        let profile = |key: &str| crate::profiles::GameProfile { button_macros: macros(key), ..Default::default() };
        let mut view = view_with_a_mouse();
        view.profiles.set(crate::profiles::HOST_PROFILE, "046d:c54f", profile("A"), false);
        view.profiles.set("steam-1", "046d:c54f", profile("B"), false);
        let (none, chosen) = (Default::default(), ["046d:c54f".to_string()].into());
        assert!(view.app_macros(&none, &none).all.is_empty());
        assert_eq!(view.app_macros(&chosen, &none).all["046d:c54f"], macros("A"));
        view.games = vec![Game { running: true, ..discovered_game("steam-1", None, None) }];
        let on = view.app_macros(&none, &none);
        assert_eq!((&on.all["046d:c54f"], on.lent.get("046d:c54f").map(String::as_str)), (&macros("B"), Some("steam-1")));
        let on = view.app_macros(&chosen, &none);
        assert_eq!((&on.all["046d:c54f"], on.lent.len()), (&macros("B"), 0));
    }

    fn view_with_a_mouse() -> super::AppView {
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
            status: super::TileStatus::Idle,
        }];
        view
    }

    #[test]
    fn a_g502_x_keeps_a_forward_macro_on_the_forward_button_when_its_buttons_move_to_spare_keys() {
        let mut view = view_with_a_mouse();
        let none = BTreeSet::new();
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x10, 0x40]), false);
        assert_eq!(rows(&view.app_macros(&none, &none)), [4, 6]);
        view.devices.tiles[0].default_name = "G502 X PLUS".into();
        assert_eq!(rows(&view.app_macros(&none, &none)), [5, 6]);
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x20]), false);
        assert_eq!(rows(&view.app_macros(&none, &none)), [4]);
    }

    #[test]
    fn a_g502_x_stays_onboard_with_macros_on_back_and_forward_unless_the_game_lights_it() {
        let mut view = view_with_a_mouse();
        let none = BTreeSet::new();
        let on = |view: &super::AppView| {
            let on = view.app_macros(&none, &none);
            (rows(&on), on.all.len(), on.lent.len())
        };
        let (by_key, in_host) = ((vec![3, 5], 0, 0), (vec![], 1, 1));
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x08, 0x10]), false);
        assert_eq!(on(&view), in_host);
        view.devices.tiles[0].default_name = "G502 X LIGHTSPEED".into();
        assert_eq!(on(&view), by_key);
        view.profile_failed.insert(("a".into(), "046d:c54f".into()));
        assert_eq!(on(&view), in_host);
        view.profile_failed.clear();
        for (writable, expected) in [(true, &by_key), (false, &in_host)] {
            let status = json!({ "brand": "Logitech", "deviceMode": "Onboard", "onboardProfileFormat": { "supported": true, "writable": writable } });
            view.devices.tiles[0].status = super::TileStatus::Connected(super::DeviceReadout::from_status(&status, None, Default::default()));
            assert_eq!(&on(&view), expected);
        }
        view.devices.tiles[0].status = super::TileStatus::Idle;
        for (auto_apply, expected) in [(false, &by_key), (true, &in_host)] {
            let lit = crate::profiles::GameProfile { lighting: Some(json!({ "color": "#ff0000" })), auto_apply, ..game_with_macros(&[0x08, 0x10]) };
            view.profiles.set("a", "046d:c54f", lit, false);
            assert_eq!(&on(&view), expected);
        }
    }

    #[test]
    fn a_game_with_a_button_action_keeps_its_macros_off_host_mode_even_when_it_lights_the_mouse() {
        let mut view = view_with_a_mouse();
        let none = BTreeSet::new();
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        let with = |action: &str, auto_apply: bool| crate::profiles::GameProfile {
            controls: [(action.to_string(), json!("Middle click"))].into(),
            lighting: Some(json!({ "color": "#ff0000" })),
            auto_apply,
            ..game_with_macros(&[0x08, 0x10])
        };
        for (action, auto_apply, expected) in [
            ("logi.button.primary.7", true, vec![3, 4]),
            ("logi.button.primary.7", false, vec![]),
            ("logi.button.primary.3", true, vec![]),
            ("perf.motionSync", true, vec![]),
        ] {
            view.profiles.set("a", "046d:c54f", with(action, auto_apply), false);
            let on = view.app_macros(&none, &none);
            assert_eq!((rows(&on), on.lent.is_empty()), (expected.clone(), !expected.is_empty()), "{action} {auto_apply}");
        }
    }

    #[test]
    fn macros_the_mouse_cannot_play_in_host_mode_are_named() {
        let mut view = view_with_a_mouse();
        let (none, chosen) = (BTreeSet::new(), BTreeSet::from(["046d:c54f".to_string()]));
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        let unheard = |view: &super::AppView, hosts| view.app_macros(hosts, &none).unheard.into_iter().collect::<Vec<_>>();
        let named = vec![("046d:c54f".to_string(), "a".to_string())];
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x08, 0x40]), false);
        assert_eq!((unheard(&view, &none), unheard(&view, &chosen)), (vec![], named.clone()));
        let status = json!({ "brand": "Logitech", "deviceMode": "Host" });
        view.devices.tiles[0].status = super::TileStatus::Connected(super::DeviceReadout::from_status(&status, None, Default::default()));
        assert_eq!(unheard(&view, &none), named);
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x08, 0x10]), false);
        assert_eq!(unheard(&view, &chosen), []);
    }

    #[test]
    fn a_game_is_entered_fast_and_left_slowly() {
        assert_eq!(focus_settle(false, true, true), ENTER_SETTLE);
        assert_eq!(focus_settle(false, false, true), FOCUS_SETTLE);
        assert_eq!(focus_settle(true, false, true), LEAVE_SETTLE);
        assert_eq!(focus_settle(true, true, true), LEAVE_SETTLE);
        assert_eq!(focus_settle(true, false, false), FOCUS_SETTLE);
        assert_eq!(focus_settle(false, true, false), FOCUS_SETTLE);
    }

    #[test]
    fn only_logitech_mice_get_the_short_wait() {
        assert!(writes_fast("046d:c54f"));
        for slow in ["1d57:fa60", "1d57:fa55", "3367:1970", "1532:00b6", "3554:f510"] {
            assert!(!writes_fast(slow));
        }
        assert!(mouse_wait(true).1 < mouse_wait(false).0);
    }

    fn game_with_an_action(row: usize, focus_only: bool) -> crate::profiles::GameProfile {
        let controls = [(super::button_id(row), json!("Middle click"))].into();
        crate::profiles::GameProfile { controls, focus_only, auto_apply: true, ..Default::default() }
    }

    fn put_in(view: &mut super::AppView, mode: &str) {
        let status = json!({ "brand": "Logitech", "deviceMode": mode });
        view.devices.tiles[0].status = super::TileStatus::Connected(super::DeviceReadout::from_status(&status, None, Default::default()));
    }

    #[test]
    fn a_button_left_out_in_host_mode_is_still_owed_once_the_mouse_runs_its_own_profile() {
        let mut view = view_with_a_mouse();
        let profile = game_with_an_action(7, false);
        for (left_out, applied) in [(true, [true, false]), (false, [true, true])] {
            view.profile_overrides = vec![super::ProfileOverride {
                game_id: "a".into(),
                game_name: "a".into(),
                device: "046d:c54f".into(),
                pointer_speed: false,
                pending_pointer_speed: None,
                buttons_only: false,
                again: false,
                left_out,
            }];
            let seen = ["Host", "Onboard"].map(|mode| {
                put_in(&mut view, mode);
                view.applied("a", "046d:c54f", &profile)
            });
            assert_eq!(seen, applied);
        }
    }

    #[test]
    fn macros_wait_until_the_mouse_has_said_which_mode_it_is_in() {
        let mut view = view_with_a_mouse();
        let none = BTreeSet::new();
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x08, 0x40]), false);
        put_in(&mut view, "Host");
        let told = [(None, false), (Some(false), true), (Some(true), false)].map(|(answered, waits)| {
            view.mode_checked = answered.map(|a| ("046d:c54f".to_string(), a)).into_iter().collect();
            let macros = view.app_macros(&none, &none);
            (macros.all.is_empty() && macros.unheard.is_empty()) == waits
        });
        assert_eq!(told, [true; 3]);
    }

    #[test]
    fn a_button_is_only_wanted_while_its_game_counts() {
        let mut view = view_with_a_mouse();
        view.games = ["a", "b"].map(|id| Game { running: true, ..discovered_game(id, None, None) }).into();
        view.profiles.set("a", "046d:c54f", game_with_an_action(7, true), false);
        view.profiles.set("b", "046d:c54f", game_with_an_action(8, false), false);
        let wanted = |view: &super::AppView| view.wanted_controls("046d:c54f").into_iter().collect::<Vec<_>>();
        let in_background = if crate::proc::knows_focus() { vec![super::button_id(8)] } else { vec![super::button_id(7), super::button_id(8)] };
        assert_eq!(wanted(&view), in_background);
        view.focused_game = Some("a".into());
        assert_eq!(wanted(&view), [super::button_id(7), super::button_id(8)]);
    }

    #[test]
    fn a_command_replaces_the_macro_of_its_own_button_on_a_g502_x() {
        let mut view = view_with_a_mouse();
        let behind = |view: &super::AppView| [3, 4, 5, 6].map(|row| view.macro_behind("a", "046d:c54f", &format!("logi.button.primary.{row}")));
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x10]), false);
        assert_eq!(behind(&view), [None, Some(0x10), None, None]);
        view.devices.tiles[0].default_name = "G502 X PLUS".into();
        assert_eq!(behind(&view), [None, None, Some(0x10), None]);
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x20, 0x40]), false);
        assert_eq!(behind(&view), [None, Some(0x20), None, Some(0x40)]);
        assert_eq!(view.macro_behind("a", "046d:c54f", "perf.motionSync"), None);
    }

    fn game_with_macros(controls: &[u16]) -> crate::profiles::GameProfile {
        crate::profiles::GameProfile { button_macros: controls.iter().map(|c| (*c, Default::default())).collect(), ..Default::default() }
    }

    fn rows(on: &super::AppMacros) -> Vec<usize> {
        on.keyed.get("046d:c54f").into_iter().flat_map(|rows| rows.keys().copied()).collect()
    }

    #[test]
    fn a_macro_on_any_other_button_moves_all_of_the_games_macros_to_spare_keys() {
        let mut view = view_with_a_mouse();
        let (none, mouse) = (BTreeSet::new(), BTreeSet::from(["046d:c54f".to_string()]));
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }, Game { running: true, ..discovered_game("b", None, None) }];
        view.profiles.set("a", "046d:c54f", game_with_macros(&[0x08, 0x10]), false);
        let on = view.app_macros(&none, &none);
        assert_eq!((rows(&on), on.all["046d:c54f"].len(), on.lent.len()), (vec![], 2, 1));
        let on = view.app_macros(&none, &mouse);
        assert_eq!((rows(&on), on.all.len(), on.lent.len()), (vec![3, 4], 0, 0));
        view.profiles.set("b", "046d:c54f", game_with_macros(&[0x04, 0x400]), false);
        let on = view.app_macros(&none, &none);
        assert_eq!((rows(&on), on.all.len(), on.lent.len()), (vec![2, 3, 4, 10], 0, 0));
        let on = view.app_macros(&mouse, &mouse);
        assert_eq!((rows(&on), on.all["046d:c54f"].keys().copied().collect::<Vec<_>>()), (vec![], vec![0x08, 0x10]));
        view.profiles.set("b", "046d:c54f", game_with_macros(&[0xc3]), false);
        let on = view.app_macros(&none, &none);
        assert_eq!(on.all["046d:c54f"].keys().copied().collect::<Vec<_>>(), [0x08, 0x10, 0xc3]);
    }

    #[test]
    fn a_mouse_another_program_keeps_in_host_mode_stays_there_once_it_is_lent_to_a_game() {
        let mut view = view_with_a_mouse();
        let device = "046d:0000";
        view.devices.tiles[0].key = device.into();
        let status = json!({ "brand": "Logitech", "deviceMode": "Host" });
        view.devices.tiles[0].status = super::TileStatus::Connected(super::DeviceReadout::from_status(&status, None, Default::default()));
        view.games = vec![Game { running: true, ..discovered_game("a", None, None) }];
        view.profiles.set("a", device, game_with_macros(&[0x08, 0x40]), false);
        let none = BTreeSet::new();
        for _ in 0..2 {
            let on = view.app_macros(&none, &none);
            assert_eq!((on.keyed.len(), on.all[device].keys().copied().collect::<Vec<_>>(), on.lent.len()), (0, vec![0x08], 1));
            view.lent_to_game = on.lent;
        }
    }

    #[test]
    fn a_games_speed_is_stored_beside_its_keys_and_the_old_stages_are_kept() {
        let list = serde_json::from_value(json!({ "profiles": [{
            "sector": 2, "enabled": true, "isCurrent": true, "defaultDpiIndex": 1, "dpiIndex": 0, "reportRateWired": 1000, "reportRateWireless": 2000,
            "dpiStages": [{ "x": 800, "y": 800, "lod": 1 }, { "x": 1600, "y": 1600, "lod": 1 }, { "x": 0, "y": 0, "lod": 0 }],
            "buttonAssignments": [{ "raw": [0x80, 1, 0, 1] }, { "raw": [0x80, 2, 0, 0x69] }], "gShiftAssignments": [{ "raw": [0x80, 2, 1, 0x6a] }],
        }] }))
        .unwrap();
        let stored = stored_profile(&list, false, None);
        assert_eq!(stored.keys, [(Some(1), 0x69), (None, 0x6a)]);
        let rates = json!({ "sector": 2, "reportRateWiredHz": 1000, "reportRateWirelessHz": 2000 });
        assert_eq!(stored.settings[super::STORED_RATE], rates);
        let stages = json!([{ "x": 800, "y": 800, "lod": 1 }, { "x": 1600, "y": 1600, "lod": 1 }]);
        assert_eq!(stored.settings[super::STORED_DPI], json!({ "sector": 2, "stages": stages, "defaultIndex": 1, "index": 0 }));
        let mut profile = crate::profiles::GameProfile { dpi: Some(400.0), polling: Some(500), ..Default::default() };
        let none = crate::profiles::GameProfile::default();
        super::store_settings(&mut profile, &stored, &none, true);
        assert_eq!((profile.dpi, profile.polling), (None, None));
        let speed = json!({ "sector": 2, "stages": stages, "defaultIndex": 1, "index": 0, "dpi": { "x": 400.0, "y": 400.0 }, "again": false });
        assert_eq!(profile.controls[super::STORED_DPI], speed);
        assert_eq!(profile.controls[super::STORED_RATE], json!({ "sector": 2, "reportRateWiredHz": 1000, "reportRateWirelessHz": 2000, "hz": 500, "link": "reportRateWirelessHz" }));
        let original = json!({ "sector": 1, "stages": [{ "x": 3200, "y": 3200, "lod": 1 }], "defaultIndex": 0, "index": 0 });
        let saved = crate::profiles::GameProfile { controls: [(super::STORED_DPI.to_string(), original.clone())].into(), ..Default::default() };
        let mut second = crate::profiles::GameProfile { dpi: Some(400.0), polling: Some(500), ..Default::default() };
        super::store_settings(&mut second, &stored_profile(&list, true, None), &saved, true);
        assert_eq!((&second.controls[super::STORED_DPI]["stages"], &second.controls[super::STORED_DPI]["again"]), (&original["stages"], &json!(true)));
        assert_eq!(second.controls[super::STORED_RATE]["link"], "reportRateWiredHz");
        let mut asked = crate::profiles::GameProfile { dpi: Some(400.0), ..Default::default() };
        super::store_settings(&mut asked, &stored_profile(&list, true, None), &saved, false);
        assert_eq!(asked.controls[super::STORED_DPI]["again"], json!(false));
        assert_eq!((super::home_sector(&saved), super::home_sector(&none)), (Some(1), None));
        assert_eq!([&speed, &rates].map(super::edits), [true, false]);
        let mut unread = crate::profiles::GameProfile { dpi: Some(400.0), ..Default::default() };
        super::store_settings(&mut unread, &Default::default(), &none, false);
        assert_eq!((unread.dpi, unread.controls.len()), (Some(400.0), 0));
        let mut buttons = crate::profiles::GameProfile { dpi: Some(400.0), ..profile };
        assert_eq!(buttons.take_stored_buttons().controls.len(), 2);
        assert_eq!((buttons.dpi, buttons.controls.len()), (Some(400.0), 0));
    }

    #[test]
    fn a_borrowed_key_is_written_to_the_profile_its_button_came_from_and_the_old_button_returns() {
        let held = BTreeMap::from([(2, 0x68), (5, 0x69), (6, 0x6a)]);
        let mut profile = crate::profiles::GameProfile::default();
        for row in [2, 5] {
            profile.controls.insert(super::button_id(row), json!(super::key_command(held[&row])));
        }
        profile.controls.insert(super::button_id(7), json!("Back"));
        let old = |raw: [u8; 4]| json!({ "sector": 3, "raw": raw });
        let restore = crate::profiles::GameProfile {
            controls: [2, 5, 6, 7].map(|row| (super::button_id(row), old([0x80, 1, 0, row as u8]))).into(),
            ..Default::default()
        };
        aim_buttons(&mut profile, &restore);
        return_buttons(&mut profile, &restore, &[6, 7, 9]);
        assert_eq!(profile.controls[&super::button_id(2)], json!({ "sector": 3, "command": "Keyboard: F13" }));
        assert_eq!(profile.controls[&super::button_id(5)], json!({ "sector": 3, "command": "Keyboard: F14" }));
        assert_eq!(profile.controls[&super::button_id(6)], old([0x80, 1, 0, 6]));
        assert_eq!(profile.controls[&super::button_id(7)], json!({ "sector": 3, "command": "Back" }));
        assert!(!profile.controls.contains_key(&super::button_id(9)));
        assert_eq!(keyed_in(&profile, &held), BTreeSet::from([2, 5]));
    }

    #[test]
    fn other_device_pointer_speed_override_detects_active_and_inflight_siblings() {
        let mut view = super::AppView::new();
        view.profiles.set(
            "cs2",
            "dev-a",
            crate::profiles::GameProfile { pointer_speed: Some(6), ..Default::default() },
            false,
        );
        assert!(!view.other_device_overrides_pointer_speed("dev-b"));

        // Editing dev-a's saved profile to add `pointer_speed` does NOT make an
        // already-applied DPI-only override claim OS pointer-speed ownership.
        view.profile_overrides.push(super::ProfileOverride {
            game_id: "cs2".into(),
            game_name: "CS2".into(),
            device: "dev-a".into(),
            pointer_speed: false,
            pending_pointer_speed: None,

            buttons_only: false,

            again: false,
            left_out: false,
        });
        assert!(!view.other_device_overrides_pointer_speed("dev-b"));
        assert!(!view.device_owns_pointer_speed("dev-a"));

        // An applied override that actually wrote pointer speed protects it.
        view.profile_overrides[0].pointer_speed = true;
        assert!(view.other_device_overrides_pointer_speed("dev-b"));
        assert!(!view.other_device_overrides_pointer_speed("dev-a"));
        assert!(view.device_owns_pointer_speed("dev-a"));

        // A pending onboard-profile read (`profile_inflight` only, before baseline
        // capture) must NOT claim ownership and cause dev-b to drop the baseline.
        view.profile_overrides.clear();
        view.profile_inflight.push(("cs2".into(), "dev-a".into()));
        assert!(!view.other_device_overrides_pointer_speed("dev-b"));
        assert!(!view.device_owns_pointer_speed("dev-a"));

        // Once dev-a has persisted its baseline (`pointer_speed_inflight`), it
        // protects OS pointer speed from both sibling restores and same-device
        // DPI-only applies.
        view.pointer_speed_inflight.push(("cs2".into(), "dev-a".into()));
        assert!(view.other_device_overrides_pointer_speed("dev-b"));
        assert!(!view.other_device_overrides_pointer_speed("dev-a"));
        assert!(view.device_owns_pointer_speed("dev-a"));
    }

    #[test]
    fn deferred_pointer_speed_promotes_when_sibling_owner_departs() {
        let mut view = super::AppView::new();
        view.games = vec![
            Game { running: true, ..discovered_game("game-a", None, None) },
            Game { running: true, ..discovered_game("game-b", None, None) },
        ];
        view.profiles.set(
            "game-b",
            "dev-b",
            crate::profiles::GameProfile {
                pointer_speed: Some(14),
                auto_apply: true,
                focus_only: false,
                ..Default::default()
            },
            false,
        );
        view.profile_overrides.push(super::ProfileOverride {
            game_id: "game-a".into(),
            game_name: "Game A".into(),
            device: "dev-a".into(),
            pointer_speed: true,
            pending_pointer_speed: None,

            buttons_only: false,

            again: false,
            left_out: false,
        });
        view.profile_overrides.push(super::ProfileOverride {
            game_id: "game-b".into(),
            game_name: "Game B".into(),
            device: "dev-b".into(),
            pointer_speed: false,
            pending_pointer_speed: Some(14),

            buttons_only: false,

            again: false,
            left_out: false,
        });
        let running = vec!["game-a".to_string(), "game-b".to_string()];
        let devices = vec!["dev-a".to_string(), "dev-b".to_string()];

        // While dev-a still owns OS pointer speed, dev-b stays deferred.
        assert_eq!(view.next_deferred_pointer_speed(&running, &devices), None);

        // Once dev-a's override departs, dev-b is selected to claim pointer speed 14.
        view.profile_overrides.remove(0);
        assert_eq!(
            view.next_deferred_pointer_speed(&running, &devices),
            Some((0, "dev-b".to_string(), 14))
        );
    }

    #[test]
    fn same_device_superseded_pointer_speed_recovers_when_later_game_departs() {
        let mut view = super::AppView::new();
        view.games = vec![
            Game { running: true, ..discovered_game("game-1", None, None) },
            Game { running: true, ..discovered_game("game-2", None, None) },
        ];
        view.profiles.set(
            "game-1",
            "dev-a",
            crate::profiles::GameProfile {
                pointer_speed: Some(6),
                auto_apply: true,
                focus_only: false,
                ..Default::default()
            },
            false,
        );
        view.profiles.set(
            "game-2",
            "dev-a",
            crate::profiles::GameProfile {
                pointer_speed: Some(14),
                auto_apply: true,
                focus_only: false,
                ..Default::default()
            },
            false,
        );
        view.profile_overrides.push(super::ProfileOverride {
            game_id: "game-1".into(),
            game_name: "Game 1".into(),
            device: "dev-a".into(),
            pointer_speed: true,
            pending_pointer_speed: None,

            buttons_only: false,

            again: false,
            left_out: false,
        });

        // Game 2 lands on the same mouse: Game 1 is demoted to pending while Game 2 owns speed.
        view.demote_same_device_pointer_speed("dev-a");
        view.profile_overrides.push(super::ProfileOverride {
            game_id: "game-2".into(),
            game_name: "Game 2".into(),
            device: "dev-a".into(),
            pointer_speed: true,
            pending_pointer_speed: None,

            buttons_only: false,

            again: false,
            left_out: false,
        });
        assert!(!view.profile_overrides[0].pointer_speed);
        assert_eq!(view.profile_overrides[0].pending_pointer_speed, Some(6));

        let running = vec!["game-1".to_string(), "game-2".to_string()];
        let devices = vec!["dev-a".to_string()];
        // While Game 2 is active, Game 1 does not clobber it.
        assert_eq!(view.next_deferred_pointer_speed(&running, &devices), None);

        // Once Game 2 closes, Game 1 is promoted to reapply speed 6.
        view.profile_overrides.remove(1);
        assert_eq!(
            view.next_deferred_pointer_speed(&running, &devices),
            Some((0, "dev-a".to_string(), 6))
        );
    }

    #[test]
    fn a_button_the_games_macro_plays_on_is_not_written_to_the_mouse() {
        let mut profile: crate::profiles::GameProfile = serde_json::from_value(json!({
            "controls": { "logi.button.primary.3": "Back", "logi.button.primary.4": "Forward", "logi.button.primary.2": "Back" },
            "button_macros": { "8": { "steps": [{ "key": "A", "down": true, "delay": 0 }] } },
        }))
        .unwrap();
        drop_covered_buttons(&mut profile, &[3]);
        assert_eq!(profile.controls.keys().collect::<Vec<_>>(), ["logi.button.primary.2", "logi.button.primary.4"]);
        let restore = serde_json::from_value(json!({ "controls": { "logi.button.primary.2": { "sector": 3, "raw": [0, 6, 0, 0] }, "logi.button.primary.4": "Forward" } })).unwrap();
        aim_buttons(&mut profile, &restore);
        assert_eq!(profile.controls["logi.button.primary.2"], json!({ "sector": 3, "command": "Back" }));
        assert_eq!(profile.controls["logi.button.primary.4"], json!("Forward"));
    }
    use std::time::{Duration, Instant};

    fn discovered_game(id: &str, steam: Option<u32>, artwork: Option<&str>) -> Game {
        Game {
            id: id.into(),
            name: id.into(),
            artwork: artwork.map(str::to_string),
            steam_app_id: steam,
            epic_id: None,
            riot_id: None,
            executables: vec![],
            installed: true,
            running: false,
            custom: false,
            discovered: true,
            install_dir: None,
        }
    }

    #[test]
    fn art_retry_tracker_retries_failed_covers_after_cooldown_and_tracks_url_updates() {
        let mut tracker = ArtRetryTracker::default();
        let t0 = Instant::now();
        let steam_game = discovered_game("steam-100", Some(100), None);
        let mut epic_game = discovered_game("epic-foo", None, None);

        // Initial discovery selects Steam game (has CDN URL), skips Epic game (no art URL yet).
        let (tok1, due) = tracker.select_due(&[steam_game.clone(), epic_game.clone()], false, t0, |_| false);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "steam-100");

        // While in flight, it is not selected again.
        assert!(tracker.select_due(&[steam_game.clone()], true, t0 + Duration::from_secs(30), |_| false).1.is_empty());

        // Download failed offline.
        tracker.finish_batch(tok1, &due, t0 + Duration::from_secs(1), |_| false);

        // Before cooldown expires, neither periodic nor manual retries it.
        assert!(tracker.select_due(&[steam_game.clone()], false, t0 + Duration::from_secs(10), |_| false).1.is_empty());
        assert!(tracker.select_due(&[steam_game.clone()], true, t0 + Duration::from_secs(10), |_| false).1.is_empty());

        // Manual rescan after manual cooldown retries it.
        let (tok2, retry) = tracker.select_due(&[steam_game.clone()], true, t0 + Duration::from_secs(20), |_| false);
        assert_eq!(retry.len(), 1);
        tracker.finish_batch(tok2, &retry, t0 + Duration::from_secs(21), |_| false);

        // Auto retries stop after ART_MAX_AUTO_ATTEMPTS.
        let (tok3, retry2) = tracker.select_due(&[steam_game.clone()], false, t0 + Duration::from_secs(90), |_| false);
        assert_eq!(retry2.len(), 1);
        tracker.finish_batch(tok3, &retry2, t0 + Duration::from_secs(91), |_| false);
        assert!(tracker.select_due(&[steam_game.clone()], false, t0 + Duration::from_secs(200), |_| false).1.is_empty());

        // Once cached, even manual rescan skips it.
        assert!(tracker.select_due(&[steam_game.clone()], true, t0 + Duration::from_secs(300), |_| true).1.is_empty());

        // When Epic game gains an artwork URL later, it is immediately scheduled.
        epic_game.artwork = Some("https://cdn.epicgames.com/v1.jpg".into());
        let (tok4, epic_due) = tracker.select_due(&[epic_game.clone()], false, t0 + Duration::from_secs(300), |_| false);
        assert_eq!(epic_due.len(), 1);
        assert_eq!(epic_due[0].id, "epic-foo");
        tracker.finish_batch(tok4, &epic_due, t0 + Duration::from_secs(301), |_| true);

        // When its artwork URL changes to a new cover, the new URL is immediately scheduled.
        epic_game.artwork = Some("https://cdn.epicgames.com/v2.jpg".into());
        let (tok5, epic_v2) = tracker.select_due(&[epic_game.clone()], false, t0 + Duration::from_secs(302), |_| false);
        assert_eq!(epic_v2.len(), 1);
        assert_eq!(epic_v2[0].artwork.as_deref(), Some("https://cdn.epicgames.com/v2.jpg"));

        // Stale completion token must not clear a newer in-flight attempt.
        tracker.finish_batch(tok4, &epic_v2, t0 + Duration::from_secs(303), |_| false);
        assert!(tracker.select_due(&[epic_game], true, t0 + Duration::from_secs(400), |_| false).1.is_empty());
        let _ = tok5;
    }

    #[test]
    fn a_game_profile_stays_with_its_mouse_while_it_sleeps() {
        use super::{AppView, Page, Tile, TileStatus};
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None), Tile::test_mouse("b", None)];
        view.page = Page::Games;
        view.profile_editor = Some("one".into());
        view.devices.tiles[0].status = TileStatus::Idle;
        view.devices.tiles[1].status = TileStatus::Idle;
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (0, None));
        view.devices.tiles[1] = Tile::test_mouse("b", None);
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (1, Some("b")));
        view.devices.tiles[0] = Tile::test_mouse("a", None);
        view.devices.tiles[1].status = TileStatus::Idle;
        view.follow_profile_target();
        assert_eq!(view.editing_profile(), Some(("one".into(), "b".into())));
        view.devices.tiles.remove(1);
        view.follow_profile_target();
        assert_eq!(view.editing_profile(), Some(("one".into(), "a".into())));
    }

    #[test]
    fn a_game_profile_follows_its_mouse_onto_the_cable() {
        use super::{AppView, Tile, TileStatus};
        let mut view = AppView::new();
        let mut wired = Tile::test_mouse("wired", None);
        let TileStatus::Connected(r) = &mut wired.status else { unreachable!() };
        (r.unit_id, r.connection) = (Some("1".into()), Some("Wired".into()));
        view.devices.tiles = vec![Tile::test_mouse("other", None), Tile::test_mouse("receiver", None), wired];
        view.devices.tiles[0].default_name = "Other".into();
        view.profile_device = Some("receiver".into());
        assert_eq!(view.profile_target(), Some(1));
        view.devices.tiles[1].status = TileStatus::Idle;
        assert_eq!(view.profile_target(), Some(2));
        view.devices.tiles[1] = Tile::test_mouse("receiver", None);
        let TileStatus::Connected(r) = &mut view.devices.tiles[1].status else { unreachable!() };
        r.unit_id = Some("1".into());
        assert_eq!(view.profile_target(), Some(2));
        view.profile_device = Some("wired".into());
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (2, Some("wired")));
        let mut wired = view.devices.tiles.remove(2);
        assert_eq!(view.profile_target(), Some(1));
        wired.status = TileStatus::Idle;
        view.devices.tiles.push(wired);
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 2);
        view.devices.tiles.remove(2);
        assert_eq!(view.profile_target(), Some(1));
    }

    #[test]
    fn a_profile_saved_for_the_receiver_stays_reachable_on_the_cable() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some("1".into()), Some(link.into()));
            tile
        };
        let mut view = AppView::new();
        view.devices.tiles = vec![mouse("receiver", "Wireless"), mouse("wired", "Wired")];
        assert_eq!(view.profile_choices("one"), [1]);
        let profile = crate::profiles::GameProfile { dpi: Some(1600.0), ..Default::default() };
        view.profiles.set("one", "receiver", profile, false);
        assert_eq!(view.profile_choices("one"), [0, 1]);
        (view.profile_device, view.profile_receiver) = (Some("receiver".into()), true);
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 0);
        let wired = view.devices.tiles.remove(1);
        view.follow_profile_target();
        view.devices.tiles.push(wired);
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 1);
    }

    #[test]
    fn a_second_mouse_of_the_same_model_does_not_take_over_a_game_profile() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, unit: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some(unit.into()), Some(link.into()));
            tile
        };
        let mut view = AppView::new();
        view.devices.tiles = vec![mouse("one", "1", "Wired"), mouse("two", "2", "Wireless")];
        view.devices.tiles[1].status = TileStatus::Idle;
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 0);
        view.devices.tiles[1] = mouse("two", "2", "Wireless");
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_twin.as_ref()), (0, None));
    }

    #[test]
    fn a_sleeping_mouse_is_not_swapped_for_another_one_of_its_model() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, unit: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some(unit.into()), Some(link.into()));
            tile
        };
        for (wired_unit, shown) in [("1", 1), ("2", 0)] {
            let mut view = AppView::new();
            view.devices.tiles = vec![mouse("wired", wired_unit, "Wired"), mouse("receiver", "2", "Wireless")];
            view.profile_device = Some("receiver".into());
            if wired_unit == "2" {
                let wired = view.devices.tiles.remove(0);
                view.follow_profile_target();
                view.devices.tiles.insert(0, wired);
            } else {
                view.follow_profile_target();
            }
            view.devices.tiles[1].status = TileStatus::Failed("asleep".into());
            view.follow_profile_target();
            assert_eq!(view.devices.selected, shown);
        }
    }

    #[test]
    fn a_mouse_that_was_gone_for_a_while_is_still_told_apart_from_its_double() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, unit: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some(unit.into()), Some(link.into()));
            tile
        };
        let mut view = AppView::new();
        view.devices.tiles = vec![mouse("wired", "1", "Wired"), mouse("receiver", "2", "Wireless")];
        view.profile_device = Some("receiver".into());
        view.follow_profile_target();
        let mut receiver = view.devices.tiles.remove(1);
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 0);
        receiver.status = TileStatus::Idle;
        view.devices.tiles.push(receiver);
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 1);
    }

    #[test]
    fn a_sleeping_double_of_the_wired_mouse_keeps_its_own_place() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, unit: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some(unit.into()), Some(link.into()));
            tile
        };
        for (unit, choices) in [("2", vec![0, 1, 2]), ("1", vec![1, 2])] {
            let mut view = AppView::new();
            view.devices.tiles = vec![mouse("receiver", unit, "Wireless"), mouse("wired", "1", "Wired"), Tile::test_mouse("other", None)];
            view.devices.tiles[2].default_name = "Other".into();
            view.profile_device = Some("wired".into());
            view.follow_profile_target();
            view.devices.tiles[0].status = TileStatus::Idle;
            view.follow_profile_target();
            assert_eq!(view.profile_choices("game"), choices);
            view.devices.tiles.remove(1);
            assert_eq!(view.profile_target(), Some(if unit == "1" { 0 } else { 1 }));
        }
    }

    #[test]
    fn a_game_profile_finds_its_mouse_again_when_the_receiver_comes_back_later() {
        use super::{AppView, Tile, TileStatus};
        let mouse = |key: &str, link: &str| {
            let mut tile = Tile::test_mouse(key, None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.unit_id, r.connection) = (Some("1".into()), Some(link.into()));
            tile
        };
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("other", None), mouse("wired", "Wired"), mouse("receiver", "Wireless")];
        view.devices.tiles[0].default_name = "Other".into();
        view.profile_device = Some("wired".into());
        view.follow_profile_target();
        view.devices.tiles.remove(2);
        view.follow_profile_target();
        view.devices.tiles.remove(1);
        view.devices.tiles.push(mouse("receiver", "Wireless"));
        view.follow_profile_target();
        assert_eq!(view.devices.selected, 1);
    }

    #[test]
    fn a_picked_mouse_is_remembered_while_it_is_unplugged() {
        use super::{AppView, Tile, TileStatus};
        let mut view = AppView::new();
        let mut wired = Tile::test_mouse("wired", None);
        let TileStatus::Connected(r) = &mut wired.status else { unreachable!() };
        (r.unit_id, r.connection) = (Some("1".into()), Some("Wired".into()));
        let mut receiver = Tile::test_mouse("receiver", None);
        receiver.status = TileStatus::Idle;
        view.devices.tiles = vec![wired, receiver];
        view.profile_device = Some("picked".into());
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (0, Some("picked")));
        view.devices.tiles.push(Tile::test_mouse("picked", None));
        assert_eq!(view.profile_target(), Some(2));
    }

    #[test]
    fn a_game_profile_does_not_settle_on_a_keyboard() {
        use super::{AppView, Tile, TileStatus};
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("mouse", None), Tile::test_mouse("keyboard", None)];
        view.devices.tiles[1].keyboard = true;
        view.devices.tiles[0].status = TileStatus::Connecting;
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (1, None));
        view.devices.tiles[0] = Tile::test_mouse("mouse", None);
        view.follow_profile_target();
        assert_eq!((view.devices.selected, view.profile_device.as_deref()), (0, Some("mouse")));
    }

    #[test]
    fn a_plugged_in_mouse_is_connected_for_its_game_profile() {
        use super::{AppView, Page, Tile, TileStatus};
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None), Tile::test_mouse("b", None)];
        view.profile_device = Some("a".into());
        view.profile_editor = Some("one".into());
        view.devices.tiles[0].status = TileStatus::Idle;
        assert_eq!(view.idle_profile_mouse(), None);
        view.page = Page::Games;
        assert_eq!(view.idle_profile_mouse().as_deref(), Some("a"));
        view.devices.tiles[0].status = TileStatus::Failed("asleep".into());
        assert_eq!(view.idle_profile_mouse(), None);
    }

    #[test]
    fn one_dpi_in_a_game_profile_counts_for_both_axes() {
        use super::{tile_with_profile, Tile, TileStatus};
        let shown = |own_y: Option<f64>, dpi_y: Option<f64>| {
            let mut tile = Tile::test_mouse("a", None);
            let TileStatus::Connected(r) = &mut tile.status else { unreachable!() };
            (r.dpi, r.dpi_y) = (Some(800.0), own_y);
            let profile = crate::profiles::GameProfile { dpi: Some(400.0), dpi_y, ..Default::default() };
            let TileStatus::Connected(r) = tile_with_profile(&tile, &profile).status else { unreachable!() };
            (r.dpi, r.dpi_y)
        };
        assert_eq!(shown(Some(1600.0), None), (Some(400.0), Some(400.0)));
        assert_eq!(shown(Some(1600.0), Some(900.0)), (Some(400.0), Some(900.0)));
        assert_eq!(shown(None, None), (Some(400.0), None));
    }

    #[test]
    fn slider_positions_stay_with_their_game() {
        use super::{AppView, Page, Tile};
        let mut view = AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", None)];
        view.page = Page::Games;
        view.profile_editor = Some("one".into());
        view.drop_old_sliders();
        view.slider_live.insert("a/x".into(), 7.0);
        view.drop_old_sliders();
        assert_eq!(view.slider_live.len(), 1);
        view.profile_editor = Some("two".into());
        view.drop_old_sliders();
        assert!(view.slider_live.is_empty());
        view.slider_live.insert("a/x".into(), 7.0);
        view.page = Page::Overview;
        view.devices.open = Some("a".into());
        view.drop_old_sliders();
        assert!(view.slider_live.is_empty());
    }
}
