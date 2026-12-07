//! Lifetime-bound background detection. Process and install scans have separate
//! owners so launcher I/O cannot delay the two-second running-game poll.

use crate::activity::ACTIVITY;
use crate::app::AppView;
use crate::games::{self, Game};
use gpui_kit::{Context, Task};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

const PROCESS_INTERVAL: Duration = Duration::from_secs(2);
const INSTALL_INTERVAL: Duration = Duration::from_secs(10);
const PROCESS_INTERVAL_INACTIVE: Duration = Duration::from_secs(2);

/// Dropping the view drops these tasks, including any awaited background task.
/// The foreground callbacks capture only the weak entity supplied by GPUI.
pub(crate) struct GameWatcher {
    _processes: Task<()>,
    _installations: Task<()>,
}

impl GameWatcher {
    /// Watches `catalog`, taking its installed and running flags as already known.
    pub(crate) fn start(catalog: Vec<Game>, cx: &Context<AppView>) -> Self {
        let installable = catalog.clone();
        let processes = cx.spawn(async move |view, cx| {
            let mut tracker = cx
                .background_executor()
                .spawn(async move { RunningTracker::new(catalog, cfg!(target_os = "macos")) })
                .await;
            loop {
                let started = Instant::now();
                let (updated, changes) = cx
                    .background_executor()
                    .spawn(async move {
                        let changes = tracker.poll();
                        (tracker, changes)
                    })
                    .await;
                tracker = updated;
                // No transition, no reason to schedule work on the main
                // thread; the weak handle still tells us if the view is gone.
                if changes.is_empty() {
                    if view.upgrade().is_none() {
                        break;
                    }
                } else if view
                    .update(cx, |view, cx| view.apply_game_updates(&changes, cx))
                    .is_err()
                {
                    break;
                }
                let elapsed = started.elapsed();
                ACTIVITY
                    .sleep(
                        cx.background_executor(),
                        PROCESS_INTERVAL.saturating_sub(elapsed),
                        PROCESS_INTERVAL_INACTIVE.saturating_sub(elapsed),
                    )
                    .await;
            }
        });
        let installations = cx.spawn(async move |view, cx| {
            let mut tracker = cx
                .background_executor()
                .spawn(async move { InstallationTracker::new(installable) })
                .await;
            loop {
                // Installed badges are UI-only (RunningTracker handles profile
                // switching independently), so pause completely while hidden in
                // the tray and refresh as soon as the window becomes active.
                ACTIVITY.wait_until_active().await;
                let started = Instant::now();
                let (updated, scanned) = cx
                    .background_executor()
                    .spawn(async move {
                        let scanned = tracker.poll();
                        (tracker, scanned)
                    })
                    .await;
                tracker = updated;
                // Reconcile against the view's *current* state, not a private
                // delta baseline: a manual rescan may have changed installed
                // flags since this tracker last looked. Unchanged values are
                // no-ops in `apply_game_updates`, so this only corrects drift.
                if scanned.is_empty() {
                    if view.upgrade().is_none() {
                        break;
                    }
                } else if view
                    .update(cx, |view, cx| view.apply_game_updates(&scanned, cx))
                    .is_err()
                {
                    break;
                }
                let elapsed = started.elapsed();
                cx.background_executor()
                    .timer(INSTALL_INTERVAL.saturating_sub(elapsed))
                    .await;
            }
        });
        Self {
            _processes: processes,
            _installations: installations,
        }
    }
}

/// Each detector owns only its status field; neither replaces catalog entries.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GameUpdate {
    pub(crate) id: String,
    pub(crate) installed: Option<bool>,
    pub(crate) running: Option<bool>,
}

pub(crate) fn apply_updates(catalog: &mut [Game], updates: &[GameUpdate]) -> bool {
    let mut changed = false;
    for update in updates {
        let Some(game) = catalog.iter_mut().find(|game| game.id == update.id) else {
            continue;
        };
        if let Some(installed) = update.installed {
            changed |= game.installed != installed;
            game.installed = installed;
        }
        if let Some(running) = update.running {
            changed |= game.running != running;
            game.running = running;
        }
    }
    changed
}

/// One-off install scan for the Games page's Rescan button. Blocking (reads
/// launcher manifests and the registry), so callers must run it off the UI
/// thread. The returned updates carry only `installed`, leaving the running
/// state to the two-second process tracker.
pub(crate) fn scan_installed(catalog: &[Game]) -> Vec<GameUpdate> {
    let mut scanned = catalog.to_vec();
    games::mark_installed(&mut scanned);
    install_updates(catalog, &scanned)
}

