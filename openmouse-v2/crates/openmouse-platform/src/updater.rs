use crate::http::get_bytes_capped;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const DEFAULT_UPDATE_URL: &str =
    "https://github.com/OpenMouse-Project/Desktop/releases/latest/download/latest.json";

/// `OPENMOUSE_UPDATE_URL` overrides the default GitHub `latest.json`.
pub fn resolve_update_url() -> String {
    match std::env::var("OPENMOUSE_UPDATE_URL") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => DEFAULT_UPDATE_URL.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub platforms: std::collections::BTreeMap<String, PlatformAsset>,
}

/// Fetch `latest.json`; `Ok(Some)` only when it is newer than `current`.
pub fn check_for_update(agent: &ureq::Agent, current: &str) -> Result<Option<UpdateInfo>, String> {
    check_for_update_at(agent, &resolve_update_url(), current)
}

pub fn check_for_update_at(agent: &ureq::Agent, url: &str, current: &str) -> Result<Option<UpdateInfo>, String> {
    let info: UpdateInfo = crate::http::get_json_capped(agent, url, 1 << 20)?;
    if is_newer_version(&info.version, current) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

pub fn parse_version(v: &str) -> Vec<u32> {
    v.split('.').map(|part| part.parse::<u32>().unwrap_or(0)).collect()
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y { return x > y; }
    }
    false
}

pub fn sanitize_version_token(v: &str) -> String {
    v.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> bool {
    let expected = expected_hex.trim();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) { return false; }
    sha256_hex(bytes).eq_ignore_ascii_case(expected)
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

pub fn download_and_verify(
    agent: &ureq::Agent,
    url: &str,
    dest_path: &Path,
    expected_hex: &str,
    max_bytes: usize,
) -> Result<PathBuf, String> {
    if let Ok(existing) = fs::read(dest_path) {
        if verify_sha256_hex(&existing, expected_hex) {
            return Ok(dest_path.to_path_buf());
        }
    }
    let part = part_path(dest_path);
    let attempt = (|| -> Result<(), String> {
        let bytes = get_bytes_capped(agent, url, max_bytes)?;
        if bytes.is_empty() { return Err("empty download body".into()); }
        if !verify_sha256_hex(&bytes, expected_hex) {
            return Err("sha256 mismatch".into());
        }
        if let Some(parent) = dest_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        fs::write(&part, &bytes).map_err(|e| e.to_string())?;
        fs::rename(&part, dest_path).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if attempt.is_err() {
        let _ = fs::remove_file(&part);
    }
    attempt?;
    Ok(dest_path.to_path_buf())
}


// --- Self-update apply pipeline (safe extract, atomic swap, rollback) ---

pub const BINARY_NAMES: [&str; 3] = ["openmoused", "omctl", "openmouse"];
pub const MAX_TARBALL_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    UserLocal(PathBuf),
    SystemPackage { manager: &'static str, bin_dir: PathBuf },
    Custom(PathBuf),
}

impl InstallKind {
    pub fn bin_dir(&self) -> &Path {
        match self {
            InstallKind::UserLocal(p) | InstallKind::Custom(p) => p,
            InstallKind::SystemPackage { bin_dir, .. } => bin_dir,
        }
    }
    pub fn manager_name(&self) -> &'static str {
        match self {
            InstallKind::UserLocal(_) => "user",
            InstallKind::SystemPackage { manager, .. } => manager,
            InstallKind::Custom(_) => "custom",
        }
    }
    pub fn is_system_package(&self) -> bool { matches!(self, InstallKind::SystemPackage { .. }) }
    pub fn package_hint(&self) -> String {
        match self {
            InstallKind::SystemPackage { manager, .. } if *manager == "pacman" =>
                "Installed by pacman/AUR; update with: sudo pacman -Syu (or paru -Syu openmouse)".to_string(),
            InstallKind::SystemPackage { .. } =>
                "Installed by your package manager; use it to update.".to_string(),
            _ => String::new(),
        }
    }
}

pub fn classify_install(exe: &Path, pacman_managed: bool, home: Option<&Path>) -> InstallKind {
    let bin_dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    if pacman_managed || bin_dir == Path::new("/usr/bin") || bin_dir.starts_with("/usr") {
        return InstallKind::SystemPackage { manager: "pacman", bin_dir };
    }
    if let Some(home) = home {
        if bin_dir == home.join(".local/bin") { return InstallKind::UserLocal(bin_dir); }
    }
    if bin_dir.to_string_lossy().contains(".local") { return InstallKind::UserLocal(bin_dir); }
    InstallKind::Custom(bin_dir)
}

pub fn pacman_managed() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(rd) = fs::read_dir("/var/lib/pacman/local") {
            return rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("openmouse"));
        }
    }
    false
}

