//! Lifetime-bound background detection. Process and install scans have separate
//! owners so launcher I/O cannot delay the two-second running-game poll.

use crate::activity::ACTIVITY;
use crate::app::AppView;
use crate::games::{self, Game};
use gpui_kit::{Context, Task};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

const PROCESS_INTERVAL: Duration = Duration::from_secs(2);
const INSTALL_INTERVAL: Duration = Duration::from_secs(60);
const PROCESS_INTERVAL_INACTIVE: Duration = Duration::from_secs(2);
const WAKE_GAP: Duration = Duration::from_millis(250);
const FOLLOW_INTERVAL: Duration = Duration::from_millis(500);
const FOLLOW_LOOKS: u8 = 3;

/// Serializes periodic and manual install scans so an earlier scan can never
/// race past a newer scan and overwrite freshly discovered games.
static INSTALL_SCAN_LOCK: Mutex<()> = Mutex::new(());
static INSTALL_SCAN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Pending catalog replacement queued from the UI thread for the process watcher.
/// Tracks IDs that disappeared in any intermediate sync so removing and
/// re-adding an entry before the next poll cannot inherit its old `running`
/// baseline.
struct PendingCatalog {
    catalog: Option<Vec<Game>>,
    reset_running_ids: HashSet<String>,
    last_ids: HashSet<String>,
    generations: HashMap<String, u64>,
}

impl PendingCatalog {
    fn new(initial: &[Game]) -> Self {
        Self {
            catalog: None,
            reset_running_ids: HashSet::new(),
            last_ids: initial.iter().map(|g| g.id.clone()).collect(),
            generations: HashMap::new(),
        }
    }

    fn push(&mut self, games: Vec<Game>) {
        let next_ids: HashSet<String> = games.iter().map(|g| g.id.clone()).collect();
        for id in &self.last_ids {
            if !next_ids.contains(id) {
                self.reset_running_ids.insert(id.clone());
                *self.generations.entry(id.clone()).or_insert(0) += 1;
            }
        }
        self.last_ids = next_ids;
        self.catalog = Some(games);
    }

    fn take(&mut self) -> Option<(Vec<Game>, HashSet<String>, HashMap<String, u64>)> {
        let catalog = self.catalog.take()?;
        let reset_ids = std::mem::take(&mut self.reset_running_ids);
        Some((catalog, reset_ids, self.generations.clone()))
    }

    /// Drop updates whose catalog entry was removed or replaced while the
    /// background poll was running.
    fn filter_stale(&self, changes: &mut Vec<GameUpdate>, polled_gens: &HashMap<String, u64>) {
        changes.retain(|update| {
            let polled = polled_gens.get(&update.id).copied().unwrap_or(0);
            let current = self.generations.get(&update.id).copied().unwrap_or(0);
            polled == current && self.last_ids.contains(&update.id)
        });
    }
}

/// One-shot foreground recognition against `game_id`, using the watcher's
/// own rules (see `RunningTracker::foreground_matches`). Builds a matcher
/// from the caller's catalog snapshot; used by the profile UI at focus
/// settle time and on focused launches so it never reimplements the
/// watcher's basename/install-dir/drive-root matching separately.
pub(crate) fn foreground_names_game(catalog: &[Game], game_id: &str) -> bool {
    let mut tracker = RunningTracker::new(catalog.to_vec(), cfg!(target_os = "macos"));
    tracker.foreground_matches(game_id)
}

/// Dropping the view drops these tasks, including any awaited background task.
/// The foreground callbacks capture only the weak entity supplied by GPUI.
pub(crate) struct GameWatcher {
    pending_catalog: Arc<Mutex<PendingCatalog>>,
    _processes: Task<()>,
    _installations: Task<()>,
}

