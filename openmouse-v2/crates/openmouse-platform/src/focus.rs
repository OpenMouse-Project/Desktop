use std::time::Duration;

pub const FOCUS_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusEvent {
    pub app_class: String,
    pub title: String,
}

/// `activewindow>><class>,<title>` — title may itself contain commas.
pub fn parse_focus_line(line: &str) -> Option<FocusEvent> {
    let rest = line.strip_prefix("activewindow>>")?;
    let (class, title) = rest.split_once(',')?;
    Some(FocusEvent {
        app_class: class.trim().to_string(),
        title: title.trim().to_string(),
    })
}

pub fn discover_socket2_in(base: &std::path::Path, sig: Option<&str>) -> Option<std::path::PathBuf> {
    if let Some(s) = sig.filter(|s| !s.is_empty()) {
        let p = base.join("hypr").join(s).join(".socket2.sock");
        if p.exists() {
            return Some(p);
        }
    }
    // Fallback: scan base/hypr/*/.socket2.sock or /tmp/hypr/*/.socket2.sock
    let hypr_dir = base.join("hypr");
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&hypr_dir) {
        for entry in entries.flatten() {
            let sock_path = entry.path().join(".socket2.sock");
            if sock_path.exists() {
                let mtime = std::fs::metadata(&sock_path)
                    .and_then(|m| m.modified())
                    .or_else(|_| std::fs::metadata(entry.path()).and_then(|m| m.modified()))
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                candidates.push((mtime, sock_path));
            }
        }
    }
    if candidates.is_empty() && base != std::path::Path::new("/tmp") {
        let tmp_hypr = std::path::Path::new("/tmp/hypr");
        if let Ok(entries) = std::fs::read_dir(tmp_hypr) {
            for entry in entries.flatten() {
                let sock_path = entry.path().join(".socket2.sock");
                if sock_path.exists() {
                    let mtime = std::fs::metadata(&sock_path)
                        .and_then(|m| m.modified())
                        .or_else(|_| std::fs::metadata(entry.path()).and_then(|m| m.modified()))
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    candidates.push((mtime, sock_path));
                }
            }
        }
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.into_iter().next().map(|(_, p)| p)
}

#[cfg(target_os = "linux")]
fn socket2_path() -> Option<std::path::PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty())?;
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    discover_socket2_in(std::path::Path::new(&runtime), sig.as_deref())
}

pub fn window_matches_game(
    ev: &FocusEvent,
    active_game: &str,
    installed: &[crate::install_scan::InstalledGame],
) -> bool {
    let class_lower = ev.app_class.to_lowercase();
    if class_lower.starts_with("steam_app_") {
        return true;
    }
    // Check if app_class matches an installed game whose name or exe matches active_game
    let active_game_lower = active_game.to_lowercase();
    for g in installed {
        if g.name.eq_ignore_ascii_case(active_game) {
            // Check if class matches game name stem or exe stem or class itself
            let g_name_stem = crate::game_watcher::base_name(&g.name);
            if class_lower == g_name_stem || class_lower == active_game_lower {
                return true;
            }
            if let Some(exe) = &g.exe_rel {
                let exe_stem = std::path::Path::new(exe)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if !exe_stem.is_empty() && class_lower.contains(&exe_stem) {
                    return true;
                }
            }
        }
    }
    // Also check if app_class itself matches active_game or its base_name, but ensure NO browser title false positives
    let class_base = crate::game_watcher::base_name(&ev.app_class);
    if !class_base.is_empty() && (class_base == active_game_lower || class_lower == active_game_lower) {
        // If it's a known browser class, require exact match or reject if title contains game name in a web context?
        // Wait, rule: reject browser title false positives ("chromium", "firefox", etc.)
        let browsers = ["chromium", "chrome", "firefox", "brave", "edge", "opera", "vivaldi", "safari"];
        if browsers.contains(&class_base.as_str()) {
            return false;
        }
        return true;
    }
    false
}

pub fn backoff_ms(attempt: u32) -> u64 {
    match attempt {
        0 => 500,
        1 => 1000,
        2 => 2000,
        _ => 5000,
    }
}

