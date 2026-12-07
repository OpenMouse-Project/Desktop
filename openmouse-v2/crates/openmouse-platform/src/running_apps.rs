use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub name: String,
    pub executable: String,
    pub pid: u32,
}

pub fn scan_running_apps_from(proc_root: &Path) -> Vec<RunningApp> {
    let mut apps = Vec::new();
    let entries = match std::fs::read_dir(proc_root) {
        Ok(entries) => entries,
        Err(_) => return apps,
    };

    let ignored_names = [
        "kworker",
        "ksoftirqd",
        "migration",
        "rcu_",
        "systemd",
        "dbus-daemon",
        "openmoused",
        "openmouse-ui",
    ];

    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let file_name_str = match file_name.to_str() {
            Some(s) => s,
            None => continue,
        };

        // Check if directory name is numeric (PID)
        let pid = match file_name_str.parse::<u32>() {
            Ok(p) => p,
            Err(_) => continue,
        };

        if !path.is_dir() {
            continue;
        }

        // Read comm
        let comm_path = path.join("comm");
        let name = match std::fs::read_to_string(&comm_path) {
            Ok(s) => s.trim().to_string(),
            Err(_) => continue,
        };

        if name.is_empty() {
            continue;
        }

        // Check ignored names
        let mut ignored = false;
        for ig in &ignored_names {
            if name.starts_with(ig) {
                ignored = true;
                break;
            }
        }
        if ignored {
            continue;
        }

        // Read exe via read_link, or fall back to first NUL-delimited token of cmdline
        let exe_path_link = path.join("exe");
        let executable = match std::fs::read_link(&exe_path_link) {
            Ok(target) => target.to_string_lossy().into_owned(),
            Err(_) => {
                let cmdline_path = path.join("cmdline");
                match std::fs::read(&cmdline_path) {
                    Ok(bytes) => {
                        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                        String::from_utf8_lossy(&bytes[..end]).into_owned()
                    }
                    Err(_) => name.clone(),
                }
            }
        };

        if executable.is_empty() {
            continue;
        }

        apps.push(RunningApp {
            name,
            executable,
            pid,
        });
    }

    // Deduplicate by lowercase executable basename
    let mut seen_basenames = std::collections::HashSet::new();
    let mut deduped = Vec::new();

    for app in apps {
        let base = Path::new(&app.executable)
            .file_name()
            .map(|f| f.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| app.executable.to_lowercase());

        if seen_basenames.insert(base) {
            deduped.push(app);
        }
    }

    // Sort alphabetically by name
    deduped.sort_by(|a, b| a.name.cmp(&b.name));

    // Cap at 64 entries
    if deduped.len() > 64 {
        deduped.truncate(64);
    }

    deduped
}

pub fn list_running_apps() -> Vec<RunningApp> {
    if cfg!(target_os = "linux") {
        scan_running_apps_from(Path::new("/proc"))
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-proc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[test]
    fn test_missing_proc_dir() {
        let dir = fixture("missing");
        let missing = dir.join("nonexistent");
        let apps = scan_running_apps_from(&missing);
        assert!(apps.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_kernel_thread_filtered() {
        let proc_dir = fixture("kthread");
        let p1 = proc_dir.join("123");
        fs::create_dir(&p1).unwrap();
        fs::write(p1.join("comm"), "kworker/0:1").unwrap();

        let p2 = proc_dir.join("456");
        fs::create_dir(&p2).unwrap();
        fs::write(p2.join("comm"), "firefox").unwrap();
        fs::write(p2.join("cmdline"), b"/usr/bin/firefox\0--private").unwrap();

        let apps = scan_running_apps_from(&proc_dir);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "firefox");
        assert_eq!(apps[0].executable, "/usr/bin/firefox");
        let _ = fs::remove_dir_all(&proc_dir);
    }

    #[test]
    fn test_deduplication() {
        let proc_dir = fixture("dedup");
        let p1 = proc_dir.join("101");
        fs::create_dir(&p1).unwrap();
        fs::write(p1.join("comm"), "chrome-one").unwrap();
        fs::write(p1.join("cmdline"), b"/usr/bin/google-chrome\0").unwrap();

        let p2 = proc_dir.join("102");
        fs::create_dir(&p2).unwrap();
        fs::write(p2.join("comm"), "chrome-two").unwrap();
        fs::write(p2.join("cmdline"), b"/opt/google-chrome\0").unwrap();

        let apps = scan_running_apps_from(&proc_dir);
        assert_eq!(apps.len(), 1);
        let _ = fs::remove_dir_all(&proc_dir);
    }
}
