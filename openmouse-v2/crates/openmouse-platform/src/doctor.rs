//! Read-only end-user diagnostics (`omctl doctor`, Settings health strip).
//! Never opens hidraw devices: permission checks use metadata + sysfs only,
//! preserving single-HID ownership by `openmoused`.

use crate::packaging::UDEV_RULES;
use crate::updater::{BINARY_NAMES, InstallKind, UdevStatus, check_udev_drift, detect_install_kind};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus { Ok, Warn, Fail }

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DoctorCheck {
    pub id: &'static str,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
    pub fix_hint: Option<String>,
}

impl DoctorCheck {
    fn new(id: &'static str, label: &str, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self { id, label: label.into(), status, detail: detail.into(), fix_hint: None }
    }
    fn hint(mut self, h: impl Into<String>) -> Self { self.fix_hint = Some(h.into()); self }
}

pub const SUPPORTED_VENDORS: [&str; 9] = ["046d", "1532", "1d57", "3434", "3710", "373b", "3837", "4653", "feed"];

fn home_dir() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_default()) }

pub fn path_in_path(path_env: &str, dir: &Path) -> bool {
    path_env.split(':').any(|p| p == dir.to_string_lossy())
}

pub fn parse_hid_vendor(uevent: &str) -> Option<String> {
    for line in uevent.lines() {
        if let Some(rest) = line.strip_prefix("HID_ID=") {
            // HID_ID=bus:vendor:product
            let vendor = rest.split(':').nth(1)?;
            if vendor.is_empty() || !vendor.chars().all(|c| c.is_ascii_hexdigit()) { continue; }
            if let Ok(v) = u32::from_str_radix(vendor, 16) { return Some(format!("{v:04x}")); }
        }
    }
    None
}

/// Permission bits include a read+write grant for someone (owner/group/other).
pub fn mode_grants_rw(mode: u32) -> bool { mode & 0o666 == 0o666 || mode & 0o606 == 0o606 || mode & 0o660 == 0o660 }

fn systemctl(args: &[&str]) -> Option<String> {
    let out = Command::new("systemctl").args(args).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() { Some(s) } else if s.is_empty() { None } else { Some(s) }
}

fn install_check(kind: &InstallKind) -> DoctorCheck {
    let dir = kind.bin_dir();
    let missing: Vec<&str> = BINARY_NAMES.iter().filter(|n| !dir.join(n).exists()).copied().collect();
    match kind {
        InstallKind::SystemPackage { manager, .. } => DoctorCheck::new("install", "Install layout", CheckStatus::Ok,
            format!("system package ({manager}) in {}", dir.display()))
            .hint("Update with: sudo pacman -Syu"),
        InstallKind::UserLocal(_) if missing.is_empty() => DoctorCheck::new("install", "Install layout", CheckStatus::Ok,
            format!("user install in {}", dir.display())),
        InstallKind::UserLocal(_) => DoctorCheck::new("install", "Install layout", CheckStatus::Fail,
            format!("missing binaries in {}: {}", dir.display(), missing.join(", ")))
            .hint("Re-run the installer: ./packaging/linux/install-linux.sh --from-release".to_string()),
        InstallKind::Custom(_) => DoctorCheck::new("install", "Install layout", CheckStatus::Warn,
            format!("custom install dir {}; self-update targets {}", dir.display(), default_user_bin().display())),
    }
}

pub fn default_user_bin() -> PathBuf { home_dir().join(".local/bin") }

fn path_check(kind: &InstallKind) -> DoctorCheck {
    let bin = default_user_bin();
    let path_env = std::env::var("PATH").unwrap_or_default();
    if path_in_path(&path_env, &bin) || matches!(kind, InstallKind::SystemPackage { .. }) {
        DoctorCheck::new("path", "PATH", CheckStatus::Ok, format!("{} is on PATH", bin.display()))
    } else {
        DoctorCheck::new("path", "PATH", CheckStatus::Warn, format!("{} is not on PATH", bin.display()))
            .hint("export PATH=\"$HOME/.local/bin:$PATH\" # add to ~/.bashrc or ~/.config/fish/config.fish".to_string())
    }
}