pub fn detect_install_kind() -> InstallKind {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("omctl"));
    let home = std::env::var("HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
    classify_install(&exe, pacman_managed(), home.as_deref())
}

pub fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    { "linux-aarch64" }
    #[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
    { "linux-x86_64" }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdevStatus { UpToDate, Missing, Outdated, UnsupportedOs }

fn normalize_rules(text: &str) -> Vec<String> {
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

pub fn check_udev_drift_at(etc: &Path, system: &Path) -> UdevStatus {
    let want = normalize_rules(crate::packaging::UDEV_RULES);
    for candidate in [etc, system] {
        if let Ok(text) = fs::read_to_string(candidate) {
            return if normalize_rules(&text) == want { UdevStatus::UpToDate } else { UdevStatus::Outdated };
        }
    }
    UdevStatus::Missing
}

pub fn check_udev_drift() -> UdevStatus {
    #[cfg(not(target_os = "linux"))]
    { return UdevStatus::UnsupportedOs; }
    #[cfg(target_os = "linux")]
    check_udev_drift_at(Path::new("/etc/udev/rules.d/99-openmouse.rules"), Path::new("/usr/lib/udev/rules.d/99-openmouse.rules"))
}

#[derive(Debug, Clone)]
pub struct StagedRelease {
    pub root: PathBuf,
    pub bin_dir: PathBuf,
    pub share_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct AppliedUpdate {
    pub installed: Vec<PathBuf>,
    pub target_bin_dir: PathBuf,
    pub restarted: bool,
}

fn with_suffix(dir: &Path, name: &str, suffix: &str) -> PathBuf { dir.join(format!("{name}{suffix}")) }

fn lexical_join(base: &Path, rel: &Path) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for c in rel.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir => { if !out.pop() { return None; } }
            _ => return None,
        }
    }
    Some(out)
}

fn find_bin_dir(root: &Path, depth: usize) -> Option<PathBuf> {
    if BINARY_NAMES.iter().all(|n| root.join(n).is_file()) { return Some(root.to_path_buf()); }
    if depth == 0 { return None; }
    let mut dirs: Vec<PathBuf> = fs::read_dir(root).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for d in dirs {
        if let Some(found) = find_bin_dir(&d, depth - 1) { return Some(found); }
    }
    None
}