fn install_updates(previous: &[Game], scanned: &[Game]) -> Vec<GameUpdate> {
    previous
        .iter()
        .zip(scanned)
        .filter_map(|(before, after)| {
            (before.installed != after.installed).then(|| GameUpdate {
                id: before.id.clone(),
                installed: Some(after.installed),
                running: None,
            })
        })
        .collect()
}

struct RunningTracker {
    system: System,
    matches: ProcessMatches,
}

impl RunningTracker {
    fn new(catalog: Vec<Game>, macos: bool) -> Self {
        Self {
            system: System::new(),
            matches: ProcessMatches::new(catalog, macos),
        }
    }

    fn poll(&mut self) -> Vec<GameUpdate> {
        // Retain System and refresh executable identity, not CPU, memory or
        // Linux threads. On Linux the command line is re-read every poll: it is
        // where a Proton/Wine game's own .exe shows up (see below), and Wine
        // rewrites argv in place after its preloader starts, so a value cached
        // during the loader phase would hide the game for the whole session.
        let mut refresh = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_exe(UpdateKind::OnlyIfNotSet);
        #[cfg(target_os = "linux")]
        {
            refresh = refresh.with_cmd(UpdateKind::Always);
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            refresh,
        );
        self.matches.begin_poll();
        for process in self.system.processes().values() {
            if matches!(
                process.status(),
                ProcessStatus::Zombie | ProcessStatus::Dead
            ) {
                continue;
            }
            // An executable path is authoritative when available. This also
            // avoids macOS's truncated process names for long game executables.
            let name = process
                .exe()
                .and_then(|path| path.file_name())
                .unwrap_or_else(|| process.name());
            if let Some(name) = name.to_str() {
                self.matches.observe(name);
            }
            // A Proton/Wine game's executable is Wine's preloader, so its own
            // .exe is only in argv[0] (a Windows path, e.g. Z:\...\deadlock.exe)
            // and in `comm`, which Linux cuts to 15 bytes.
            #[cfg(target_os = "linux")]
            for name in [Some(process.name()), process.cmd().first().map(|arg| arg.as_os_str())]
                .into_iter()
                .flatten()
            {
                if let Some(name) = name.to_str() {
                    self.matches.observe(name);
                }
            }
        }
        self.matches.finish_poll()
    }
}

struct ProcessMatches {
    game_ids: Vec<String>,
    executables: HashMap<String, Vec<usize>>,
    running: Vec<bool>,
    next_running: Vec<bool>,
    name_buffer: String,
}

impl ProcessMatches {
    fn new(catalog: Vec<Game>, macos: bool) -> Self {
        let mut executables: HashMap<String, Vec<usize>> = HashMap::new();
        let mut game_ids = Vec::with_capacity(catalog.len());
        let running: Vec<bool> = catalog.iter().map(|game| game.running).collect();
        for (index, game) in catalog.into_iter().enumerate() {
            for executable in game.executables {
                let name = executable_basename(&executable).to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if macos {
                    if let Some(native) = name.strip_suffix(".exe") {
                        executables
                            .entry(native.to_owned())
                            .or_default()
                            .push(index);
                    }
                }
                executables.entry(name).or_default().push(index);
            }
            // The macOS in-game executable inside the League/TFT .app bundle
            // has no spaces. Do not match LeagueClient/RiotClient helpers.
            if macos && game.id == "league-of-legends" {
                executables
                    .entry("leagueoflegends".into())
                    .or_default()
                    .push(index);
            }
            game_ids.push(game.id);
        }
        let count = game_ids.len();
        Self {
            game_ids,
            executables,
            running,
            next_running: vec![false; count],
            name_buffer: String::new(),
        }
    }

    fn begin_poll(&mut self) {
        self.next_running.fill(false);
    }

    fn observe(&mut self, name: &str) {
        // Reuse one buffer rather than allocating for every system process.
        self.name_buffer.clear();
        self.name_buffer.push_str(executable_basename(name));
        self.name_buffer.make_ascii_lowercase();
        if let Some(indices) = self.executables.get(self.name_buffer.as_str()) {
            for &index in indices {
                self.next_running[index] = true;
            }
        }
    }