fn daemon_check() -> DoctorCheck {
    let active = systemctl(&["--user", "is-active", "openmoused.service"]);
    let enabled = systemctl(&["--user", "is-enabled", "openmoused.service"]);
    let dir = crate::single_instance::default_dir();
    let sock = dir.join("openmouse-daemon.sock");
    let holder = crate::single_instance::ProcessLock::describe_holder(&dir, "daemon");
    match (active.as_deref(), sock.exists()) {
        (Some("active"), true) => DoctorCheck::new("daemon", "Daemon service", CheckStatus::Ok,
            format!("openmoused.service active, enabled={}", enabled.as_deref().unwrap_or("?"))),
        (Some("active"), false) => DoctorCheck::new("daemon", "Daemon service", CheckStatus::Warn,
            "service active but daemon socket is missing".to_string())
            .hint("journalctl --user -u openmoused -n 20 --no-pager".to_string()),
        _ => DoctorCheck::new("daemon", "Daemon service", CheckStatus::Warn,
            format!("openmoused.service is not active{}; socket {}",
                holder.map(|h| format!(" (lock held by {h})")).unwrap_or_default(),
                if sock.exists() { "present" } else { "missing" }))
            .hint("systemctl --user enable --now openmoused.service".to_string()),
    }
}

pub fn udev_check_from(status: UdevStatus) -> DoctorCheck {
    match status {
        UdevStatus::UpToDate => DoctorCheck::new("udev", "uDEV rules", CheckStatus::Ok, "99-openmouse.rules is up to date"),
        UdevStatus::Missing => DoctorCheck::new("udev", "uDEV rules", CheckStatus::Fail, "99-openmouse.rules is not installed")
            .hint(fix_udev_command().join("; ")),
        UdevStatus::Outdated => DoctorCheck::new("udev", "uDEV rules", CheckStatus::Warn, "installed 99-openmouse.rules differs from the bundled rules")
            .hint(fix_udev_command().join("; ")),
        UdevStatus::UnsupportedOs => DoctorCheck::new("udev", "uDEV rules", CheckStatus::Warn, "uDEV rules are only checked on Linux"),
    }
}

fn hidraw_check() -> DoctorCheck {
    let Ok(entries) = fs::read_dir("/dev") else {
        return DoctorCheck::new("hidraw", "HID permissions", CheckStatus::Warn, "cannot scan /dev/hidraw*");
    };
    let mut supported = 0usize;
    let mut denied = 0usize;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("hidraw") { continue; }
        let uevent_path = Path::new("/sys/class/hidraw").join(&name).join("device/uevent");
        let Ok(uevent) = fs::read_to_string(&uevent_path) else { continue };
        let Some(vendor) = parse_hid_vendor(&uevent) else { continue };
        if !SUPPORTED_VENDORS.contains(&vendor.as_str()) { continue; }
        supported += 1;
        let mode = e.metadata().map(|m| m.permissions().mode()).unwrap_or(0);
        if !mode_grants_rw(mode) { denied += 1; }
    }
    if supported == 0 {
        DoctorCheck::new("hidraw", "HID permissions", CheckStatus::Warn, "no supported hidraw devices detected (mouse asleep/off?)")
    } else if denied > 0 {
        DoctorCheck::new("hidraw", "HID permissions", CheckStatus::Warn,
            format!("{denied}/{supported} supported hidraw devices lack read/write access"))
            .hint(fix_udev_command().join("; "))
    } else {
        DoctorCheck::new("hidraw", "HID permissions", CheckStatus::Ok,
            format!("{supported} supported hidraw device(s) accessible"))
    }
}

fn desktop_check() -> DoctorCheck {
    let home = home_dir();
    let local = home.join(".local/share/applications/openmouse.desktop");
    let sys = Path::new("/usr/share/applications/openmouse.desktop");
    let icon_local = home.join(".local/share/icons/hicolor/scalable/apps/openmouse.svg");
    let icon_sys = Path::new("/usr/share/icons/hicolor/scalable/apps/openmouse.svg");
    if local.exists() || sys.exists() {
        let icon = if icon_local.exists() || icon_sys.exists() { "icon installed" } else { "icon missing" };
        DoctorCheck::new("desktop", "Desktop entry", CheckStatus::Ok, format!("openmouse.desktop installed; {icon}"))
    } else {
        DoctorCheck::new("desktop", "Desktop entry", CheckStatus::Warn, "openmouse.desktop is not installed")
            .hint("Re-run the installer to install the desktop entry".to_string())
    }
}

fn display_check() -> DoctorCheck {
    let has_display = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
    let vulkan = fs::read_dir("/usr/share/vulkan/icd.d").map(|mut d| d.next().is_some()).unwrap_or(false);
    match (has_display, vulkan) {
        (true, true) => DoctorCheck::new("display", "Display & GPU", CheckStatus::Ok, "graphical session and Vulkan ICD present"),
        (true, false) => DoctorCheck::new("display", "Display & GPU", CheckStatus::Warn, "graphical session present but no Vulkan ICD in /usr/share/vulkan/icd.d"),
        _ => DoctorCheck::new("display", "Display & GPU", CheckStatus::Warn, "no WAYLAND_DISPLAY/DISPLAY detected (headless session?)"),
    }
}