pub fn parse_tar_and_extract_safe(archive_path: &Path, stage_dir: &Path) -> Result<StagedRelease, String> {
    let file = fs::File::open(archive_path).map_err(|e| format!("open archive: {e}"))?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    fs::create_dir_all(stage_dir).map_err(|e| e.to_string())?;
    let stage_abs = fs::canonicalize(stage_dir).map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for entry in archive.entries().map_err(|e| format!("read archive: {e}"))? {
        let mut entry = entry.map_err(|e| format!("read entry: {e}"))?;
        count += 1;
        if count > 512 { return Err("archive has too many entries".into()); }
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if path.is_absolute() { return Err(format!("unsafe absolute path in archive: {}", path.display())); }
        if path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
            return Err(format!("unsafe path in archive: {}", path.display()));
        }
        match entry.header().entry_type() {
            tar::EntryType::Regular | tar::EntryType::Directory | tar::EntryType::GNULongName | tar::EntryType::GNULongLink => {}
            tar::EntryType::Symlink | tar::EntryType::Link => {
                let link = entry.link_name().map_err(|e| e.to_string())?.ok_or("link entry without target")?;
                if link.is_absolute() { return Err(format!("unsafe absolute link target: {}", link.display())); }
                let parent_rel = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let resolved = lexical_join(&stage_abs.join(&parent_rel), &link)
                    .ok_or_else(|| "link target escapes staging dir".to_string())?;
                if !resolved.starts_with(&stage_abs) { return Err("link target escapes staging dir".into()); }
            }
            other => return Err(format!("unsupported archive entry type: {other:?}")),
        }
        match entry.unpack_in(stage_dir) { Ok(_) => {}, Err(e) => return Err(format!("failed to extract {}: {e}", path.display())) }
    }
    let bin_dir = find_bin_dir(stage_dir, 3).ok_or_else(|| "staged release is missing binaries (openmoused, omctl, openmouse)".to_string())?;
    let root = bin_dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| stage_dir.to_path_buf());
    let share_dir = root.join("share");
    Ok(StagedRelease { root, bin_dir, share_dir: if share_dir.is_dir() { Some(share_dir) } else { None } })
}

fn has_elf_magic(path: &Path) -> bool {
    let mut buf = [0u8; 4];
    match fs::File::open(path).and_then(|mut f| f.read_exact(&mut buf)) {
        Ok(()) => buf == [0x7f, b'E', b'L', b'F'],
        Err(_) => false,
    }
}

fn validate_binary(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() == 0 { return Err(format!("{} is empty", path.display())); }
    #[cfg(target_os = "linux")]
    if !has_elf_magic(path) { return Err(format!("{} is not an ELF binary", path.display())); }
    Ok(())
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    { let _ = path; }
}

fn systemctl_user(args: &[&str]) -> Result<(), String> {
    let status = Command::new("systemctl").arg("--user").args(args).status().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(format!("systemctl --user {} failed ({status})", args.join(" "))) }
}

