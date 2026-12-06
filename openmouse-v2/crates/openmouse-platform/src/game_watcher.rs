use crate::install_scan::InstalledGame;
use std::collections::BTreeSet;
use std::time::Duration;

pub const POLL_INTERVAL: Duration = Duration::from_secs(2);
pub const CONFLICT_APPS: [&str; 5] = ["lghub.exe", "lcore.exe", "rzsynapse.exe", "steelseriesgg.exe", "icue.exe"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub exe_name: String,
    pub argv0: Option<String>,
}

impl ProcessInfo {
    pub fn new(exe_name: &str, argv0: Option<&str>) -> Self {
        Self { exe_name: exe_name.to_lowercase(), argv0: argv0.map(|s| s.to_lowercase()) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEvent {
    Launched(String),
    Exited(String),
}

pub fn base_name(p: &str) -> String {
    let norm = p.replace('\\', "/");
    norm.rsplit('/').next().unwrap_or(&norm).to_lowercase()
}

pub fn game_matches(game: &InstalledGame, proc: &ProcessInfo) -> bool {
    let targets: Vec<String> = game.exe_rel.iter()
        .map(|e| base_name(e))
        .chain(std::iter::once(base_name(&game.name)))
        .collect();
    for t in &targets {
        if t.is_empty() { continue; }
        if proc.exe_name == *t { return true; }
        if let Some(a0) = &proc.argv0 {
            if base_name(a0) == *t { return true; }
        }
    }
    false
}

#[cfg(target_os = "linux")]
pub fn list_processes() -> Vec<ProcessInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else { return out };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.parse::<u32>().is_err() { continue; }
        let path = entry.path();
        let exe_name = std::fs::read_link(path.join("exe"))
            .map(|p| base_name(&p.to_string_lossy()))
            .unwrap_or_else(|_| {
                std::fs::read_to_string(path.join("comm"))
                    .map(|s| s.trim().to_lowercase())
                    .unwrap_or_default()
            });
        let argv0 = std::fs::read(path.join("cmdline")).ok()
            .and_then(|b| b.split(|c| *c == 0).next().map(|s| String::from_utf8_lossy(s).into_owned()));
        if !exe_name.is_empty() || argv0.is_some() {
            out.push(ProcessInfo { exe_name, argv0 });
        }
    }
    out
}

#[cfg(not(target_os = "linux"))]
pub fn list_processes() -> Vec<ProcessInfo> { Vec::new() }

pub fn friendly_conflict_names(exes: &[String]) -> Vec<String> {
    exes.iter()
        .map(|e| match e.as_str() {
            "lghub.exe" => "Logitech G HUB",
            "lcore.exe" => "Logitech Gaming Software",
            "rzsynapse.exe" => "Razer Synapse",
            "steelseriesgg.exe" => "SteelSeries GG",
            "icue.exe" => "Corsair iCUE",
            other => other,
        })
        .map(|s| s.to_string())
        .collect()
}

pub fn conflicting_apps(processes: &[ProcessInfo]) -> Vec<String> {
    let mut out = Vec::new();
    for p in processes {
        if CONFLICT_APPS.contains(&p.exe_name.as_str()) && !out.contains(&p.exe_name) {
            out.push(p.exe_name.clone());
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct GameWatcher {
    running: BTreeSet<String>,
}

impl GameWatcher {
    pub fn new() -> Self { Self::default() }
    pub fn running(&self) -> &BTreeSet<String> { &self.running }

    pub fn poll_with(&mut self, processes: &[ProcessInfo], games: &[InstalledGame]) -> Vec<GameEvent> {
        let mut now: BTreeSet<String> = BTreeSet::new();
        for g in games {
            if processes.iter().any(|p| game_matches(g, p)) {
                now.insert(g.name.clone());
            }
        }
        let mut events = Vec::new();
        for n in now.difference(&self.running) { events.push(GameEvent::Launched(n.clone())); }
        for n in self.running.difference(&now) { events.push(GameEvent::Exited(n.clone())); }
        self.running = now;
        events
    }

    pub fn poll(&mut self, games: &[InstalledGame]) -> Vec<GameEvent> {
        let procs = list_processes();
        self.poll_with(&procs, games)
    }

    pub fn active_game(&self) -> Option<String> {
        self.running.iter().next().cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install_scan::InstalledGame;
    use std::path::PathBuf;
    fn game(name: &str, exe: Option<&str>) -> InstalledGame {
        InstalledGame { name: name.into(), source: "test".into(), install_path: PathBuf::from("/games/x"), exe_rel: exe.map(|s| s.to_string()) }
    }
    #[test]
    fn game_watcher_transitions_only() {
        let mut w = GameWatcher::new();
        let games = vec![game("Cool Game", Some("bin/cool.exe"))];
        let none: Vec<ProcessInfo> = Vec::new();
        assert!(w.poll_with(&none, &games).is_empty());
        let ev = w.poll_with(&[ProcessInfo::new("cool.exe", None)], &games);
        assert_eq!(ev, vec![GameEvent::Launched("Cool Game".into())]);
        assert!(w.poll_with(&[ProcessInfo::new("COOL.EXE", None)], &games).is_empty());
        let ev = w.poll_with(&none, &games);
        assert_eq!(ev, vec![GameEvent::Exited("Cool Game".into())]);
    }
    #[test]
    fn game_watcher_wine_argv0_match() {
        let mut w = GameWatcher::new();
        let games = vec![game("Wine Game", Some("winegame.exe"))];
        let procs = vec![ProcessInfo::new("wine64", Some("/home/u/.wine/drive_c/games/winegame.exe"))];
        assert_eq!(w.poll_with(&procs, &games), vec![GameEvent::Launched("Wine Game".into())]);
    }
    #[test]
    fn game_watcher_conflicts() {
        let procs = vec![
            ProcessInfo::new("lghub.exe", None),
            ProcessInfo::new("chrome.exe", None),
            ProcessInfo::new("icue.exe", None),
            ProcessInfo::new("lghub.exe", None),
        ];
        assert_eq!(conflicting_apps(&procs), vec!["lghub.exe".to_string(), "icue.exe".to_string()]);
        assert_eq!(POLL_INTERVAL, Duration::from_secs(2));
    }
    #[test]
    fn game_watcher_name_fallback_match() {
        let g = game("Cool Game", None);
        assert!(game_matches(&g, &ProcessInfo::new("cool game", None)));
        assert!(!game_matches(&g, &ProcessInfo::new("other.exe", None)));
    }

    #[test]
    fn multi_game_exit_keeps_remaining_game_active() {
        let mut w = GameWatcher::new();
        let games = vec![
            game("Game A", Some("gamea.exe")),
            game("Game B", Some("gameb.exe")),
        ];
        let procs = vec![
            ProcessInfo::new("gamea.exe", None),
            ProcessInfo::new("gameb.exe", None),
        ];
        w.poll_with(&procs, &games);
        assert!(w.active_game().is_some());

        // Exit Game A, keep Game B
        let procs_b = vec![ProcessInfo::new("gameb.exe", None)];
        let events = w.poll_with(&procs_b, &games);
        assert_eq!(events, vec![GameEvent::Exited("Game A".into())]);
        assert_eq!(w.active_game(), Some("Game B".into()));
    }
}