pub fn run_doctor() -> Vec<DoctorCheck> {
    let kind = detect_install_kind();
    vec![
        install_check(&kind),
        path_check(&kind),
        daemon_check(),
        udev_check_from(check_udev_drift()),
        hidraw_check(),
        desktop_check(),
        display_check(),
    ]
}

pub fn has_fail(checks: &[DoctorCheck]) -> bool { checks.iter().any(|c| c.status == CheckStatus::Fail) }

pub fn fix_udev_command() -> Vec<String> {
    vec![
        "pkexec install -Dm644 99-openmouse.rules /etc/udev/rules.d/99-openmouse.rules".to_string(),
        "pkexec udevadm control --reload-rules".to_string(),
        "pkexec udevadm trigger --subsystem-match=hidraw".to_string(),
    ]
}

fn which(prog: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| Path::new(d).join(prog).is_file())
}

/// Write the bundled rules to a temp file and install them elevated (pkexec on
/// graphical sessions, sudo on a TTY), then reload udev. Human-only auth.
pub fn run_fix_udev_elevated() -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!("99-openmouse-{}.rules", std::process::id()));
    fs::write(&tmp, UDEV_RULES).map_err(|e| e.to_string())?;
    let result = (|| {
        let graphical = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
        use std::io::IsTerminal;
        let elevator: Vec<&str> = if !std::io::stdin().is_terminal() && graphical && which("pkexec") {
            vec!["pkexec"]
        } else if which("sudo") {
            vec!["sudo"]
        } else if graphical && which("pkexec") {
            vec!["pkexec"]
        } else {
            return Err(format!("no elevation helper found; run manually:\n{}", fix_udev_command().join("\n")));
        };
        let install = Command::new(elevator[0]).arg("install").arg("-Dm644").arg(&tmp)
            .arg("/etc/udev/rules.d/99-openmouse.rules").status().map_err(|e| e.to_string())?;
        if !install.success() { return Err("elevated udev install failed".into()); }
        for args in [&["control", "--reload-rules"][..], &["trigger", "--subsystem-match=hidraw"][..]] {
            let _ = Command::new(elevator[0]).arg("udevadm").args(args).status();
        }
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_parse_hid_vendor() {
        assert_eq!(parse_hid_vendor("HID_ID=0003:0000046D:0000C547\n").as_deref(), Some("046d"));
        assert_eq!(parse_hid_vendor("HID_ID=0003:00000001:00000002\n").as_deref(), Some("0001"));
        assert!(parse_hid_vendor("DRIVER=usbhid\n").is_none());
        assert!(parse_hid_vendor("HID_ID=bad\n").is_none());
    }

    #[test]
    fn doctor_mode_and_path() {
        assert!(mode_grants_rw(0o666));
        assert!(mode_grants_rw(0o660));
        assert!(!mode_grants_rw(0o600));
        assert!(!mode_grants_rw(0o644));
        assert!(path_in_path("/usr/bin:/home/u/.local/bin", Path::new("/home/u/.local/bin")));
        assert!(!path_in_path("/usr/bin", Path::new("/home/u/.local/bin")));
        assert!(!path_in_path("", Path::new("/home/u/.local/bin")));
    }

    #[test]
    fn doctor_udev_check_mapping() {
        assert_eq!(udev_check_from(UdevStatus::UpToDate).status, CheckStatus::Ok);
        assert_eq!(udev_check_from(UdevStatus::Missing).status, CheckStatus::Fail);
        assert_eq!(udev_check_from(UdevStatus::Outdated).status, CheckStatus::Warn);
        let fix = udev_check_from(UdevStatus::Missing).fix_hint.expect("hint");
        assert!(fix.contains("pkexec install"), "{fix}");
        let cmds = fix_udev_command();
        assert!(cmds.iter().any(|c| c.contains("udevadm control --reload-rules")), "{cmds:?}");
    }

    #[test]
    fn doctor_run_shape() {
        let checks = run_doctor();
        assert!(checks.len() >= 6, "{checks:?}");
        let mut ids: Vec<&str> = checks.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), checks.len(), "unique ids: {ids:?}");
        let json = serde_json::to_string(&checks).expect("serialize");
        assert!(json.contains("\"install\""), "{json}");
    }
}