fn restart_daemon() -> Result<(), String> {
    let _ = systemctl_user(&["daemon-reload"]);
    systemctl_user(&["restart", "openmoused.service"])?;
    for _ in 0..50 {
        let out = Command::new("systemctl").args(["--user", "is-active", "openmoused.service"]).output().map_err(|e| e.to_string())?;
        if String::from_utf8_lossy(&out.stdout).trim() == "active" { return Ok(()); }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("openmoused.service did not become active within 5s".into())
}

pub fn has_rollback_backup(target_bin_dir: &Path) -> bool {
    BINARY_NAMES.iter().any(|n| with_suffix(target_bin_dir, n, ".prev").exists())
}

pub fn rollback_update(target_bin_dir: &Path) -> Result<(), String> {
    if !has_rollback_backup(target_bin_dir) { return Err("no rollback backup (.prev) binaries found".into()); }
    for name in BINARY_NAMES {
        let prev = with_suffix(target_bin_dir, name, ".prev");
        let live = target_bin_dir.join(name);
        if prev.exists() {
            if live.exists() { let _ = fs::remove_file(&live); }
            fs::rename(&prev, &live).map_err(|e| format!("rollback {name}: {e}"))?;
            set_executable(&live);
        }
    }
    Ok(())
}

pub fn apply_staged_update(staged: &StagedRelease, target_bin_dir: &Path, restart: bool) -> Result<AppliedUpdate, String> {
    for name in BINARY_NAMES { validate_binary(&staged.bin_dir.join(name))?; }
    if target_bin_dir == Path::new("/usr/bin") {
        return Err("refusing to overwrite system-managed /usr/bin (pacman/AUR install); update via your package manager".into());
    }
    fs::create_dir_all(target_bin_dir).map_err(|e| e.to_string())?;
    for name in BINARY_NAMES {
        let src = staged.bin_dir.join(name);
        let tmp = with_suffix(target_bin_dir, name, ".new");
        let _ = fs::remove_file(&tmp);
        fs::copy(&src, &tmp).map_err(|e| format!("stage {name}: {e}"))?;
        set_executable(&tmp);
        if let Err(e) = validate_binary(&tmp) { let _ = fs::remove_file(&tmp); return Err(e); }
    }
    let swap = (|| -> Result<(), String> {
        for name in BINARY_NAMES {
            let live = target_bin_dir.join(name);
            let prev = with_suffix(target_bin_dir, name, ".prev");
            let tmp = with_suffix(target_bin_dir, name, ".new");
            if live.exists() {
                let _ = fs::remove_file(&prev);
                fs::rename(&live, &prev).map_err(|e| format!("backup {name}: {e}"))?;
            }
            fs::rename(&tmp, &live).map_err(|e| format!("install {name}: {e}"))?;
        }
        Ok(())
    })();
    if let Err(e) = swap {
        for name in BINARY_NAMES { let _ = fs::remove_file(with_suffix(target_bin_dir, name, ".new")); }
        let _ = rollback_update(target_bin_dir);
        return Err(e);
    }
    if let Some(share) = &staged.share_dir {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            copy_if_exists(&share.join("openmoused.service"), &home.join(".config/systemd/user/openmoused.service"));
            copy_if_exists(&share.join("openmouse.desktop"), &home.join(".local/share/applications/openmouse.desktop"));
        }
    }
    let mut restarted = false;
    if restart {
        match restart_daemon() {
            Ok(()) => restarted = true,
            Err(e) => {
                let _ = rollback_update(target_bin_dir);
                let _ = restart_daemon();
                return Err(format!("daemon restart failed after update ({e}); previous binaries restored"));
            }
        }
    }
    Ok(AppliedUpdate {
        installed: BINARY_NAMES.iter().map(|n| target_bin_dir.join(n)).collect(),
        target_bin_dir: target_bin_dir.to_path_buf(),
        restarted,
    })
}

fn copy_if_exists(src: &Path, dst: &Path) {
    if src.is_file() {
        if let Some(parent) = dst.parent() { let _ = fs::create_dir_all(parent); }
        let _ = fs::copy(src, dst);
    }
}

pub fn fetch_latest(agent: &ureq::Agent, url: &str) -> Result<UpdateInfo, String> {
    crate::http::get_json_capped(agent, url, 1 << 20)
}