    fn finish_poll(&mut self) -> Vec<GameUpdate> {
        let mut changes = Vec::new();
        for (index, (previous, running)) in
            self.running.iter_mut().zip(&self.next_running).enumerate()
        {
            if *previous != *running {
                changes.push(GameUpdate {
                    id: self.game_ids[index].clone(),
                    installed: None,
                    running: Some(*running),
                });
                *previous = *running;
            }
        }
        changes
    }
}

fn executable_basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

struct InstallationTracker {
    catalog: Vec<Game>,
}

impl InstallationTracker {
    fn new(catalog: Vec<Game>) -> Self {
        Self { catalog }
    }

    fn poll(&mut self) -> Vec<GameUpdate> {
        games::mark_installed(&mut self.catalog);
        self.state_updates()
    }

    /// Every game's current installed state, not just transitions. The view
    /// applies this against its own flags, so a manual rescan cannot leave a
    /// stale value that this tracker's private baseline would never correct.
    fn state_updates(&self) -> Vec<GameUpdate> {
        self.catalog
            .iter()
            .map(|game| GameUpdate {
                id: game.id.clone(),
                installed: Some(game.installed),
                running: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str, executable: &str) -> Game {
        Game {
            id: id.into(),
            name: format!("Name {id}"),
            artwork: Some(format!("https://example.com/{id}.jpg")),
            steam_app_id: None,
            epic_id: None,
            riot_id: None,
            executables: vec![executable.into()],
            installed: false,
            running: false,
            custom: false,
        }
    }

    fn poll(matcher: &mut ProcessMatches, names: &[&str]) -> Vec<GameUpdate> {
        matcher.begin_poll();
        for name in names {
            matcher.observe(name);
        }
        matcher.finish_poll()
    }

    #[test]
    fn windows_matches_exact_case_insensitive_basenames_only() {
        let mut matcher = ProcessMatches::new(vec![game("valorant", "VALORANT.exe")], false);
        assert!(poll(
            &mut matcher,
            &["valorant", "VALORANT.exe.helper", "ValorantHelper.exe"]
        )
        .is_empty());
        assert_eq!(
            poll(&mut matcher, &[r"C:\\Riot Games\\VALORANT\\valorant.EXE"]),
            vec![GameUpdate {
                id: "valorant".into(),
                installed: None,
                running: Some(true),
            }]
        );
        assert!(poll(&mut matcher, &["VALORANT.EXE"]).is_empty());
    }

    #[test]
    fn macos_matches_native_exe_equivalents_and_league_game_not_clients() {
        let mut matcher = ProcessMatches::new(
            vec![game("league-of-legends", "League of Legends.exe")],
            true,
        );
        for helper in [
            "LeagueClient",
            "LeagueClientUx",
            "RiotClientServices",
            "LeagueofLegends Helper",
        ] {
            assert!(poll(&mut matcher, &[helper]).is_empty());
        }
        assert_eq!(
            poll(&mut matcher, &["/Applications/League of Legends.app/Contents/LoL/Game/League of Legends.app/Contents/MacOS/LeagueofLegends"])[0].running,
            Some(true)
        );
        assert!(poll(&mut matcher, &["League of Legends"]).is_empty());
        assert!(poll(&mut matcher, &["LEAGUE OF LEGENDS.EXE"]).is_empty());
        assert_eq!(
            poll(&mut matcher, &["LeagueClient"])[0].running,
            Some(false)
        );
    }

    #[test]
    fn running_lifecycle_notifies_only_transitions_and_survives_one_process_exit() {
        let mut matcher = ProcessMatches::new(vec![game("cs2", "cs2.exe")], true);
        let mut catalog = vec![game("cs2", "cs2.exe")];
        assert!(poll(&mut matcher, &[]).is_empty());
        assert!(apply_updates(
            &mut catalog,
            &poll(&mut matcher, &["cs2", "CS2.EXE"])
        ));
        assert!(catalog[0].running);
        assert!(!catalog[0].installed);
        assert!(poll(&mut matcher, &["cs2.exe"]).is_empty());
        assert!(apply_updates(&mut catalog, &poll(&mut matcher, &[])));
        assert!(!catalog[0].running);
        assert!(poll(&mut matcher, &[]).is_empty());
        assert!(apply_updates(&mut catalog, &poll(&mut matcher, &["cs2"])));
    }

    #[test]
    fn linux_executable_names_cover_proton_deadlock_and_native_cs2() {
        let mut matcher = ProcessMatches::new(vec![game("deadlock", "deadlock.exe")], false);
        assert_eq!(
            poll(&mut matcher, &["wine64-preloader", r"Z:\run\media\games\Deadlock\game\bin\win64\deadlock.exe"]),
            vec![GameUpdate {
                id: "deadlock".into(),
                installed: None,
                running: Some(true),
            }]
        );
        let mut matcher = ProcessMatches::new(vec![game("counter-strike-2", "cs2")], false);
        assert_eq!(
            poll(&mut matcher, &["/steam/common/Counter-Strike 2/game/bin/linuxsteamrt64/cs2"]),
            vec![GameUpdate {
                id: "counter-strike-2".into(),
                installed: None,
                running: Some(true),
            }]
        );
    }

    #[test]
    fn status_updates_follow_stable_ids_preserve_art_and_ignore_unknown_ids() {
        let mut catalog = vec![game("other", "other.exe"), game("cs2", "cs2.exe")];
        catalog[1].name = "Custom name".into();
        let original_art = catalog[1].artwork.clone();
        let update = GameUpdate {
            id: "cs2".into(),
            installed: None,
            running: Some(true),
        };
        assert!(apply_updates(&mut catalog, std::slice::from_ref(&update)));
        assert!(!apply_updates(&mut catalog, std::slice::from_ref(&update)));
        assert!(!catalog[0].running);
        assert!(catalog[1].running);
        assert!(!catalog[1].installed);
        assert_eq!(catalog[1].name, "Custom name");
        assert_eq!(catalog[1].artwork, original_art);
        assert_eq!(catalog[1].executables, ["cs2.exe"]);
        assert!(!apply_updates(
            &mut catalog,
            &[GameUpdate {
                id: "removed".into(),
                installed: Some(true),
                running: Some(true),
            }]
        ));
    }

    #[test]
    fn periodic_install_state_reconciles_manual_changes_and_preserves_running() {
        let mut tracker = InstallationTracker::new(vec![game("cs2", "cs2.exe")]);
        let mut catalog = vec![game("cs2", "cs2.exe")];
        catalog[0].running = true;
        // Unchanged values are reported too, but applying them is a no-op.
        assert_eq!(tracker.state_updates().len(), 1);
        assert!(!apply_updates(&mut catalog, &tracker.state_updates()));

        // A manual rescan marks it installed; it is then uninstalled before
        // the periodic scan runs. The next poll must still clear the UI flag.
        catalog[0].installed = true;
        tracker.catalog[0].installed = false;
        assert!(apply_updates(&mut catalog, &tracker.state_updates()));
        assert!(!catalog[0].installed && catalog[0].running);
        assert!(!apply_updates(&mut catalog, &tracker.state_updates()));
    }

    #[test]
    fn manual_install_scan_reports_only_installed_changes() {
        let mut before = vec![game("cs2", "cs2.exe"), game("valorant", "VALORANT.exe")];
        before[0].running = true;
        let mut after = before.clone();
        after[0].installed = true;
        let updates = install_updates(&before, &after);
        assert_eq!(
            updates,
            vec![GameUpdate {
                id: "cs2".into(),
                installed: Some(true),
                running: None,
            }]
        );
        assert!(apply_updates(&mut before, &updates));
        assert!(before[0].installed && before[0].running, "running state survives");
        assert!(!apply_updates(&mut before, &updates), "no duplicate change");
    }

    #[test]
    fn a_restarted_watcher_notices_a_close_but_not_a_second_start() {
        let mut running = game("mine", "mine.exe");
        running.running = true;
        let mut matcher = ProcessMatches::new(vec![running.clone()], false);
        assert!(poll(&mut matcher, &["mine.exe"]).is_empty());
        let mut matcher = ProcessMatches::new(vec![running], false);
        assert_eq!(poll(&mut matcher, &[])[0].running, Some(false));
    }

    #[test]
    fn shared_executable_marks_all_configured_games_without_guessing_helpers() {
        let mut matcher = ProcessMatches::new(
            vec![game("first", "shared.exe"), game("second", "shared.exe")],
            false,
        );
        assert!(poll(&mut matcher, &["shared-helper.exe"]).is_empty());
        let updates = poll(&mut matcher, &["shared.exe"]);
        assert_eq!(updates.len(), 2);
        assert!(updates.iter().all(|update| update.running == Some(true)));
    }
}
