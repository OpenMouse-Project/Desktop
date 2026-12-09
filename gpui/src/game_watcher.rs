//! Lifetime-bound background detection. Process and install scans have separate
//! owners so launcher I/O cannot delay the two-second running-game poll.

use crate::activity::ACTIVITY;
use crate::app::AppView;
use crate::games::{self, Game};
use gpui_kit::{Context, Task};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

const PROCESS_INTERVAL: Duration = Duration::from_secs(2);
const INSTALL_INTERVAL: Duration = Duration::from_secs(10);
const PROCESS_INTERVAL_INACTIVE: Duration = Duration::from_secs(2);

/// Dropping the view drops these tasks, including any awaited background task.
/// The foreground callbacks capture only the weak entity supplied by GPUI.
pub(crate) struct GameWatcher {
    pending_catalog: Arc<Mutex<Option<Vec<Game>>>>,
    _processes: Task<()>,
    _installations: Task<()>,
}

impl GameWatcher {
    /// Watches `catalog`, taking its installed and running flags as already known.
    pub(crate) fn start(catalog: Vec<Game>, cx: &Context<AppView>) -> Self {
        let pending_catalog: Arc<Mutex<Option<Vec<Game>>>> = Arc::new(Mutex::new(None));
        let process_sync = Arc::clone(&pending_catalog);
        let processes = cx.spawn(async move |view, cx| {
            let mut tracker = cx
                .background_executor()
                .spawn(async move { RunningTracker::new(catalog, cfg!(target_os = "macos")) })
                .await;
            loop {
                let started = Instant::now();
                let next_catalog = process_sync
                    .lock()
                    .ok()
                    .and_then(|mut slot| slot.take());
                let (updated, changes) = cx
                    .background_executor()
                    .spawn(async move {
                        if let Some(next) = next_catalog {
                            tracker.sync_catalog(next);
                        }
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
                    .update(cx, |view, cx| view.apply_install_scan(scan, cx))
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
            *slot = Some(games);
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
    /// Current `installed` flag and optional `install_dir` for static catalog entries.
    pub(crate) catalog_states: Vec<(String, bool, Option<PathBuf>)>,
    /// All currently installed Steam & Epic games outside the static catalog.
    pub(crate) discovered: Vec<Game>,
}

/// Outcome of reconciling an [`InstallScan`] into `AppView.games`.
pub(crate) struct ReconcileOutcome {
    pub(crate) changed: bool,
    pub(crate) updated_count: usize,
    pub(crate) matcher_dirty: bool,
    pub(crate) newly_discovered: Vec<Game>,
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
    let mut newly_discovered = Vec::new();

    for (id, installed, install_dir) in scan.catalog_states {
        let Some(game) = games.iter_mut().find(|g| g.id == id && !g.discovered && !g.custom) else {
            continue;
        };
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
            if !game.installed {
                game.installed = true;
                changed = true;
                updated_count += 1;
            }
            if game.name != fresh.name || game.artwork != fresh.artwork {
                game.name = fresh.name;
                game.artwork = fresh.artwork;
                changed = true;
            }
            if game.executables != fresh.executables || game.install_dir != fresh.install_dir {
                game.executables = fresh.executables;
                game.install_dir = fresh.install_dir;
                matcher_dirty = true;
            }
            game.steam_app_id = fresh.steam_app_id;
            game.epic_id = fresh.epic_id;
        } else if game.running || keep_missing_discovered(&game.id) {
            if game.installed {
                game.installed = false;
                changed = true;
                updated_count += 1;
            }
            if game.install_dir.take().is_some() {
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
    }

    // Keep discovered entries sorted alphabetically while leaving static
    // catalog and custom games in their original positions.
    if !newly_discovered.is_empty() {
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
    }
}

/// One-off install + discovery scan for the Games page's Rescan button.
/// Blocking (reads launcher manifests and the registry), so callers must run
/// it off the UI thread.
pub(crate) fn scan_installed() -> InstallScan {
    let mut catalog = games::load_catalog();
    let discovered = games::scan_and_discover(&mut catalog);
    let catalog_states = catalog
        .into_iter()
        .map(|g| (g.id, g.installed, g.install_dir))
        .collect();
    InstallScan {
        catalog_states,
        discovered,
    }
}

#[cfg(test)]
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

    fn sync_catalog(&mut self, catalog: Vec<Game>) {
        self.matches.replace_catalog(catalog);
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
            if let Some(exe) = process.exe() {
                if let Some(path) = exe.to_str() {
                    self.matches.observe_path(path);
                }
                if let Some(name) = exe.file_name().and_then(|n| n.to_str()) {
                    self.matches.observe(name);
                }
            } else if let Some(name) = process.name().to_str() {
                self.matches.observe(name);
            }
            // A Proton/Wine game's executable is Wine's preloader, so its own
            // .exe is only in argv[0] (a Windows path, e.g. Z:\...\deadlock.exe)
            // and in `comm`, which Linux cuts to 15 bytes. Steam on Linux also
            // wraps launched apps in `reaper SteamLaunch AppId=<id>`.
            #[cfg(target_os = "linux")]
            {
                if let Some(name) = process.name().to_str() {
                    self.matches.observe(name);
                }
                let cmd = process.cmd();
                if let Some(arg0) = cmd.first().and_then(|arg| arg.to_str()) {
                    self.matches.observe(arg0);
                    self.matches.observe_path(arg0);
                }
                self.matches.observe_cmd(cmd);
            }
        }
        self.matches.finish_poll()
    }
}

struct ProcessMatches {
    game_ids: Vec<String>,
    executables: HashMap<String, Vec<usize>>,
    /// Normalized install-directory prefixes (lowercased, `/` separators,
    /// trailing `/`) for auto-discovered games.
    install_dirs: Vec<(String, usize)>,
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
        let mut install_dirs: Vec<(String, usize)> = Vec::new();
        let mut steam_app_ids: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut game_ids = Vec::with_capacity(catalog.len());
        let running: Vec<bool> = catalog.iter().map(|game| game.running).collect();
        for (index, game) in catalog.into_iter().enumerate() {
            for executable in game.executables {
                let name = executable_basename(&executable).to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if game.discovered && is_generic_discovered_executable(&name) {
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
            if game.discovered {
                if let Some(dir) = &game.install_dir {
                    push_dir_prefixes(&mut install_dirs, dir, index);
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
            install_dirs,
            steam_app_ids,
            running,
            next_running: vec![false; count],
            name_buffer: String::new(),
            path_buffer: String::new(),
            macos,
        }
    }

    /// Rebuild lookup tables for a newly synced catalog while keeping the
    /// live `running` baseline for games that were already tracked.
    fn replace_catalog(&mut self, mut catalog: Vec<Game>) {
        let previous: HashMap<&str, bool> = self
            .game_ids
            .iter()
            .zip(&self.running)
            .map(|(id, &running)| (id.as_str(), running))
            .collect();
        for game in &mut catalog {
            if let Some(&was_running) = previous.get(game.id.as_str()) {
                game.running = was_running;
            }
        }
        *self = Self::new(catalog, self.macos);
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

    fn observe_path(&mut self, raw_path: &str) {
        if self.install_dirs.is_empty() || (!raw_path.contains('/') && !raw_path.contains('\\')) {
            return;
        }
        let base = executable_basename(raw_path);
        if base.is_empty() || is_ignored_helper(base) {
            return;
        }
        normalize_process_path(raw_path, &mut self.path_buffer);
        if self.path_buffer.is_empty() {
            return;
        }
        for (prefix, index) in &self.install_dirs {
            if self.path_buffer.starts_with(prefix.as_str()) {
                self.next_running[*index] = true;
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

fn push_dir_prefixes(out: &mut Vec<(String, usize)>, dir: &Path, index: usize) {
    let mut added = Vec::new();
    let mut push_unique = |prefix: String| {
        if !prefix.is_empty() && !added.contains(&prefix) {
            added.push(prefix.clone());
            out.push((prefix, index));
        }
    };
    if let Some(raw) = dir.to_str() {
        let norm = normalize_dir_prefix(raw);
        if let Some(wine_c) = wine_drive_c_prefix(&norm) {
            push_unique(wine_c);
        }
        push_unique(norm);
    }
    if let Ok(canon) = std::fs::canonicalize(dir) {
        if let Some(raw) = canon.to_str() {
            let norm = normalize_dir_prefix(raw);
            if let Some(wine_c) = wine_drive_c_prefix(&norm) {
                push_unique(wine_c);
            }
            push_unique(norm);
        }
    }
}

/// If a path lives inside a Wine prefix (`.../drive_c/Program Files/...`),
/// return the matching Windows-style `c:/program files/.../` prefix so Wine's
/// `argv[0]` (`C:\Program Files\...`) matches too.
fn wine_drive_c_prefix(normalized_dir: &str) -> Option<String> {
    let (_, after) = normalized_dir.split_once("/drive_c/")?;
    (!after.is_empty()).then(|| format!("c:/{after}"))
}

fn normalize_dir_prefix(raw: &str) -> String {
    let mut buf = String::new();
    normalize_process_path(raw, &mut buf);
    while buf.ends_with('/') {
        buf.pop();
    }
    if !buf.is_empty() {
        buf.push('/');
    }
    buf
}

fn normalize_process_path(raw: &str, out: &mut String) {
    out.clear();
    let trimmed = raw
        .trim()
        .strip_prefix(r"\\?\")
        .or_else(|| raw.trim().strip_prefix("//?/"))
        .unwrap_or(raw.trim());
    // In Wine/Proton on Linux, Z:\ maps to the host root `/`.
    let trimmed = {
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 3
            && (bytes[0] == b'Z' || bytes[0] == b'z')
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
        {
            &trimmed[2..]
        } else {
            trimmed
        }
    };
    for ch in trimmed.chars() {
        out.push(if ch == '\\' {
            '/'
        } else {
            ch.to_ascii_lowercase()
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
        let discovered = games::scan_and_discover(&mut self.catalog);
        let catalog_states = self
            .catalog
            .iter()
            .map(|game| (game.id.clone(), game.installed, game.install_dir.clone()))
            .collect();
        InstallScan {
            catalog_states,
            discovered,
        }
    }

    /// Every game's current installed state, not just transitions.
    #[cfg(test)]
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
        matcher.observe_path(r"C:\Program Files\Epic Games\HadesII\Ship\Hades2.exe");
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
                catalog_states: vec![("counter-strike-2".into(), true, None)],
                discovered: vec![hades.clone(), rl.clone()],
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
        matcher.replace_catalog(games.clone());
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
                catalog_states: vec![("counter-strike-2".into(), true, None)],
                discovered: vec![],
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
}