pub fn download_and_apply_update(
    agent: &ureq::Agent,
    info: &UpdateInfo,
    work_dir: &Path,
    target_bin_dir: &Path,
    restart: bool,
) -> Result<AppliedUpdate, String> {
    let key = current_platform_key();
    let asset = info.platforms.get(key).ok_or_else(|| format!("no release asset for platform {key}"))?;
    let file_name = asset.url.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("openmouse-release.tar.gz").to_string();
    let dest = work_dir.join(sanitize_version_token(&file_name));
    download_and_verify(agent, &asset.url, &dest, &asset.sha256, MAX_TARBALL_BYTES)?;
    let stage_dir = work_dir.join(format!("staged-{}", sanitize_version_token(&info.version)));
    let staged = parse_tar_and_extract_safe(&dest, &stage_dir)?;
    apply_staged_update(&staged, target_bin_dir, restart)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::serve_once;

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-updater-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[test]
    fn updater_version_compare() {
        assert!(is_newer_version("2.0.0", "1.9.9"));
        assert!(is_newer_version("1.0.1", "1.0"));
        assert!(!is_newer_version("1.0", "1.0.0"));
        assert!(!is_newer_version("1.0", "2.0"));
        assert!(is_newer_version("1.x.3", "1.0.2"));
    }
    #[test]
    fn updater_sanitize_and_verify() {
        assert_eq!(sanitize_version_token("v2.0/../x"), "v2.0..x");
        assert_eq!(sanitize_version_token("1.2.3-beta_4"), "1.2.3-beta_4");
        let h = sha256_hex(b"abc");
        assert!(verify_sha256_hex(b"abc", &h.to_uppercase()));
        assert!(!verify_sha256_hex(b"abc", "zz"));
        assert!(!verify_sha256_hex(b"abd", &h));
    }
    #[test]
    fn updater_check_parses_latest_json() {
        let body = br#"{"version":"9.9.9","platforms":{"linux-x86_64":{"url":"https://example.invalid/a.tarball","sha256":"abc"}}}"#;
        let url = serve_once("200 OK", body);
        let found = check_for_update_at(&crate::http::agent(), &url, "2.0.0").expect("check");
        assert_eq!(found.expect("newer").version, "9.9.9");
        let url2 = serve_once("200 OK", body);
        assert!(check_for_update_at(&crate::http::agent(), &url2, "9.9.9").expect("check").is_none(), "same version is not newer");
        assert!(DEFAULT_UPDATE_URL.contains("github.com/OpenMouse-Project/Desktop/releases/latest/download/latest.json"));
    }
    #[test]
    fn updater_download_valid() {
        let body = b"release-bytes";
        let url = serve_once("200 OK", body);
        let dir = tempdir("valid");
        let dest = dir.join("app.bin");
        let h = sha256_hex(body);
        let out = download_and_verify(&crate::http::agent(), &url, &dest, &h, 1 << 20).expect("download");
        assert_eq!(fs::read(&out).expect("read"), body);
        assert!(!part_path(&dest).exists());
    }
    #[test]
    fn updater_bad_hash_cleans_part() {
        let url = serve_once("200 OK", b"release-bytes");
        let dir = tempdir("badhash");
        let dest = dir.join("app.bin");
        let r = download_and_verify(&crate::http::agent(), &url, &dest, &"0".repeat(64), 1 << 20);
        assert!(r.is_err());
        assert!(!part_path(&dest).exists());
        assert!(!dest.exists());
    }
    #[test]
    fn updater_404_and_empty_and_limit() {
        let dir = tempdir("errs");
        let h = sha256_hex(b"x");
        let url404 = serve_once("404 Not Found", b"nope");
        assert!(download_and_verify(&crate::http::agent(), &url404, &dir.join("a.bin"), &h, 1 << 20).is_err());
        let url_empty = serve_once("200 OK", b"");
        assert!(download_and_verify(&crate::http::agent(), &url_empty, &dir.join("b.bin"), &h, 1 << 20).is_err());
        let url_big = serve_once("200 OK", b"0123456789");
        assert!(download_and_verify(&crate::http::agent(), &url_big, &dir.join("c.bin"), &h, 4).is_err());
        assert!(!part_path(&dir.join("c.bin")).exists());
    }
    #[test]
    fn updater_reuses_verified_dest() {
        let dir = tempdir("reuse");
        let dest = dir.join("app.bin");
        fs::write(&dest, b"already").expect("seed");
        let h = sha256_hex(b"already");
        let out = download_and_verify(&crate::http::agent(), "http://127.0.0.1:9/nope", &dest, &h, 1 << 20).expect("reuse");
        assert_eq!(out, dest);
    }
}


#[cfg(test)]
mod apply_tests {
    use super::*;

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openmouse-apply-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    fn elf_bytes(tag: &str) -> Vec<u8> {
        let mut v = vec![0x7f, b'E', b'L', b'F'];
        v.extend_from_slice(tag.as_bytes());
        v
    }

    fn make_tar(dir: &Path, entries: &[(&str, Vec<u8>)]) -> PathBuf {
        let path = dir.join("release.tar.gz");
        let file = fs::File::create(&path).expect("create tar");
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        for (name, data) in entries {
            let mut header = tar::Header::new_old();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_entry_type(tar::EntryType::Regular);
            builder.append_data(&mut header, name, data.as_slice()).expect("append");
        }
        builder.into_inner().expect("finish").finish().expect("gz finish");
        path
    }

