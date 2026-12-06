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

#[cfg(target_os = "linux")]
fn socket2_path() -> Option<std::path::PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty())?;
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .ok()
        .filter(|s| !s.is_empty())?;
    Some(std::path::PathBuf::from(runtime).join(format!("hypr/{sig}/.socket2.sock")))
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
                            on_event(ev);
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(backoff_ms(attempt)));
                    attempt = attempt.saturating_add(1).min(3);
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = &on_event;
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
}