impl GameWatcher {
    /// Watches `catalog`, taking its installed and running flags as already known.
    pub(crate) fn start(catalog: Vec<Game>, cx: &Context<AppView>) -> Self {
        let pending_catalog = Arc::new(Mutex::new(PendingCatalog::new(&catalog)));
        let process_sync = Arc::clone(&pending_catalog);
        let processes = cx.spawn(async move |view, cx| {
            let mut tracker = cx
                .background_executor()
                .spawn(async move { RunningTracker::new(catalog, cfg!(target_os = "macos")) })
                .await;
            let mut polled_gens: HashMap<String, u64> = HashMap::new();
            let mut last_focused: Option<String> = None;
            let mut last_macros = crate::macro_runner::library::changed_at();
            let mut windows = crate::foreground::changes();
            let mut follow = 0u8;
            loop {
                windows.forget();
                let started = Instant::now();
                let next_catalog = process_sync
                    .lock()
                    .ok()
                    .and_then(|mut slot| slot.take());
                if let Some((_, _, ref gens)) = next_catalog {
                    polled_gens = gens.clone();
                }
                let (updated, (mut changes, focused), macros) = cx
                    .background_executor()
                    .spawn(async move {
                        if let Some((next, reset_ids, _)) = next_catalog {
                            tracker.sync_catalog(next, &reset_ids);
                        }
                        let changes = tracker.poll();
                        (tracker, changes, crate::macro_runner::library::changed_at())
                    })
                    .await;
                tracker = updated;
                if !changes.is_empty() {
                    if let Ok(slot) = process_sync.lock() {
                        slot.filter_stale(&mut changes, &polled_gens);
                    }
                }
                if macros != last_macros {
                    last_macros = macros;
                    if view.update(cx, |view, cx| view.refresh_macro_library(cx)).is_err() {
                        break;
                    }
                }
                if focused != last_focused {
                    last_focused = focused.clone();
                    if view.update(cx, |view, cx| view.set_focused_game(focused, cx)).is_err() {
                        break;
                    }
                }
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
                let rest = |usual: Duration| {
                    let interval = if follow > 0 { FOLLOW_INTERVAL } else { usual };
                    interval.saturating_sub(elapsed)
                };
                follow = {
                    let pause = ACTIVITY.sleep(
                        cx.background_executor(),
                        rest(PROCESS_INTERVAL),
                        rest(PROCESS_INTERVAL_INACTIVE),
                    );
                    let window = windows.next();
                    futures::pin_mut!(pause, window);
                    match futures::future::select(pause, window).await {
                        futures::future::Either::Left(_) => follow.saturating_sub(1),
                        futures::future::Either::Right(_) => FOLLOW_LOOKS,
                    }
                };
                let elapsed = started.elapsed();
                if elapsed < WAKE_GAP {
                    cx.background_executor().timer(WAKE_GAP - elapsed).await;
                }
            }
        });
        let installations = cx.spawn(async move |view, cx| {
            let mut tracker = cx
                .background_executor()
                .spawn(async move { InstallationTracker::new(games::load_catalog()) })
                .await;
            let mut first = true;
            loop {
                // Run the initial scan immediately even when starting hidden in
                // the tray so auto-discovered Steam/Epic games are registered
                // for profile switching right away. Subsequent periodic scans
                // pause while hidden and refresh as soon as the window opens.
                if !first {
                    ACTIVITY.wait_until_active().await;
                }
                first = false;
                let started = Instant::now();
                let (updated, scan) = cx
                    .background_executor()
                    .spawn(async move {
                        let scan = tracker.poll();
                        (tracker, scan)
                    })
                    .await;
                tracker = updated;
                if view
                    .update(cx, |view, cx| view.apply_install_scan(scan, false, cx))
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
            pending_catalog,
            _processes: processes,
            _installations: installations,
        }
    }

    /// Push an updated games list (after discovery or custom-game edits) into
    /// the running-process watcher without restarting the install loop.
    pub(crate) fn sync_catalog(&self, games: Vec<Game>) {
        if let Ok(mut slot) = self.pending_catalog.lock() {
            slot.push(games);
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

/// Output of an install + auto-discovery scan.
#[derive(Debug, Clone)]
pub(crate) struct InstallScan {
    /// Monotonic sequence assigned under [`INSTALL_SCAN_LOCK`]; `0` denotes an
    /// unordered synthetic scan in tests.
    pub(crate) seq: u64,
    /// Current `installed` flag and optional `install_dir` for static catalog entries.
    pub(crate) catalog_states: Vec<(String, bool, Option<PathBuf>)>,
    /// All currently installed Steam & Epic games outside the static catalog.
    pub(crate) discovered: Vec<Game>,
    /// True when an optional Epic source directory failed to read, so prior
    /// Epic installs must be preserved instead of pruned as uninstalled.
    pub(crate) incomplete_epic_scan: bool,
}

/// Returns `true` if a scan with sequence `seq` is newer than `*last_seq` and
/// should be applied, updating `*last_seq`. Stale scans from an older producer
/// are rejected.
pub(crate) fn accept_install_scan(last_seq: &mut u64, seq: u64) -> bool {
    if seq != 0 && seq <= *last_seq {
        return false;
    }
    if seq != 0 {
        *last_seq = seq;
    }
    true
}

/// Outcome of reconciling an [`InstallScan`] into `AppView.games`.
pub(crate) struct ReconcileOutcome {
    pub(crate) changed: bool,
    pub(crate) updated_count: usize,
    pub(crate) matcher_dirty: bool,
    pub(crate) newly_discovered: Vec<Game>,
    /// Existing discovered games whose artwork URL changed (or appeared).
    pub(crate) art_updated: Vec<Game>,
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

/// Clear retained `install_dir` on uninstalled discovered games once a poll
/// confirms they are no longer running. Returns `true` if the matcher needs
/// to be rebuilt.
pub(crate) fn clear_stopped_uninstalled_dirs(games: &mut [Game]) -> bool {
    let mut cleared = false;
    for game in games.iter_mut() {
        if game.discovered
            && !game.installed
            && !game.running
            && game.install_dir.take().is_some()
        {
            cleared = true;
        }
    }
    cleared
}

/// Merge an [`InstallScan`] into the live games list, preserving running state
/// and custom entries while adding/updating/pruning auto-discovered games.
pub(crate) fn reconcile_install_scan(
    games: &mut Vec<Game>,
    scan: InstallScan,
    keep_missing_discovered: impl Fn(&str) -> bool,
) -> ReconcileOutcome {
    let mut changed = false;
    let mut updated_count = 0usize;
    let mut matcher_dirty = false;
    let mut discovered_order_dirty = false;
    let mut newly_discovered = Vec::new();
    let mut art_updated = Vec::new();

    for (id, installed, install_dir) in scan.catalog_states {
        let Some(game) = games.iter_mut().find(|g| g.id == id && !g.discovered && !g.custom) else {
            continue;
        };
        if scan.incomplete_epic_scan && !installed && game.installed && game.epic_id.is_some() {
            continue;
        }
        if game.installed != installed {
            game.installed = installed;
            changed = true;
            updated_count += 1;
        }
        if game.install_dir != install_dir {
            game.install_dir = install_dir;
        }
    }

    let mut incoming: HashMap<String, Game> = scan
        .discovered
        .into_iter()
        .map(|game| (game.id.clone(), game))
        .collect();

    let mut remove_ids = HashSet::new();
    for game in games.iter_mut().filter(|g| g.discovered) {
        if let Some(fresh) = incoming.remove(&game.id) {
            let mut visibly_updated = false;
            if !game.installed {
                game.installed = true;
                changed = true;
                visibly_updated = true;
            }
            if game.name != fresh.name {
                game.name = fresh.name;
                changed = true;
                visibly_updated = true;
                discovered_order_dirty = true;
            }
            let prev_art_url = game.art_url();
            if game.artwork != fresh.artwork {
                game.artwork = fresh.artwork;
                changed = true;
                visibly_updated = true;
            }
            if game.executables != fresh.executables
                || game.install_dir != fresh.install_dir
                || game.steam_app_id != fresh.steam_app_id
            {
                game.executables = fresh.executables;
                game.install_dir = fresh.install_dir;
                matcher_dirty = true;
            }
            game.steam_app_id = fresh.steam_app_id;
            game.epic_id = fresh.epic_id;
            if game.art_url() != prev_art_url && game.art_url().is_some() {
                art_updated.push(game.clone());
            }
            if visibly_updated {
                updated_count += 1;
            }
        } else if scan.incomplete_epic_scan && game.epic_id.is_some() {
            // An optional Epic source (such as Bottles) could not be read;
            // keep previously discovered Epic entries intact until readable.
            continue;
        } else if game.running || keep_missing_discovered(&game.id) {
            if game.installed {
                game.installed = false;
                changed = true;
                updated_count += 1;
            }
            // Keep the last known install directory while the game is still
            // running so process matching does not drop mid-session.
            if !game.running && game.install_dir.take().is_some() {
                matcher_dirty = true;
            }
        } else {
            remove_ids.insert(game.id.clone());
            changed = true;
            updated_count += 1;
            matcher_dirty = true;
        }
    }

    if !remove_ids.is_empty() {
        games.retain(|g| !(g.discovered && remove_ids.contains(&g.id)));
    }

    let mut additions: Vec<Game> = incoming.into_values().collect();
    additions.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    for added in additions {
        if games.iter().any(|g| g.id == added.id) {
            continue;
        }
        newly_discovered.push(added.clone());
        games.push(added);
        changed = true;
        updated_count += 1;
        matcher_dirty = true;
        discovered_order_dirty = true;
    }

    // Keep discovered entries sorted alphabetically while leaving static
    // catalog and custom games in their original positions.
    if discovered_order_dirty {
        let mut discovered_entries: Vec<Game> = Vec::new();
        games.retain(|g| !g.discovered || {
            discovered_entries.push(g.clone());
            false
        });
        discovered_entries.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        games.extend(discovered_entries);
    }

    ReconcileOutcome {
        changed,
        updated_count,
        matcher_dirty,
        newly_discovered,
        art_updated,
    }
}

fn build_install_scan(
    seq: u64,
    catalog: &[Game],
    discovered: Vec<Game>,
    incomplete_epic_scan: bool,
) -> InstallScan {
    let catalog_states = catalog
        .iter()
        .map(|game| (game.id.clone(), game.installed, game.install_dir.clone()))
        .collect();
    InstallScan {
        seq,
        catalog_states,
        discovered,
        incomplete_epic_scan,
    }
}

fn run_serialized_install_scan(catalog: &mut [Game]) -> InstallScan {
    let _guard = INSTALL_SCAN_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let seq = INSTALL_SCAN_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let result = games::scan_and_discover_with_status(catalog);
    build_install_scan(seq, catalog, result.discovered, result.incomplete_epic_scan)
}

/// One-off install + discovery scan for the Games page's Rescan button.
/// Blocking (reads launcher manifests and the registry), so callers must run
/// it off the UI thread.
pub(crate) fn scan_installed() -> InstallScan {
    let mut catalog = games::load_catalog();
    run_serialized_install_scan(&mut catalog)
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

    fn sync_catalog(&mut self, catalog: Vec<Game>, reset_running_ids: &HashSet<String>) {
        self.matches.replace_catalog(catalog, reset_running_ids);
    }

    fn poll(&mut self) -> (Vec<GameUpdate>, Option<String>) {
        // Retain System and refresh executable identity, not CPU, memory or
        // Linux threads. On Linux the command line is re-read every poll: it is
        // where a Proton/Wine game's own .exe shows up (see below), and Wine
        // rewrites argv in place after its preloader starts, so a value cached
        // during the loader phase would hide the game for the whole session.
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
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
        let front = crate::proc::foreground_pid().and_then(|pid| self.system.process(sysinfo::Pid::from_u32(pid)));
        let focused = front.map(|process| {
            self.matches.observe_process(process);
            self.matches.matched_so_far()
        });
        for process in self.system.processes().values() {
            self.matches.observe_process(process);
        }
        (self.matches.finish_poll(), focused.flatten())
    }

    /// One-shot recognition of the current foreground process against
    /// `game_id`, using exactly the rules `poll` applies to the front
    /// process (executable basename, plus install-dir path scoping for
    /// discovered games - including the drive-root requirement to match a
    /// catalogued executable). Used by the profile UI to revalidate focus
    /// at settle time and to apply a focused launch immediately, instead
    /// of waiting for the next 2 s poll. Read-only: it does not touch the
    /// running baseline `poll` maintains.
    pub(crate) fn foreground_matches(&mut self, game_id: &str) -> bool {
        // Refresh only the foreground process: the poll loop refreshes
        // everything because it tracks running state, but this one-shot
        // check only needs the front window's identity.
        let Some(pid) = crate::proc::foreground_pid() else {
            return false;
        };
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut refresh = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_exe(UpdateKind::OnlyIfNotSet);
        #[cfg(target_os = "linux")]
        {
            refresh = refresh.with_cmd(UpdateKind::Always);
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]),
            true,
            refresh,
        );
        let Some(process) = self.system.process(sysinfo::Pid::from_u32(pid)) else {
            return false;
        };
        self.matches.begin_poll();
        self.matches.observe_process(process);
        self.matches.matched_so_far().as_deref() == Some(game_id)
    }
}

impl ProcessMatches {
    fn observe_process(&mut self, process: &sysinfo::Process) {
        if matches!(
            process.status(),
            ProcessStatus::Zombie | ProcessStatus::Dead
        ) {
            return;
        }
        // An executable path is authoritative when available. This also
        // avoids macOS's truncated process names for long game executables.
        if let Some(exe) = process.exe() {
            let has_path = exe
                .to_str()
                .is_some_and(|p| p.contains('/') || p.contains('\\'));
            if let Some(path) = exe.to_str() {
                self.observe_path(path);
            }
            if let Some(name) = exe.file_name().and_then(|n| n.to_str()) {
                if has_path {
                    self.observe_static(name);
                } else {
                    self.observe(name);
                }
            }
        } else if let Some(name) = process.name().to_str() {
            self.observe(name);
        }
        // A Proton/Wine game's executable is Wine's preloader, so its own
        // .exe is only in argv[0] (a Windows path, e.g. Z:\...\deadlock.exe)
        // and in `comm`, which Linux cuts to 15 bytes. Steam on Linux also
        // wraps launched apps in `reaper SteamLaunch AppId=<id>`.
        #[cfg(target_os = "linux")]
        {
            let cmd = process.cmd();
            let arg0 = cmd.first().and_then(|arg| arg.to_str());
            let arg0_has_path = arg0.is_some_and(|a| a.contains('/') || a.contains('\\'));
            if let Some(name) = process.name().to_str() {
                if arg0_has_path {
                    self.observe_static(name);
                } else {
                    self.observe(name);
                }
            }
            if let Some(arg0) = arg0 {
                if arg0_has_path {
                    self.observe_static(arg0);
                } else {
                    self.observe(arg0);
                }
                let wine_prefix = (self.has_wine_installs()
                    && is_non_z_windows_drive_path(arg0))
                .then(|| process_wine_prefix(process.pid()))
                .flatten();
                self
                    .observe_path_in_wine_prefix(arg0, wine_prefix.as_deref());
            }
            self.observe_cmd(cmd);
        }
    }
}

struct InstallDirEntry {
    prefix: String,
    game_index: usize,
    /// Set for installs rooted at a drive root (e.g. `D:\`) so unrelated
    /// programs on the same drive cannot trigger the game's profile.
    required_exes: Option<Vec<String>>,
}

struct WineDirEntry {
    /// Normalized Wine prefix roots (case-preserved on Linux, no trailing `/`),
    /// including canonicalized variants when symlinked.
    prefixes: Vec<String>,
    /// Lowercased Windows drive-relative prefix (e.g. `c:/games/game/`).
    drive_prefix: String,
    game_index: usize,
    required_exes: Option<Vec<String>>,
}

struct ProcessMatches {
    game_ids: Vec<String>,
    /// Static & custom game executables (always matched by basename).
    executables: HashMap<String, Vec<usize>>,
    /// Discovered game executables (matched by basename only when no scoped
    /// process path is available).
    discovered_executables: HashMap<String, Vec<usize>>,
    /// Normalized install-directory prefixes (`/` separators, trailing `/`,
    /// case-folded for Windows/macOS paths and case-preserved for Linux native
    /// paths) for auto-discovered games.
    install_dirs: Vec<InstallDirEntry>,
    /// Prefix-scoped Wine drive aliases (`C:\...`, `D:\...`) for discovered
    /// games living inside a Wine prefix.
    wine_install_dirs: Vec<WineDirEntry>,
    /// Steam AppIDs for auto-discovered Steam games (matched on Linux via
    /// Steam's `reaper SteamLaunch AppId=<id>` wrapper).
    steam_app_ids: HashMap<u32, Vec<usize>>,
    running: Vec<bool>,
    next_running: Vec<bool>,
    name_buffer: String,
    path_buffer: String,
    macos: bool,
}

impl ProcessMatches {
    fn new(catalog: Vec<Game>, macos: bool) -> Self {
        let mut executables: HashMap<String, Vec<usize>> = HashMap::new();
        let mut discovered_executables: HashMap<String, Vec<usize>> = HashMap::new();
        let mut install_dirs: Vec<InstallDirEntry> = Vec::new();
        let mut wine_install_dirs: Vec<WineDirEntry> = Vec::new();
        let mut steam_app_ids: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut game_ids = Vec::with_capacity(catalog.len());
        let running: Vec<bool> = catalog.iter().map(|game| game.running).collect();
        for (index, game) in catalog.into_iter().enumerate() {
            let mut valid_discovered_exes: Vec<String> = Vec::new();
            for executable in game.executables {
                let name = executable_basename(&executable).to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if game.discovered
                    && (is_generic_discovered_executable(&name) || is_ignored_helper(&name))
                {
                    continue;
                }
                let target = if game.discovered {
                    valid_discovered_exes.push(name.clone());
                    &mut discovered_executables
                } else {
                    &mut executables
                };
                if macos {
                    if let Some(native) = name.strip_suffix(".exe") {
                        if game.discovered {
                            valid_discovered_exes.push(native.to_owned());
                        }
                        target.entry(native.to_owned()).or_default().push(index);
                    }
                }
                target.entry(name).or_default().push(index);
            }
            // The macOS in-game executable inside the League/TFT .app bundle
            // has no spaces. Do not match LeagueClient/RiotClient helpers.
            if macos && game.id == "league-of-legends" {
                executables
                    .entry("leagueoflegends".into())
                    .or_default()
                    .push(index);
            }
            if game.discovered {
                if let Some(dir) = &game.install_dir {
                    push_dir_prefixes(
                        &mut install_dirs,
                        &mut wine_install_dirs,
                        dir,
                        index,
                        macos,
                        &valid_discovered_exes,
                    );
                }
                if let Some(app_id) = game.steam_app_id {
                    steam_app_ids.entry(app_id).or_default().push(index);
                }
            }
            game_ids.push(game.id);
        }
        let count = game_ids.len();
        Self {
            game_ids,
            executables,
            discovered_executables,
            install_dirs,
            wine_install_dirs,
            steam_app_ids,
            running,
            next_running: vec![false; count],
            name_buffer: String::new(),
            path_buffer: String::new(),
            macos,
        }
    }

    #[cfg(target_os = "linux")]
    fn has_wine_installs(&self) -> bool {
        !self.wine_install_dirs.is_empty()
    }

    /// Rebuild lookup tables for a newly synced catalog while keeping the
    /// live `running` baseline for games that were already tracked and were not
    /// removed since the last poll.
    fn replace_catalog(&mut self, mut catalog: Vec<Game>, reset_running_ids: &HashSet<String>) {
        let previous: HashMap<&str, bool> = self
            .game_ids
            .iter()
            .zip(&self.running)
            .map(|(id, &running)| (id.as_str(), running))
            .collect();
        for game in &mut catalog {
            if !reset_running_ids.contains(&game.id) {
                if let Some(&was_running) = previous.get(game.id.as_str()) {
                    game.running = was_running;
                }
            }
        }
        *self = Self::new(catalog, self.macos);
    }

    fn begin_poll(&mut self) {
        self.next_running.fill(false);
    }

    fn matched_so_far(&self) -> Option<String> {
        self.next_running.iter().position(|r| *r).map(|i| self.game_ids[i].clone())
    }

    fn observe_static(&mut self, name: &str) {
        self.name_buffer.clear();
        self.name_buffer.push_str(executable_basename(name));
        self.name_buffer.make_ascii_lowercase();
        if let Some(indices) = self.executables.get(self.name_buffer.as_str()) {
            for &index in indices {
                self.next_running[index] = true;
            }
        }
    }

    fn observe(&mut self, name: &str) {
        // Reuse one buffer rather than allocating for every system process.
        self.observe_static(name);
        if let Some(indices) = self.discovered_executables.get(self.name_buffer.as_str()) {
            for &index in indices {
                self.next_running[index] = true;
            }
        }
    }

    fn observe_path(&mut self, raw_path: &str) {
        self.observe_path_in_wine_prefix(raw_path, None);
    }

    fn observe_path_in_wine_prefix(&mut self, raw_path: &str, wine_prefix: Option<&Path>) {
        if (self.install_dirs.is_empty() && self.wine_install_dirs.is_empty())
            || (!raw_path.contains('/') && !raw_path.contains('\\'))
        {
            return;
        }
        let base = executable_basename(raw_path);
        let base_lower = base.to_ascii_lowercase();
        if base_lower.is_empty()
            || is_ignored_helper(&base_lower)
            || is_generic_discovered_executable(&base_lower)
        {
            return;
        }
        normalize_process_path(raw_path, self.macos, &mut self.path_buffer);
        if self.path_buffer.is_empty() {
            return;
        }
        for entry in &self.install_dirs {
            if self.path_buffer.starts_with(entry.prefix.as_str())
                && entry
                    .required_exes
                    .as_ref()
                    .is_none_or(|exes| exes.iter().any(|e| e == &base_lower))
            {
                self.next_running[entry.game_index] = true;
            }
        }
        if !self.wine_install_dirs.is_empty() && is_non_z_windows_drive_path(raw_path) {
            // Only match a Wine drive alias (`C:\...`, `D:\...`) when we know
            // the process's Wine prefix; an unscoped drive path is ambiguous
            // across prefixes and must not be used as positive evidence.
            let Some(proc_prefix) = wine_prefix else {
                return;
            };
            let proc_prefixes = normalized_prefix_variants(proc_prefix, self.macos);
            if proc_prefixes.is_empty() {
                return;
            }
            for entry in &self.wine_install_dirs {
                if self.path_buffer.starts_with(entry.drive_prefix.as_str())
                    && entry.prefixes.iter().any(|p| proc_prefixes.contains(p))
                    && entry
                        .required_exes
                        .as_ref()
                        .is_none_or(|exes| exes.iter().any(|e| e == &base_lower))
                {
                    self.next_running[entry.game_index] = true;
                }
            }
        }
    }

    #[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
    fn observe_cmd<S: AsRef<std::ffi::OsStr>>(&mut self, cmd: &[S]) {
        if self.steam_app_ids.is_empty() || cmd.len() < 3 {
            return;
        }
        let Some(app_id) = steam_launch_app_id(cmd) else {
            return;
        };
        if let Some(indices) = self.steam_app_ids.get(&app_id) {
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

fn is_drive_root_prefix(prefix: &str) -> bool {
    let bytes = prefix.as_bytes();
    bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

fn push_dir_prefixes(
    out: &mut Vec<InstallDirEntry>,
    wine_out: &mut Vec<WineDirEntry>,
    dir: &Path,
    index: usize,
    macos: bool,
    game_exes: &[String],
) {
    let mut is_drive_root = false;
    let mut raw_prefixes = Vec::new();
    let mut added_wine: Vec<(Vec<String>, String)> = Vec::new();
    let mut push_wine = |normalized_dir: &str| -> bool {
        let Some((prefix_root, drive_prefix)) = extract_wine_drive(normalized_dir) else {
            return false;
        };
        let drive_root = is_drive_root_prefix(&drive_prefix);
        let prefixes = normalized_prefix_variants(Path::new(&prefix_root), macos);
        if prefixes.is_empty() {
            return drive_root;
        }
        if let Some(existing) = added_wine.iter_mut().find(|(_, d)| d == &drive_prefix) {
            for p in prefixes {
                if !existing.0.contains(&p) {
                    existing.0.push(p);
                }
            }
        } else {
            added_wine.push((prefixes, drive_prefix));
        }
        drive_root
    };
    if let Some(raw) = dir.to_str() {
        let norm = normalize_dir_prefix(raw, macos);
        if is_drive_root_prefix(&norm) {
            is_drive_root = true;
        }
        is_drive_root |= push_wine(&norm);
        if !norm.is_empty() && !raw_prefixes.contains(&norm) {
            raw_prefixes.push(norm);
        }
    }
    if let Ok(canon) = std::fs::canonicalize(dir) {
        if let Some(raw) = canon.to_str() {
            let norm = normalize_dir_prefix(raw, macos);
            if is_drive_root_prefix(&norm) {
                is_drive_root = true;
            }
            is_drive_root |= push_wine(&norm);
            if !norm.is_empty() && !raw_prefixes.contains(&norm) {
                raw_prefixes.push(norm);
            }
        }
    }
    let required_exes = is_drive_root.then(|| game_exes.to_vec());
    for prefix in raw_prefixes {
        out.push(InstallDirEntry {
            prefix,
            game_index: index,
            required_exes: required_exes.clone(),
        });
    }
    for (prefixes, drive_prefix) in added_wine {
        wine_out.push(WineDirEntry {
            prefixes,
            drive_prefix,
            game_index: index,
            required_exes: required_exes.clone(),
        });
    }
}

fn normalized_prefix_variants(prefix: &Path, macos: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |raw: &str| {
        let mut norm = String::new();
        normalize_process_path(raw, macos, &mut norm);
        while norm.ends_with('/') {
            norm.pop();
        }
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
    };
    if let Some(raw) = prefix.to_str() {
        push(raw);
    }
    if let Ok(canon) = std::fs::canonicalize(prefix) {
        if let Some(raw) = canon.to_str() {
            push(raw);
        }
    }
    out
}

/// If a path lives inside a Wine prefix (`.../drive_c/...` or
/// `.../dosdevices/<drive>:/...`), return `(prefix_root, drive_prefix)` where
/// `prefix_root` keeps host case and `drive_prefix` is the lowercased Windows
/// drive prefix (`c:/program files/.../` or `d:/`).
fn extract_wine_drive(normalized_dir: &str) -> Option<(String, String)> {
    if let Some((before, after)) = normalized_dir.split_once("/drive_c/") {
        if !before.is_empty() {
            return Some((
                before.to_string(),
                format!("c:/{}", after.to_ascii_lowercase()),
            ));
        }
    }
    if let Some((before, after)) = normalized_dir.split_once("/dosdevices/") {
        let bytes = after.as_bytes();
        if !before.is_empty()
            && bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'/'
        {
            let drive = (bytes[0] as char).to_ascii_lowercase();
            let rest = after[3..].to_ascii_lowercase();
            return Some((before.to_string(), format!("{drive}:/{rest}")));
        }
    }
    None
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn is_non_z_windows_drive_path(path: &str) -> bool {
    let trimmed = path.trim();
    let trimmed = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    is_windows_drive_path(trimmed) && !matches!(trimmed.as_bytes()[0], b'Z' | b'z')
}

#[cfg(target_os = "linux")]
fn process_wine_prefix(pid: sysinfo::Pid) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let raw = std::fs::read(format!("/proc/{}/environ", pid.as_u32())).ok()?;
    let mut home: Option<&[u8]> = None;
    for entry in raw.split(|&b| b == 0) {
        if let Some(val) = entry.strip_prefix(b"WINEPREFIX=") {
            if !val.is_empty() {
                return Some(PathBuf::from(std::ffi::OsStr::from_bytes(val)));
            }
        } else if let Some(val) = entry.strip_prefix(b"HOME=") {
            if !val.is_empty() {
                home = Some(val);
            }
        }
    }
    home.map(|val| PathBuf::from(std::ffi::OsStr::from_bytes(val)).join(".wine"))
}

fn normalize_dir_prefix(raw: &str, macos: bool) -> String {
    let mut buf = String::new();
    normalize_process_path(raw, macos, &mut buf);
    while buf.ends_with('/') {
        buf.pop();
    }
    if !buf.is_empty() {
        buf.push('/');
    }
    buf
}

fn normalize_process_path(raw: &str, macos: bool, out: &mut String) {
    out.clear();
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    // In Wine/Proton on Linux, Z:\ maps to the host root `/`, which is
    // case-sensitive on Linux; preserve case for POSIX host paths while
    // folding case for Windows-style paths (and macOS).
    let bytes = trimmed.as_bytes();
    let (trimmed, is_windows_style) = if bytes.len() >= 3
        && matches!(bytes[0], b'Z' | b'z')
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        (&trimmed[2..], false)
    } else {
        let win = is_windows_drive_path(trimmed)
            || trimmed.starts_with(r"\\")
            || trimmed.starts_with("//");
        (trimmed, win)
    };
    let fold_case = is_windows_style || macos;
    for ch in trimmed.chars() {
        let ch = if ch == '\\' { '/' } else { ch };
        out.push(if fold_case {
            ch.to_ascii_lowercase()
        } else {
            ch
        });
    }
}

/// Parse Steam's Linux subreaper command (`reaper SteamLaunch AppId=<id> -- ...`).
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn steam_launch_app_id<S: AsRef<std::ffi::OsStr>>(cmd: &[S]) -> Option<u32> {
    let mut saw_steam_launch = false;
    for arg in cmd {
        let Some(text) = arg.as_ref().to_str() else {
            continue;
        };
        if text == "--" {
            break;
        }
        if text == "SteamLaunch" {
            saw_steam_launch = true;
            continue;
        }
        if saw_steam_launch {
            if let Some(rest) = text
                .strip_prefix("AppId=")
                .or_else(|| text.strip_prefix("appid="))
            {
                if let Ok(id) = rest.parse::<u32>() {
                    return Some(id);
                }
            }
        }
    }
    None
}

/// Generic wrapper names that should not be matched globally by basename alone
/// for auto-discovered games (they still match via their install directory).
fn is_generic_discovered_executable(lower_basename: &str) -> bool {
    let stem = lower_basename.strip_suffix(".exe").unwrap_or(lower_basename);
    matches!(
        stem,
        "launcher"
            | "gamelauncher"
            | "start"
            | "setup"
            | "updater"
            | "bootstrap"
            | "bootstrapper"
            | "cmd"
            | "explorer"
            | "python"
            | "python3"
            | "java"
            | "javaw"
            | "bash"
            | "sh"
    )
}

/// Non-game helpers (crash reporters, redistributables, web views, Wine system
/// processes) that may live inside a game folder or Wine prefix.
fn is_ignored_helper(basename: &str) -> bool {
    let lower = basename.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    matches!(
        stem,
        "crashreportclient"
            | "crashreporter"
            | "crashpad_handler"
            | "unitycrashhandler64"
            | "unitycrashhandler32"
            | "unitycrashhandler"
            | "bsreport"
            | "bugsplathd"
            | "bugsplathd64"
            | "steamerrorreporter"
            | "eacrashreporter"
            | "vcredist_x64"
            | "vcredist_x86"
            | "vc_redist.x64"
            | "vc_redist.x86"
            | "dxsetup"
            | "ue4prereqsetup_x64"
            | "ueprereqsetup_x64"
            | "unins000"
            | "uninstall"
            | "easyanticheat_setup"
            | "easyanticheat_eos_setup"
            | "install_battleye"
            | "uninstall_battleye"
            | "cefprocess"
            | "steamwebhelper"
            | "epicwebhelper"
            | "zfgamebrowser"
            | "wineserver"
            | "wineboot"
            | "wine64-preloader"
            | "wine-preloader"
            | "winedevice"
            | "services"
            | "svchost"
            | "plugplay"
            | "rpcss"
            | "explorer"
            | "tabtip"
            | "conhost"
            | "start"
            | "cmd"
            | "rundll32"
            | "msiexec"
    )
}

struct InstallationTracker {
    catalog: Vec<Game>,
}

impl InstallationTracker {
    fn new(catalog: Vec<Game>) -> Self {
        Self { catalog }
    }

    fn poll(&mut self) -> InstallScan {
        run_serialized_install_scan(&mut self.catalog)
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
            discovered: false,
            install_dir: None,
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
    fn the_focused_process_names_its_game() {
        let mut matcher = ProcessMatches::new(vec![game("valorant", "VALORANT.exe"), game("cs2", "cs2.exe")], false);
        matcher.begin_poll();
        matcher.observe("cs2.exe");
        assert_eq!(matcher.matched_so_far(), Some("cs2".to_string()));
        matcher.observe("VALORANT.exe");
        assert_eq!(matcher.finish_poll().len(), 2);
        matcher.begin_poll();
        matcher.observe("explorer.exe");
        assert_eq!(matcher.matched_so_far(), None);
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

        // Unchanged scan built through the production InstallScan conversion is a no-op.
        let scan = build_install_scan(1, &tracker.catalog, Vec::new(), false);
        assert_eq!(scan.catalog_states.len(), 1);
        let outcome = reconcile_install_scan(&mut catalog, scan, |_| false);
        assert!(!outcome.changed);
        assert_eq!(outcome.updated_count, 0);

        // A manual rescan marks it installed; it is then uninstalled before
        // the periodic scan runs. The next periodic InstallScan must still
        // clear the UI flag while preserving running state.
        catalog[0].installed = true;
        tracker.catalog[0].installed = false;
        let scan = build_install_scan(2, &tracker.catalog, Vec::new(), false);
        let outcome = reconcile_install_scan(&mut catalog, scan, |_| false);
        assert!(outcome.changed);
        assert_eq!(outcome.updated_count, 1);
        assert!(!catalog[0].installed && catalog[0].running);

        // Re-applying the same state is a no-op.
        let scan = build_install_scan(3, &tracker.catalog, Vec::new(), false);
        let outcome = reconcile_install_scan(&mut catalog, scan, |_| false);
        assert!(!outcome.changed);
        assert_eq!(outcome.updated_count, 0);
    }

    #[test]
    fn manual_install_scan_reports_only_installed_changes() {
        let mut before = vec![game("cs2", "cs2.exe"), game("valorant", "VALORANT.exe")];
        before[0].running = true;
        let mut scanned = before.clone();
        scanned[0].installed = true;

        let scan = build_install_scan(1, &scanned, Vec::new(), false);
        let outcome = reconcile_install_scan(&mut before, scan.clone(), |_| false);
        assert!(outcome.changed);
        assert_eq!(outcome.updated_count, 1);
        assert!(before[0].installed && before[0].running, "running state survives");
        assert!(!before[1].installed);

        let repeat = reconcile_install_scan(&mut before, scan, |_| false);
        assert!(!repeat.changed, "no duplicate change");
        assert_eq!(repeat.updated_count, 0);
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

    #[test]
    fn discovered_games_match_by_install_dir_across_windows_macos_and_linux_proton() {
        let mut win_game = game("steam-100", "");
        win_game.discovered = true;
        win_game.install_dir = Some(PathBuf::from(r"\\?\C:\Program Files (x86)\Steam\steamapps\common\Hades"));

        let mut mac_game = game("steam-200", "");
        mac_game.discovered = true;
        mac_game.install_dir = Some(PathBuf::from("/Users/alice/Library/Application Support/Steam/steamapps/common/Hollow Knight"));

        let mut linux_game = game("steam-300", "");
        linux_game.discovered = true;
        linux_game.install_dir = Some(PathBuf::from("/home/alice/.local/share/Steam/steamapps/common/Elden Ring"));

        let mut wine_epic = game("epic-hadesii", "Launcher.exe");
        wine_epic.discovered = true;
        wine_epic.install_dir = Some(PathBuf::from("/home/alice/.wine/drive_c/Program Files/Epic Games/HadesII"));

        let mut matcher = ProcessMatches::new(vec![win_game, mac_game, linux_game, wine_epic], false);

        // Helpers / crash reporters / generic launchers elsewhere must not match.
        matcher.begin_poll();
        matcher.observe("Launcher.exe");
        matcher.observe_path(r"C:\Program Files (x86)\Steam\steamapps\common\Hades\CrashReportClient.exe");
        matcher.observe_path(r"Z:\home\alice\.local\share\Steam\steamapps\common\Elden Ring\vcredist_x64.exe");
        assert!(matcher.finish_poll().is_empty());

        // Real game binaries inside each install dir match across all OS path styles.
        matcher.begin_poll();
        matcher.observe_path(r"C:\Program Files (x86)\Steam\steamapps\common\Hades\x64\Hades.exe");
        matcher.observe_path("/Users/alice/Library/Application Support/Steam/steamapps/common/Hollow Knight/hollow_knight.app/Contents/MacOS/hollow_knight");
        matcher.observe_path(r"Z:\home\alice\.local\share\Steam\steamapps\common\Elden Ring\Game\eldenring.exe");
        matcher.observe_path_in_wine_prefix(
            r"C:\Program Files\Epic Games\HadesII\Ship\Hades2.exe",
            Some(Path::new("/home/alice/.wine")),
        );
        let updates = matcher.finish_poll();
        let ids: HashSet<&str> = updates.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(
            ids,
            HashSet::from(["steam-100", "steam-200", "steam-300", "epic-hadesii"])
        );
        assert!(updates.iter().all(|u| u.running == Some(true)));
    }

    #[test]
    fn linux_steam_reaper_cmdline_detects_discovered_steam_game() {
        let mut hades = game("steam-1145360", "");
        hades.discovered = true;
        hades.steam_app_id = Some(1145360);
        let mut matcher = ProcessMatches::new(vec![hades], false);

        matcher.begin_poll();
        matcher.observe_cmd(&[
            "/home/alice/.local/share/Steam/ubuntu12_32/reaper",
            "SteamLaunch",
            "AppId=1145360",
            "--",
            "/home/alice/.local/share/Steam/steamapps/common/Hades/x64/Hades.exe",
        ]);
        let updates = matcher.finish_poll();
        assert_eq!(
            updates,
            vec![GameUpdate {
                id: "steam-1145360".into(),
                installed: None,
                running: Some(true),
            }]
        );
    }

    #[test]
    fn reconcile_install_scan_adds_updates_prunes_and_preserves_running_across_sync() {
        let mut cs2 = game("counter-strike-2", "cs2.exe");
        cs2.running = true;
        let mut games = vec![cs2];

        let mut hades = game("steam-1145360", "");
        hades.name = "Hades".into();
        hades.installed = true;
        hades.discovered = true;
        hades.steam_app_id = Some(1145360);
        hades.install_dir = Some(PathBuf::from("/games/Hades"));

        let mut rl = game("epic-sugar", "RocketLeague.exe");
        rl.name = "Rocket League".into();
        rl.installed = true;
        rl.discovered = true;
        rl.epic_id = Some("Sugar".into());
        rl.install_dir = Some(PathBuf::from("/games/RL"));

        let outcome = reconcile_install_scan(
            &mut games,
            InstallScan {
                seq: 1,
                catalog_states: vec![("counter-strike-2".into(), true, None)],
                discovered: vec![hades.clone(), rl.clone()],
                incomplete_epic_scan: false,
            },
            |_| false,
        );
        assert!(outcome.changed);
        assert!(outcome.matcher_dirty);
        assert_eq!(outcome.updated_count, 3);
        assert_eq!(outcome.newly_discovered.len(), 2);
        assert_eq!(games.len(), 3);
        assert!(games[0].running && games[0].installed);

        // Syncing into ProcessMatches preserves CS2's running state without double-firing.
        let mut matcher = ProcessMatches::new(vec![games[0].clone()], false);
        matcher.replace_catalog(games.clone(), &HashSet::new());
        matcher.begin_poll();
        matcher.observe("cs2.exe");
        matcher.observe("RocketLeague.exe");
        let changes = matcher.finish_poll();
        assert_eq!(
            changes,
            vec![GameUpdate {
                id: "epic-sugar".into(),
                installed: None,
                running: Some(true),
            }]
        );

        // Uninstall both discovered games: keep the one with a profile (as not installed), prune the other.
        let outcome = reconcile_install_scan(
            &mut games,
            InstallScan {
                seq: 2,
                catalog_states: vec![("counter-strike-2".into(), true, None)],
                discovered: vec![],
                incomplete_epic_scan: false,
            },
            |id| id == "steam-1145360",
        );
        assert!(outcome.changed);
        assert!(outcome.matcher_dirty);
        assert_eq!(games.len(), 2);
        let kept = games.iter().find(|g| g.id == "steam-1145360").unwrap();
        assert!(!kept.installed);
        assert!(kept.install_dir.is_none());
        assert!(games.iter().all(|g| g.id != "epic-sugar"));
    }

    #[test]
    fn removing_and_readding_custom_app_before_poll_does_not_inherit_running_state() {
        let mut custom = game("custom-myapp", "myapp.exe");
        custom.custom = true;
        custom.installed = true;
        custom.running = true;

        let mut stable = game("custom-other", "other.exe");
        stable.custom = true;
        stable.installed = true;
        stable.running = true;

        let initial = vec![custom.clone(), stable.clone()];
        let mut pending = PendingCatalog::new(&initial);
        let mut matcher = ProcessMatches::new(initial, false);

        // Remove `custom-myapp`, then re-add it (same ID, running=false) and rename `custom-other`
        // all before the next watcher poll.
        pending.push(vec![stable.clone()]);
        let mut readded = game("custom-myapp", "myapp.exe");
        readded.custom = true;
        readded.installed = true;
        readded.running = false;
        let mut renamed = stable.clone();
        renamed.name = "Renamed Other".into();
        pending.push(vec![renamed, readded]);

        let (next_catalog, reset_ids, _gens) = pending.take().unwrap();
        assert!(reset_ids.contains("custom-myapp"));
        assert!(!reset_ids.contains("custom-other"));

        matcher.replace_catalog(next_catalog, &reset_ids);
        matcher.begin_poll();
        matcher.observe("myapp.exe");
        matcher.observe("other.exe");
        let updates = matcher.finish_poll();
        assert_eq!(
            updates,
            vec![GameUpdate {
                id: "custom-myapp".into(),
                installed: None,
                running: Some(true),
            }]
        );
    }

    #[test]
    fn running_discovered_game_keeps_install_dir_until_poll_confirms_close() {
        let mut hades = game("steam-1145360", "");
        hades.discovered = true;
        hades.installed = true;
        hades.running = true;
        hades.steam_app_id = Some(1145360);
        hades.install_dir = Some(PathBuf::from(r"C:\Steam\steamapps\common\Hades"));
        let mut games = vec![hades];

        // Manifest temporarily disappears while the game is still running.
        let outcome = reconcile_install_scan(
            &mut games,
            InstallScan {
                seq: 1,
                catalog_states: vec![],
                discovered: vec![],
                incomplete_epic_scan: false,
            },
            |_| false,
        );
        assert!(!games[0].installed);
        assert!(games[0].running);
        assert!(games[0].install_dir.is_some(), "install_dir must stay while running");
        assert!(!outcome.matcher_dirty);

        // Matcher continues recognizing the running process via its retained install_dir.
        let mut matcher = ProcessMatches::new(games.clone(), false);
        matcher.begin_poll();
        matcher.observe_path(r"C:\Steam\steamapps\common\Hades\x64\Hades.exe");
        assert!(matcher.finish_poll().is_empty());

        // Once the process exits, the poll reports close and stale install_dir is cleared.
        matcher.begin_poll();
        let updates = matcher.finish_poll();
        assert_eq!(
            updates,
            vec![GameUpdate {
                id: "steam-1145360".into(),
                installed: None,
                running: Some(false),
            }]
        );
        assert!(apply_updates(&mut games, &updates));
        assert!(clear_stopped_uninstalled_dirs(&mut games));
        assert!(games[0].install_dir.is_none());
    }

    #[test]
    fn reconcile_counts_metadata_updates_once_resorts_on_rename_and_tracks_art_updates() {
        let catalog_entry = game("cs2", "cs2.exe");
        let mut alpha = game("epic-alpha", "alpha.exe");
        alpha.name = "Alpha".into();
        alpha.artwork = None;
        alpha.discovered = true;
        alpha.installed = true;

        let mut beta = game("epic-beta", "beta.exe");
        beta.name = "Beta".into();
        beta.artwork = None;
        beta.discovered = true;
        beta.installed = true;

        let mut games = vec![catalog_entry, alpha.clone(), beta.clone()];

        let mut renamed_alpha = alpha;
        renamed_alpha.name = "Zulu".into();
        renamed_alpha.artwork = Some("https://cdn.example.com/zulu.jpg".into());

        let outcome = reconcile_install_scan(
            &mut games,
            InstallScan {
                seq: 1,
                catalog_states: vec![("cs2".into(), false, None)],
                discovered: vec![renamed_alpha, beta],
                incomplete_epic_scan: false,
            },
            |_| false,
        );
        assert!(outcome.changed);
        assert_eq!(outcome.updated_count, 1, "metadata change counted once");
        assert_eq!(outcome.art_updated.len(), 1);
        assert_eq!(outcome.art_updated[0].id, "epic-alpha");
        let order: Vec<&str> = games.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(order, vec!["cs2", "epic-beta", "epic-alpha"]);
    }

    #[test]
    fn discovered_helper_basenames_are_not_indexed() {
        let mut app = game("epic-bundle", "GameMain");
        app.discovered = true;
        app.executables = vec!["GameMain".into(), "crashpad_handler".into()];
        let mut matcher = ProcessMatches::new(vec![app], true);

        assert!(poll(&mut matcher, &["crashpad_handler"]).is_empty());
        assert_eq!(
            poll(&mut matcher, &["GameMain"]),
            vec![GameUpdate {
                id: "epic-bundle".into(),
                installed: None,
                running: Some(true),
            }]
        );
        // When main game closes and crashpad_handler outlives it, game closes.
        assert_eq!(
            poll(&mut matcher, &["crashpad_handler"]),
            vec![GameUpdate {
                id: "epic-bundle".into(),
                installed: None,
                running: Some(false),
            }]
        );
    }

    #[test]
    fn wine_drive_aliases_are_scoped_to_process_prefix_and_reject_unknown_prefix() {
        let mut game_a = game("epic-a", "Launcher.exe");
        game_a.discovered = true;
        game_a.install_dir = Some(PathBuf::from("/home/alice/prefix-a/drive_c/Games/Game"));

        let mut game_b = game("epic-b", "Launcher.exe");
        game_b.discovered = true;
        game_b.install_dir = Some(PathBuf::from("/home/alice/prefix-b/drive_c/Games/Game"));

        let mut matcher = ProcessMatches::new(vec![game_a, game_b], false);

        // Unknown prefix must not match ambiguous drive alias.
        matcher.begin_poll();
        matcher.observe_path_in_wine_prefix(r"C:\Games\Game\launch.exe", None);
        assert!(matcher.finish_poll().is_empty());

        // Prefix A matches only game A.
        matcher.begin_poll();
        matcher.observe_path_in_wine_prefix(
            r"C:\Games\Game\launch.exe",
            Some(Path::new("/home/alice/prefix-a")),
        );
        assert_eq!(
            matcher.finish_poll(),
            vec![GameUpdate {
                id: "epic-a".into(),
                installed: None,
                running: Some(true),
            }]
        );

        // Prefix B matches only game B (and closes A).
        matcher.begin_poll();
        matcher.observe_path_in_wine_prefix(
            r"C:\Games\Game\launch.exe",
            Some(Path::new("/home/alice/prefix-b")),
        );
        let updates = matcher.finish_poll();
        assert_eq!(
            updates,
            vec![
                GameUpdate {
                    id: "epic-a".into(),
                    installed: None,
                    running: Some(false),
                },
                GameUpdate {
                    id: "epic-b".into(),
                    installed: None,
                    running: Some(true),
                },
            ]
        );
    }

    #[test]
    fn native_linux_install_paths_preserve_case_while_windows_paths_fold_case() {
        let mut upper = game("steam-1", "");
        upper.discovered = true;
        upper.install_dir = Some(PathBuf::from("/home/alice/Steam/steamapps/common/Game"));

        let mut lower = game("steam-2", "");
        lower.discovered = true;
        lower.install_dir = Some(PathBuf::from("/home/alice/Steam/steamapps/common/game"));

        let mut win = game("steam-3", "");
        win.discovered = true;
        win.install_dir = Some(PathBuf::from(r"C:\Games\MyTitle"));

        let mut matcher = ProcessMatches::new(vec![upper, lower, win], false);

        matcher.begin_poll();
        matcher.observe_path("/home/alice/Steam/steamapps/common/Game/game.bin");
        matcher.observe_path(r"c:\games\mytitle\BIN\play.exe");
        let updates = matcher.finish_poll();
        let ids: HashSet<&str> = updates.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(ids, HashSet::from(["steam-1", "steam-3"]));

        // Proton Z:\ also preserves Linux host case.
        matcher.begin_poll();
        matcher.observe_path(r"Z:\home\alice\Steam\steamapps\common\game\play.exe");
        let updates = matcher.finish_poll();
        assert!(updates.contains(&GameUpdate {
            id: "steam-2".into(),
            installed: None,
            running: Some(true),
        }));
        assert!(updates.contains(&GameUpdate {
            id: "steam-1".into(),
            installed: None,
            running: Some(false),
        }));
    }

    #[test]
    fn stale_install_scan_sequence_is_rejected() {
        let mut last_seq = 0;
        assert!(accept_install_scan(&mut last_seq, 2));
        assert_eq!(last_seq, 2);
        assert!(!accept_install_scan(&mut last_seq, 1));
        assert!(!accept_install_scan(&mut last_seq, 2));
        assert!(accept_install_scan(&mut last_seq, 3));
        assert_eq!(last_seq, 3);
    }

    #[test]
    fn incomplete_epic_scan_preserves_epic_games_while_pruning_uninstalled_steam() {
        let mut cat_epic = game("fortnite", "Fortnite.exe");
        cat_epic.epic_id = Some("Fortnite".into());
        cat_epic.installed = true;

        let mut disc_epic = game("epic-hadesii", "Hades2.exe");
        disc_epic.discovered = true;
        disc_epic.installed = true;
        disc_epic.epic_id = Some("HadesII".into());

        let mut disc_steam = game("steam-100", "");
        disc_steam.discovered = true;
        disc_steam.installed = true;
        disc_steam.steam_app_id = Some(100);

        let mut games = vec![cat_epic, disc_epic, disc_steam];

        let outcome = reconcile_install_scan(
            &mut games,
            InstallScan {
                seq: 1,
                catalog_states: vec![("fortnite".into(), false, None)],
                discovered: vec![],
                incomplete_epic_scan: true,
            },
            |_| false,
        );
        assert!(outcome.changed);
        assert!(games.iter().any(|g| g.id == "fortnite" && g.installed));
        assert!(games.iter().any(|g| g.id == "epic-hadesii" && g.installed));
        assert!(games.iter().all(|g| g.id != "steam-100"));
    }
}