    fn release_tar(dir: &Path) -> PathBuf {
        make_tar(dir, &[
            ("openmouse/bin/openmoused", elf_bytes("new-daemon")),
            ("openmouse/bin/omctl", elf_bytes("new-cli")),
            ("openmouse/bin/openmouse", elf_bytes("new-ui")),
            ("openmouse/VERSION", b"9.9.9\n".to_vec()),
        ])
    }

    fn raw_octal(field: &mut [u8], val: u64) {
        let s = format!("{:0>width$}\0", format!("{:o}", val), width = field.len() - 1);
        field.copy_from_slice(&s.as_bytes()[..field.len()]);
    }

    fn raw_tar(dir: &Path, specs: &[(&str, &[u8], u8, &str)]) -> PathBuf {
        let path = dir.join("raw.tar.gz");
        let file = fs::File::create(&path).expect("create raw");
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        use std::io::Write as _;
        for (name, data, typeflag, link) in specs {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            raw_octal(&mut h[100..108], 0o644);
            raw_octal(&mut h[108..116], 0);
            raw_octal(&mut h[116..124], 0);
            raw_octal(&mut h[124..136], data.len() as u64);
            raw_octal(&mut h[136..148], 0);
            h[156] = *typeflag;
            if !link.is_empty() { h[157..157 + link.len()].copy_from_slice(link.as_bytes()); }
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            for b in &mut h[148..156] { *b = b' '; }
            let sum: u64 = h.iter().map(|&b| b as u64).sum();
            let cksum = format!("{:06o}\0 ", sum);
            h[148..156].copy_from_slice(cksum.as_bytes());
            gz.write_all(&h).expect("write header");
            gz.write_all(data).expect("write data");
            let pad = (512 - data.len() % 512) % 512;
            gz.write_all(&vec![0u8; pad]).expect("write pad");
        }
        gz.write_all(&[0u8; 1024]).expect("trailer");
        gz.finish().expect("finish");
        path
    }

    #[test]
    fn apply_classify_and_platform() {
        let home = Path::new("/home/u");
        assert!(matches!(classify_install(Path::new("/usr/bin/omctl"), false, Some(home)), InstallKind::SystemPackage { .. }));
        assert!(matches!(classify_install(Path::new("/opt/x/omctl"), true, Some(home)), InstallKind::SystemPackage { .. }));
        assert!(matches!(classify_install(Path::new("/home/u/.local/bin/omctl"), false, Some(home)), InstallKind::UserLocal(_)));
        assert!(matches!(classify_install(Path::new("/opt/x/omctl"), false, Some(home)), InstallKind::Custom(_)));
        assert!(current_platform_key().starts_with("linux-"));
        let sys = classify_install(Path::new("/usr/bin/omctl"), false, Some(home));
        assert!(sys.is_system_package());
        assert!(sys.package_hint().contains("pacman"), "{}", sys.package_hint());
    }

    #[test]
    fn apply_extract_swap_and_rollback() {
        let dir = tempdir("swap");
        let tarball = release_tar(&dir);
        let staged = parse_tar_and_extract_safe(&tarball, &dir.join("stage")).expect("extract");
        assert_eq!(staged.bin_dir.file_name().unwrap(), "bin");
        let target = dir.join("bin");
        fs::create_dir_all(&target).expect("target");
        for name in BINARY_NAMES { fs::write(target.join(name), elf_bytes("old")).expect("seed"); }
        let applied = apply_staged_update(&staged, &target, false).expect("apply");
        assert!(applied.installed.iter().all(|p| p.exists()));
        assert_eq!(fs::read(target.join("omctl")).expect("read"), elf_bytes("new-cli"));
        assert!(has_rollback_backup(&target));
        assert_eq!(fs::read(target.join("omctl.prev")).expect("prev"), elf_bytes("old"));
        rollback_update(&target).expect("rollback");
        assert_eq!(fs::read(target.join("omctl")).expect("read"), elf_bytes("old"));
        assert!(!has_rollback_backup(&target));
        assert!(rollback_update(&target).is_err());
    }

