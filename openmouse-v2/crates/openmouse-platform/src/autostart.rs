use std::fs;
use std::path::{Path, PathBuf};

pub const AUTOSTART_ARG: &str = "--autostart";
#[cfg(target_os = "macos")]
pub const LAUNCH_AGENT_LABEL: &str = "app.openmouse.desktop";

pub fn is_autostart_arg(args: &[String]) -> bool {
    args.iter().any(|a| a == AUTOSTART_ARG)
}

pub fn current_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("openmouse"))
}

pub fn render_desktop_entry(exe: &Path, args: &[&str]) -> String {
    let mut exec = exe.to_string_lossy().into_owned();
    for a in args {
        exec.push(' ');
        exec.push_str(a);
    }
    format!("[Desktop Entry]\nType=Application\nName=OpenMouse\nExec={exec}\nX-GNOME-Autostart-enabled=true\nHidden=false\nNoDisplay=false\nComment=OpenMouse Desktop\nTerminal=false\nCategories=Utility;\n")
}

#[cfg(target_os = "macos")]
pub fn render_launch_agent(exe: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n<key>Label</key><string>{LAUNCH_AGENT_LABEL}</string>\n<key>ProgramArguments</key>\n<array>\n<string>{}</string>\n<string>{AUTOSTART_ARG}</string>\n</array>\n<key>RunAtLoad</key><true/>\n<key>KeepAlive</key><false/>\n</dict>\n</plist>\n",
        exe.to_string_lossy()
    )
}

fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(target_os = "linux")]
pub fn autostart_file() -> PathBuf {
    home_dir().join(".config/autostart/openmouse.desktop")
}

#[cfg(target_os = "macos")]
pub fn launch_agent_file() -> PathBuf {
    home_dir().join("Library/LaunchAgents").join(format!("{LAUNCH_AGENT_LABEL}.plist"))
}

pub fn target_path() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    { Some(autostart_file()) }
    #[cfg(target_os = "macos")]
    { Some(launch_agent_file()) }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    { None }
}

pub fn enable(exe: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let path = autostart_file();
        if let Some(parent) = path.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        fs::write(&path, render_desktop_entry(exe, &[AUTOSTART_ARG])).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let path = launch_agent_file();
        if let Some(parent) = path.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        fs::write(&path, render_launch_agent(exe)).map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        let value = format!("\"{}\" {AUTOSTART_ARG}", exe.to_string_lossy());
        let status = std::process::Command::new("reg")
            .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "OpenMouse", "/t", "REG_SZ", "/d", &value, "/f"])
            .status().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("reg add failed: {status}")) }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = exe;
        Err("autostart unsupported on this platform".into())
    }
}

pub fn disable() -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        if let Some(path) = target_path() {
            match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        } else { Err("no autostart path".into()) }
    }
    #[cfg(windows)]
    {
        let status = std::process::Command::new("reg")
            .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "OpenMouse", "/f"])
            .status().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("reg delete failed: {status}")) }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err("autostart unsupported on this platform".into())
    }
}

pub fn is_enabled() -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        target_path().map(|p| p.exists()).unwrap_or(false)
    }
    #[cfg(windows)]
    {
        std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "OpenMouse"])
            .status().map(|s| s.success()).unwrap_or(false)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn autostart_arg_is_exact() {
        assert!(is_autostart_arg(&["openmouse".into(), "--autostart".into()]));
        assert!(!is_autostart_arg(&["openmouse".into(), "--autostart=true".into()]));
        assert!(!is_autostart_arg(&["--autostartx".into()]));
        assert!(!is_autostart_arg(&[]));
    }
    #[test]
    fn autostart_desktop_entry_renders() {
        let s = render_desktop_entry(Path::new("/usr/bin/openmouse"), &[AUTOSTART_ARG]);
        assert!(s.starts_with("[Desktop Entry]"));
        assert!(s.contains("Exec=/usr/bin/openmouse --autostart"));
        assert!(s.contains("X-GNOME-Autostart-enabled=true"));
    }
    #[test]
    fn autostart_enable_disable_round_trip() {
        // HOME is process-wide; restore it immediately after.
        let saved_home = std::env::var("HOME").ok();
        let dir = std::env::temp_dir().join(format!("openmouse-autostart-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        std::env::set_var("HOME", &dir);
        let exe = Path::new("/usr/bin/openmouse");
        let result = enable(exe);
        let enabled = is_enabled();
        let file = target_path().expect("target path");
        let content = fs::read_to_string(&file).unwrap_or_default();
        let disabled = disable();
        let still = is_enabled();
        match saved_home {
            Some(h) => std::env::set_var("HOME", h),
            None => std::env::remove_var("HOME"),
        }
        let _ = fs::remove_dir_all(&dir);
        result.expect("enable");
        assert!(enabled, "is_enabled after enable");
        assert!(content.contains("Exec=/usr/bin/openmouse --autostart"), "{content}");
        disabled.expect("disable");
        assert!(!still, "not enabled after disable");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn autostart_plist_renders() {
        let s = render_launch_agent(Path::new("/Applications/OpenMouse.app/Contents/MacOS/OpenMouse"));
        assert!(s.contains(LAUNCH_AGENT_LABEL));
        assert!(s.contains("--autostart"));
        assert!(s.contains("<key>RunAtLoad</key><true/>"));
    }
}