pub fn spawn_focus_watcher(
    on_event: impl Fn(FocusEvent) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("openmouse-focus-watch".into())
        .spawn(move || {
            let (tx, rx) = std::sync::mpsc::channel::<FocusEvent>();

            // Reader thread
            let reader_tx = tx.clone();
            std::thread::Builder::new()
                .name("openmouse-focus-reader".into())
                .spawn(move || {
                    #[cfg(target_os = "linux")]
                    {
                        use std::io::{BufRead, BufReader};
                        let mut attempt: u32 = 0;
                        loop {
                            let Some(path) = socket2_path() else {
                                std::thread::sleep(std::time::Duration::from_millis(backoff_ms(attempt)));
                                attempt = attempt.saturating_add(1).min(3);
                                continue;
                            };
                            let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) else {
                                std::thread::sleep(std::time::Duration::from_millis(backoff_ms(attempt)));
                                attempt = attempt.saturating_add(1).min(3);
                                continue;
                            };
                            attempt = 0;
                            let reader = BufReader::new(stream);
                            for line in reader.lines() {
                                let Ok(line) = line else { break };
                                if let Some(ev) = parse_focus_line(line.trim()) {
                                    let _ = reader_tx.send(ev);
                                }
                            }
                            std::thread::sleep(std::time::Duration::from_millis(backoff_ms(attempt)));
                            attempt = attempt.saturating_add(1).min(3);
                        }
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        let _ = &reader_tx;
                    }
                })
                .expect("spawn focus reader");

            // Debouncer thread loop on watcher thread
            let mut last_emitted: Option<FocusEvent> = None;
            while let Ok(first_ev) = rx.recv() {
                let mut latest = first_ev;
                loop {
                    match rx.recv_timeout(FOCUS_DEBOUNCE) {
                        Ok(ev) => {
                            latest = ev;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            break;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            return;
                        }
                    }
                }
                if last_emitted.as_ref() != Some(&latest) {
                    last_emitted = Some(latest.clone());
                    on_event(latest);
                }
            }
        })
        .expect("spawn focus watcher")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_parser_activewindow_lines() {
        let ev = parse_focus_line("activewindow>>org.ghostty,Ghostty — ~/project, main.rs").expect("event");
        assert_eq!(ev.app_class, "org.ghostty");
        assert_eq!(ev.title, "Ghostty — ~/project, main.rs");
        let ev2 = parse_focus_line("activewindow>>steam_app_730,Counter-Strike 2").expect("event2");
        assert_eq!(ev2.app_class, "steam_app_730");
        assert_eq!(ev2.title, "Counter-Strike 2");
    }

    #[test]
    fn focus_parser_ignores_other_lines() {
        assert!(parse_focus_line("activewindowv2>>0x55f0abc").is_none());
        assert!(parse_focus_line("workspace>>2").is_none());
        assert!(parse_focus_line("").is_none());
        assert!(parse_focus_line("activewindow>>nocomma").is_none());
    }

    #[test]
    fn focus_backoff_caps() {
        assert_eq!(backoff_ms(0), 500);
        assert_eq!(backoff_ms(1), 1000);
        assert_eq!(backoff_ms(2), 2000);
        assert_eq!(backoff_ms(3), 5000);
        assert_eq!(backoff_ms(99), 5000);
    }

    #[test]
    fn discover_socket2_finds_fallback_without_env_signature() {
        let tmp = std::env::temp_dir().join(format!("openmouse_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let base = &tmp;
        let hypr_dir = base.join("hypr/random_sig123");
        std::fs::create_dir_all(&hypr_dir).unwrap();
        let sock_path = hypr_dir.join(".socket2.sock");
        std::fs::write(&sock_path, b"").unwrap();

        let found = discover_socket2_in(base, None);
        assert_eq!(found, Some(sock_path));
    }

    #[test]
    fn window_matches_game_rejects_browser_title_false_positive() {
        use crate::install_scan::InstalledGame;
        let installed = vec![InstalledGame {
            name: "VALORANT".into(),
            source: "test".into(),
            install_path: std::path::PathBuf::from("/games/valorant"),
            exe_rel: Some("valorant-win64-shipping.exe".into()),
        }];

        let browser_ev = FocusEvent {
            app_class: "chromium".into(),
            title: "VALORANT Patch Notes - YouTube".into(),
        };
        assert!(!window_matches_game(&browser_ev, "VALORANT", &installed));

        let real_ev1 = FocusEvent {
            app_class: "valorant-win64-shipping.exe".into(),
            title: "VALORANT".into(),
        };
        assert!(window_matches_game(&real_ev1, "VALORANT", &installed));

        let real_ev2 = FocusEvent {
            app_class: "steam_app_730".into(),
            title: "Counter-Strike 2".into(),
        };
        assert!(window_matches_game(&real_ev2, "Counter-Strike 2", &installed));
    }
}