    #[test]
    fn apply_rejects_traversal_absolute_and_escaping_symlink() {
        let dir = tempdir("evil");
        let tarball = raw_tar(&dir, &[("../evil.txt", b"x", b'0', "")]);
        assert!(parse_tar_and_extract_safe(&tarball, &dir.join("s1")).is_err());
        assert!(!dir.join("evil.txt").exists());

        let dir2 = tempdir("abs");
        let tarball2 = raw_tar(&dir2, &[("/tmp/evil-abs.txt", b"x", b'0', "")]);
        assert!(parse_tar_and_extract_safe(&tarball2, &dir2.join("s2")).is_err());

        let dir3 = tempdir("link");
        let tarball3 = raw_tar(&dir3, &[("openmouse/bin/evil", b"", b'2', "../../etc/passwd")]);
        assert!(parse_tar_and_extract_safe(&tarball3, &dir3.join("s3")).is_err());
    }

    #[test]
    fn apply_rejects_non_elf_and_missing() {
        let dir = tempdir("badelf");
        let tarball = make_tar(&dir, &[
            ("openmouse/bin/openmoused", b"not elf".to_vec()),
            ("openmouse/bin/omctl", elf_bytes("x")),
            ("openmouse/bin/openmouse", elf_bytes("y")),
        ]);
        let staged = parse_tar_and_extract_safe(&tarball, &dir.join("stage")).expect("extract");
        let target = dir.join("bin");
        #[cfg(target_os = "linux")]
        assert!(apply_staged_update(&staged, &target, false).is_err());
        #[cfg(not(target_os = "linux"))]
        let _ = apply_staged_update(&staged, &target, false);

        let dir2 = tempdir("missing");
        let tarball2 = make_tar(&dir2, &[("openmouse/bin/openmoused", elf_bytes("x"))]);
        assert!(parse_tar_and_extract_safe(&tarball2, &dir2.join("stage")).is_err());
    }

    #[test]
    fn apply_udev_drift_at() {
        let dir = tempdir("udev");
        let etc = dir.join("etc.rules");
        let sys = dir.join("sys.rules");
        assert_eq!(check_udev_drift_at(&etc, &sys), UdevStatus::Missing);
        fs::write(&sys, crate::packaging::UDEV_RULES).expect("write sys");
        assert_eq!(check_udev_drift_at(&etc, &sys), UdevStatus::UpToDate);
        fs::write(&etc, "bogus\n").expect("write etc");
        assert_eq!(check_udev_drift_at(&etc, &sys), UdevStatus::Outdated);
        fs::write(&etc, crate::packaging::UDEV_RULES).expect("write etc2");
        assert_eq!(check_udev_drift_at(&etc, &sys), UdevStatus::UpToDate);
    }

    #[test]
    fn apply_download_and_apply_e2e() {
        use crate::http::tests::serve_once;
        let dir = tempdir("e2e");
        let tarball = release_tar(&dir);
        let bytes = fs::read(&tarball).expect("read tar");
        let url = serve_once("200 OK", &bytes);
        let mut platforms = std::collections::BTreeMap::new();
        platforms.insert(current_platform_key().to_string(), PlatformAsset {
            url,
            sha256: sha256_hex(&bytes),
            size: Some(bytes.len() as u64),
        });
        let info = UpdateInfo { version: "9.9.9".into(), notes: None, platforms };
        let target = dir.join("bin");
        let applied = download_and_apply_update(&crate::http::agent(), &info, &dir.join("work"), &target, false).expect("e2e apply");
        assert_eq!(applied.installed.len(), 3);
        assert_eq!(fs::read(target.join("openmoused")).expect("read"), elf_bytes("new-daemon"));
    }
}
