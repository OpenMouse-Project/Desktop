//! Update check, in-app installer download with progress, SHA-256 verification,
//! and hand-off to the installer against the `latest.json` that each GitHub
//! Release publishes (see `.github/workflows/release.yml`).
//!
//! Set `OPENMOUSE_UPDATE_URL` to point at a local `latest.json` for testing
//! updates without publishing a GitHub release.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Entity};
use serde::Deserialize;

use crate::app::AppView;
use crate::channel::Channel;

/// Background cadence. There's no rush - a flaky network shouldn't nag, and
/// the startup check plus the manual "Check for updates" button cover the
/// cases where someone actually wants a fresh answer right now.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub build: Option<u64>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub platforms: BTreeMap<String, PlatformAsset>,
}

impl UpdateInfo {
    /// Channel declared by this manifest (`Stable` when omitted, matching legacy `latest.json`).
    pub fn resolved_channel(&self) -> Channel {
        self.channel
            .as_deref()
            .and_then(Channel::from_str_opt)
            .unwrap_or(Channel::Stable)
    }

    /// Returns the downloadable installer asset for the current OS/arch, if the
    /// release published one.
    pub fn current_platform_asset(&self) -> Option<&PlatformAsset> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if let Some(asset) = self.platforms.get("macos-aarch64-dmg") {
            return Some(asset);
        }
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        if let Some(asset) = self.platforms.get("macos-x86_64-dmg") {
            return Some(asset);
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if let Some(asset) = self.platforms.get("linux-x86_64-tarball") {
            return Some(asset);
        }
        self.platforms.get(current_platform_key())
    }
}

pub fn current_platform_key() -> &'static str {
    if cfg!(all(windows, target_arch = "x86_64")) {
        "windows-x86_64"
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-aarch64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-aarch64"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "macos-x86_64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x86_64"
    } else {
        "unknown"
    }
}

fn latest_json_url(channel: Channel) -> String {
    std::env::var("OPENMOUSE_UPDATE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| channel.latest_json_url().to_string())
}

/// Fetches `latest.json` for `channel` via the system `curl` - the same
/// dependency-free convention `games::prefetch_art` uses for network access,
/// rather than pulling in an HTTP client crate for one small GET. Blocking;
/// callers must run this off the UI thread.
pub fn fetch_latest(channel: Channel) -> Option<UpdateInfo> {
    let latest = request_latest(channel);
    match &latest {
        Ok(info) => crate::logging::log(&format!(
            "[update] latest {} release is {}",
            channel.as_str(),
            info.version
        )),
        Err(error) => crate::logging::log(&format!(
            "[update] {} check failed: {error}",
            channel.as_str()
        )),
    }
    latest.ok()
}

pub fn request_latest(channel: Channel) -> Result<UpdateInfo, String> {
    let url = latest_json_url(channel);
    let output = crate::proc::quiet(
        std::process::Command::new("curl")
            .args([
                "-sSfL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-filesize",
                "1048576",
                "-m",
                "10",
                "--",
            ])
            .arg(&url)
            .stdin(std::process::Stdio::null()),
    )
    .output()
    .map_err(|e| format!("could not run curl: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let info: UpdateInfo =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("unreadable latest.json: {e}"))?;
    if info.resolved_channel() != channel {
        return Err(format!(
            "release manifest is for {} channel, expected {}",
            info.resolved_channel().as_str(),
            channel.as_str()
        ));
    }
    Ok(info)
}

/// Progress reported while downloading an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadProgress {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
}

fn updates_dir() -> Result<PathBuf, String> {
    let dir = dirs::cache_dir()
        .ok_or_else(|| "could not locate cache directory".to_string())?
        .join("openmouse")
        .join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create updates folder: {e}"))?;
    Ok(dir)
}

/// Downloads `asset` for `version` into the local cache, reports progress via
/// `on_progress`, verifies its SHA-256 digest, and returns the verified
/// installer path. Any failed, interrupted, or mismatched download is cleaned
/// up automatically.
pub fn download_and_verify(
    version: &str,
    asset: &PlatformAsset,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<PathBuf, String> {
    let dir = updates_dir()?;
    let safe_version: String = version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let (prefix, ext) = if cfg!(windows) {
        ("OpenMouseDesktopSetup", "exe")
    } else if cfg!(target_os = "macos") {
        ("OpenMouse", "dmg")
    } else if cfg!(target_os = "linux") {
        ("OpenMouse", "tar.gz")
    } else {
        ("OpenMouseDesktopSetup", "bin")
    };
    let final_path = dir.join(format!("{prefix}-{safe_version}.{ext}"));
    let part_path = dir.join(format!("{prefix}-{safe_version}.{ext}.part"));

    // Reuse an already-downloaded file only if its SHA-256 matches.
    if final_path.is_file() {
        on_progress(DownloadProgress::Verifying);
        if verify_file_sha256(&final_path, &asset.sha256).is_ok() {
            crate::logging::log(&format!("[update] reused verified installer for v{version}"));
            return Ok(final_path);
        }
        let _ = std::fs::remove_file(&final_path);
    }

    let _ = std::fs::remove_file(&part_path);
    match asset.size {
        Some(size) => crate::logging::log(&format!("[update] downloading v{version} ({size} bytes)")),
        None => crate::logging::log(&format!("[update] downloading v{version}")),
    }
    on_progress(DownloadProgress::Downloading { downloaded: 0, total: asset.size });

    let mut child = crate::proc::quiet(
        std::process::Command::new("curl")
            .args(["-sSfL", "--connect-timeout", "15", "--speed-limit", "1024", "--speed-time", "120", "-o"])
            .arg(&part_path)
            .arg(&asset.url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped()),
    )
    .spawn()
    .map_err(|e| format!("Could not start download: {e}"))?;

    let done = Arc::new(AtomicBool::new(false));
    let mut last_bytes = 0u64;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                done.store(true, Ordering::Relaxed);
                if !status.success() {
                    let mut stderr = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        let _ = err.read_to_string(&mut stderr);
                    }
                    let _ = std::fs::remove_file(&part_path);
                    let detail = stderr.trim();
                    let msg = if detail.is_empty() {
                        "Download failed or was interrupted.".to_string()
                    } else {
                        format!("Download failed: {detail}")
                    };
                    crate::logging::log(&format!("[update] {msg}"));
                    return Err(msg);
                }
                break;
            }
            Ok(None) => {
                let bytes = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
                if bytes != last_bytes {
                    last_bytes = bytes;
                    on_progress(DownloadProgress::Downloading { downloaded: bytes, total: asset.size });
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = std::fs::remove_file(&part_path);
                return Err(format!("Download interrupted: {e}"));
            }
        }
    }

    let bytes = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if bytes == 0 {
        let _ = std::fs::remove_file(&part_path);
        let msg = "Downloaded installer was empty.".to_string();
        crate::logging::log(&format!("[update] {msg}"));
        return Err(msg);
    }
    crate::logging::log(&format!("[update] downloaded v{version} ({bytes} bytes), verifying SHA-256"));
    on_progress(DownloadProgress::Downloading { downloaded: bytes, total: asset.size.or(Some(bytes)) });
    on_progress(DownloadProgress::Verifying);

    if let Err(err) = verify_file_sha256(&part_path, &asset.sha256) {
        let _ = std::fs::remove_file(&part_path);
        crate::logging::log(&format!("[update] {err}"));
        return Err(err);
    }

    std::fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&part_path);
        format!("Could not finalize downloaded installer: {e}")
    })?;
    prune_old_updates(&dir, &final_path);
    crate::logging::log(&format!("[update] verified installer for v{version}"));
    Ok(final_path)
}

fn prune_old_updates(dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Walks up `exe_path` to find the enclosing `.app` bundle directory on macOS
/// (e.g. `/Applications/OpenMouse.app/Contents/MacOS/openmouse-gpui` -> `/Applications/OpenMouse.app`).
#[cfg(any(target_os = "macos", test))]
fn find_enclosing_app_bundle(exe_path: &Path) -> Option<PathBuf> {
    for ancestor in exe_path.ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

/// Returns true if `dir` allows creating and removing files as the current user.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".openmouse-update-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Launches the verified installer. On Windows this runs the setup executable
/// in `--update` mode (waiting for this app to exit, installing the new binary,
/// and relaunching OpenMouse Desktop). On macOS this mounts the verified `.dmg`
/// silently, swaps the running `.app` bundle in place, and relaunches it
/// automatically (falling back to opening the `.dmg` in Finder if the bundle
/// location isn't writable).
pub fn launch_installer(installer_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if let Some(app_bundle) = std::env::current_exe()
            .ok()
            .and_then(|exe| find_enclosing_app_bundle(&exe))
            .filter(|bundle| bundle.parent().is_some_and(dir_is_writable))
        {
            crate::logging::log(&format!(
                "[update] staging automatic macOS update for {}",
                app_bundle.display()
            ));
            let script = r#"
PID="$1"
DMG="$2"
APP="$3"

i=0
while kill -0 "$PID" 2>/dev/null && [ "$i" -lt 80 ]; do
  sleep 0.25
  i=$((i + 1))
done

MNT=$(mktemp -d /tmp/openmouse-update.XXXXXX)
cleanup() {
  hdiutil detach "$MNT" -quiet 2>/dev/null || true
  rmdir "$MNT" 2>/dev/null || true
}

if ! hdiutil attach -nobrowse -quiet -mountpoint "$MNT" "$DMG"; then
  rmdir "$MNT" 2>/dev/null || true
  open "$DMG"
  exit 0
fi

SRC=$(find "$MNT" -maxdepth 1 -name '*.app' | head -n 1)
if [ -z "$SRC" ]; then
  cleanup
  open "$DMG"
  exit 0
fi

STAGE="${APP}.new"
BACKUP="${APP}.old"
rm -rf "$STAGE" "$BACKUP"

if ! ditto "$SRC" "$STAGE"; then
  rm -rf "$STAGE"
  cleanup
  open "$DMG"
  exit 0
fi

xattr -dr com.apple.quarantine "$STAGE" 2>/dev/null || true

if mv "$APP" "$BACKUP" && mv "$STAGE" "$APP"; then
  rm -rf "$BACKUP"
  cleanup
  rm -f "$DMG"
  open -n "$APP"
else
  if [ ! -e "$APP" ] && [ -e "$BACKUP" ]; then
    mv "$BACKUP" "$APP" 2>/dev/null || true
  fi
  rm -rf "$STAGE"
  cleanup
  open "$DMG"
fi
"#;
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.args(["-c", script, "openmouse-updater"])
                .arg(std::process::id().to_string())
                .arg(installer_path)
                .arg(&app_bundle)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            cmd.spawn().map_err(|e| {
                let msg = format!("Could not start macOS updater: {e}");
                crate::logging::log(&format!("[update] {msg}"));
                msg
            })?;
            return Ok(());
        }

        crate::logging::log("[update] opening downloaded dmg in Finder");
        let mut cmd = std::process::Command::new("open");
        cmd.arg(installer_path);
        cmd.spawn().map_err(|e| {
            let msg = format!("Could not open disk image: {e}");
            crate::logging::log(&format!("[update] {msg}"));
            msg
        })?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let exe = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|e| format!("Could not locate running binary: {e}"))?;
        let Some(install_dir) = exe.parent().filter(|d| dir_is_writable(d)) else {
            return Err(
                "Install directory is not writable (system install). Re-run install-linux.sh --system to update."
                    .to_string(),
            );
        };
        crate::logging::log(&format!(
            "[update] staging automatic Linux update in {}",
            install_dir.display()
        ));
        let script = r#"
PID="$1"
TARBALL="$2"
EXE="$3"
DIR="$(dirname "$EXE")"

i=0
while kill -0 "$PID" 2>/dev/null && [ "$i" -lt 80 ]; do
  sleep 0.25
  i=$((i + 1))
done

TMP=$(mktemp -d /tmp/openmouse-update.XXXXXX) || { nohup "$EXE" >/dev/null 2>&1 & exit 1; }
cleanup() { rm -rf "$TMP"; }
fail() {
  rm -f "${EXE}.new"
  cleanup
  nohup "$EXE" >/dev/null 2>&1 &
  exit 1
}

tar -C "$TMP" -xzf "$TARBALL" || fail

SRC_DIR="$TMP/openmouse-desktop"
SRC_BIN="$SRC_DIR/openmouse-desktop"
[ -f "$SRC_BIN" ] || fail

if cp "$SRC_BIN" "${EXE}.new" && chmod 0755 "${EXE}.new" && mv -f "${EXE}.new" "$EXE"; then
  [ -f "$SRC_DIR/openmouse-app-icon.png" ] && cp "$SRC_DIR/openmouse-app-icon.png" "$DIR/openmouse-app-icon.png" 2>/dev/null || true
  [ -f "$SRC_DIR/README-LINUX.txt" ] && cp "$SRC_DIR/README-LINUX.txt" "$DIR/README-LINUX.txt" 2>/dev/null || true
  cleanup
  rm -f "$TARBALL"
  nohup "$EXE" >/dev/null 2>&1 &
else
  fail
fi
"#;
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", script, "openmouse-updater"])
            .arg(std::process::id().to_string())
            .arg(installer_path)
            .arg(&exe)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd.spawn().map_err(|e| {
            let msg = format!("Could not start Linux updater: {e}");
            crate::logging::log(&format!("[update] {msg}"));
            msg
        })?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        crate::logging::log("[update] launching installer with --update");
        let mut cmd = std::process::Command::new(installer_path);
        cmd.arg("--update");
        cmd.spawn().map_err(|e| {
            let msg = format!("Could not launch installer: {e}");
            crate::logging::log(&format!("[update] {msg}"));
            msg
        })?;
        Ok(())
    }
}

/// Verifies that `path`'s SHA-256 hex digest matches `expected_hex` (case-insensitive).
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Release metadata has an invalid SHA-256 checksum.".to_string());
    }
    let actual = sha256_file(path).map_err(|e| format!("Could not read downloaded file: {e}"))?;
    if actual != expected {
        return Err("Checksum mismatch - the downloaded installer may be corrupted.".to_string());
    }
    Ok(())
}

/// Computes the lowercase hex SHA-256 digest of a file (FIPS 180-4, zero extra deps).
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    const INIT: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self { state: Self::INIT, buf: [0; 64], buf_len: 0, total_len: 0 }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(Self::K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    fn finalize_hex(mut self) -> String {
        let bits = self.total_len * 8;
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = 64 - self.buf_len;
            self.update(&[0u8; 64][..pad]);
        }
        let pad = 56 - self.buf_len;
        self.update(&[0u8; 56][..pad]);
        self.update(&bits.to_be_bytes());
        self.state.iter().map(|w| format!("{w:08x}")).collect()
    }
}

/// True when `latest` is a newer version than `current`. Strips any
/// prerelease (`-...`) or build metadata (`+...`) suffix before comparing
/// numeric dot-separated components; a missing/non-numeric component compares
/// as `0`, so a malformed string never panics - it just sorts low.
pub fn is_newer(current: &str, latest: &str) -> bool {
    fn parts(v: &str) -> Vec<u32> {
        let core = v.split(['-', '+']).next().unwrap_or("");
        core.split('.').map(|p| p.parse().unwrap_or(0)).collect()
    }
    parts(latest) > parts(current)
}

/// True when `latest_build` is strictly newer than `current_build` for nightly
/// builds (monotonic UTC `YYYYMMDDHHMM` timestamps). If `current_build` is
/// missing (e.g. local dev build), any valid `latest_build` counts as newer.
pub fn is_newer_nightly(current_build: Option<u64>, latest_build: Option<u64>) -> bool {
    match (current_build, latest_build) {
        (Some(cur), Some(lat)) => lat > cur,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// Decides whether `info` should be offered as an update/switch from the
/// currently running build (`running_channel`, `current_version`, `current_build`)
/// to `target_channel`.
///
/// Switching channels is always treated as an available update regardless of
/// version ordering (so downgrading Nightly -> Stable works).
pub fn is_update(
    running_channel: Channel,
    target_channel: Channel,
    current_version: &str,
    current_build: Option<u64>,
    info: &UpdateInfo,
) -> bool {
    if target_channel != running_channel {
        return true;
    }
    match target_channel {
        Channel::Nightly => is_newer_nightly(current_build, info.build),
        Channel::Stable => is_newer(current_version, &info.version),
    }
}

/// Startup check plus a 6-hour background poll, mirroring
/// `theme::spawn_wallpaper_watcher`'s shape: the fetch runs on the
/// background executor, the result lands on `AppView` via the foreground
/// executor. Respects the `auto_check_updates` setting. Detached - ends on its
/// own once the view is dropped.
pub fn spawn_update_watcher(cx: &mut App, view: &Entity<AppView>) {
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        loop {
            let state = view
                .update(cx, |v, _| (v.auto_check_updates_enabled(), v.update_channel()))
                .ok();
            if let Some((true, channel)) = state {
                let info = cx
                    .background_executor()
                    .spawn(async move { fetch_latest(channel) })
                    .await;
                if let Some(info) = info {
                    if view.update(cx, |view, cx| view.note_update_available(info, cx)).is_err() {
                        break;
                    }
                } else if view.upgrade().is_none() {
                    break;
                }
            } else if view.upgrade().is_none() {
                break;
            }
            cx.background_executor().timer(CHECK_INTERVAL).await;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{is_newer, sha256_file, verify_file_sha256, UpdateInfo};

    #[test]
    fn compares_numeric_components_not_strings() {
        assert!(is_newer("0.0.29", "0.0.30"));
        assert!(is_newer("0.0.9", "0.0.10"));
        assert!(is_newer("0.0.29", "0.1.0"));
        assert!(!is_newer("0.0.29", "0.0.29"));
        assert!(!is_newer("0.1.0", "0.0.99"));
    }

    #[test]
    fn malformed_versions_do_not_panic() {
        assert!(!is_newer("not-a-version", ""));
        assert!(is_newer("", "0.0.1"));
    }

    #[test]
    fn sha256_matches_nist_vectors_and_rejects_mismatch() {
        let dir = std::env::temp_dir().join(format!("openmouse-sha256-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            sha256_file(&empty).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let abc = dir.join("abc");
        std::fs::write(&abc, b"abc").unwrap();
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_file(&abc).unwrap(), expected);
        assert!(verify_file_sha256(&abc, &expected.to_uppercase()).is_ok());
        assert!(verify_file_sha256(&abc, &"0".repeat(64)).is_err());
        assert!(verify_file_sha256(&abc, "too-short").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_verifies_and_rejects_bad_checksum_over_local_http() {
        use std::io::Write as _;
        use std::net::TcpListener;

        let payload = b"fake-openmouse-installer-binary-payload".to_vec();
        let dir = std::env::temp_dir().join(format!("openmouse-http-upd-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let tmp = dir.join("payload.bin");
        std::fs::write(&tmp, &payload).unwrap();
        let good_sha = sha256_file(&tmp).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body = payload.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else { break };
                let mut req = [0u8; 512];
                let n = std::io::Read::read(&mut stream, &mut req).unwrap_or(0);
                let line = String::from_utf8_lossy(&req[..n]);
                if line.starts_with("GET /good.exe") {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(&body);
                } else {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            }
        });

        // 1. Valid download + SHA-256 verification succeeds.
        let version = format!("99.0.0-test-{}", std::process::id());
        let good_asset = super::PlatformAsset {
            url: format!("http://{addr}/good.exe"),
            sha256: good_sha,
            size: Some(payload.len() as u64),
        };
        let mut saw_verifying = false;
        let downloaded = super::download_and_verify(&version, &good_asset, |p| {
            if matches!(p, super::DownloadProgress::Verifying) {
                saw_verifying = true;
            }
        })
        .expect("valid download should verify");
        assert!(saw_verifying);
        assert!(downloaded.is_file());
        let _ = std::fs::remove_file(&downloaded);

        // 2. Mismatched SHA-256 is rejected and leaves no file behind.
        let bad_version = format!("99.0.1-test-{}", std::process::id());
        let bad_asset = super::PlatformAsset {
            url: format!("http://{addr}/good.exe"),
            sha256: "0".repeat(64),
            size: Some(payload.len() as u64),
        };
        assert!(super::download_and_verify(&bad_version, &bad_asset, |_| {}).is_err());

        // 3. HTTP 404 returns an error cleanly.
        let missing_asset = super::PlatformAsset {
            url: format!("http://{addr}/missing.exe"),
            sha256: "0".repeat(64),
            size: None,
        };
        assert!(super::download_and_verify(&bad_version, &missing_asset, |_| {}).is_err());
        let _ = server.join();
    }

    #[test]
    fn parses_release_latest_json_with_platform_asset() {
        let raw = r#"{
          "version": "0.1.0",
          "notes": "- First release",
          "platforms": {
            "windows-x86_64": {
              "url": "https://example.com/OpenMouseDesktopSetup.exe",
              "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
              "size": 123456
            }
          }
        }"#;
        let info: UpdateInfo = serde_json::from_str(raw).unwrap();
        assert_eq!(info.version, "0.1.0");
        let win = info.platforms.get("windows-x86_64").unwrap();
        assert_eq!(win.size, Some(123456));
    }

    #[test]
    fn finds_enclosing_macos_app_bundle() {
        let exe = std::path::Path::new("/Applications/OpenMouse.app/Contents/MacOS/openmouse-gpui");
        assert_eq!(
            super::find_enclosing_app_bundle(exe),
            Some(std::path::PathBuf::from("/Applications/OpenMouse.app"))
        );
        let dev_exe = std::path::Path::new("/Users/me/Desktop/gpui/target/debug/openmouse-gpui");
        assert_eq!(super::find_enclosing_app_bundle(dev_exe), None);
    }

    #[test]
    fn is_newer_strips_prerelease_and_build_metadata() {
        assert!(!is_newer("1.10.0-nightly.202612180312", "1.10.0"));
        assert!(is_newer("1.10.0-nightly.202612180312", "1.10.1"));
        assert!(!is_newer("1.10.0+abc", "1.10.0"));
    }

    #[test]
    fn nightly_build_comparison_and_forced_channel_switch() {
        use crate::channel::Channel;
        use std::collections::BTreeMap;

        assert!(super::is_newer_nightly(Some(202612180300), Some(202612180312)));
        assert!(!super::is_newer_nightly(Some(202612180312), Some(202612180312)));
        assert!(!super::is_newer_nightly(Some(202612180312), Some(202612180300)));
        assert!(super::is_newer_nightly(None, Some(202612180312)));
        assert!(!super::is_newer_nightly(Some(202612180312), None));

        let stable_info = UpdateInfo {
            version: "1.9.0".into(),
            channel: None,
            build: None,
            commit: None,
            notes: None,
            platforms: BTreeMap::new(),
        };
        assert_eq!(stable_info.resolved_channel(), Channel::Stable);
        // Downgrading Nightly (1.10.0) -> Stable (1.9.0) is forced!
        assert!(super::is_update(
            Channel::Nightly,
            Channel::Stable,
            "1.10.0",
            Some(202612180312),
            &stable_info
        ));
        // Staying on Stable with older version is not an update.
        assert!(!super::is_update(
            Channel::Stable,
            Channel::Stable,
            "1.10.0",
            None,
            &stable_info
        ));

        let nightly_info: UpdateInfo = serde_json::from_str(
            r#"{
              "version": "1.10.0-nightly.202612190300",
              "channel": "nightly",
              "build": 202612190300,
              "commit": "abcdef1234567890",
              "platforms": {}
            }"#,
        )
        .unwrap();
        assert_eq!(nightly_info.resolved_channel(), Channel::Nightly);
        assert_eq!(nightly_info.build, Some(202612190300));
        assert!(super::is_update(
            Channel::Nightly,
            Channel::Nightly,
            "1.10.0",
            Some(202612180312),
            &nightly_info
        ));
        assert!(super::is_update(
            Channel::Stable,
            Channel::Nightly,
            "1.10.0",
            None,
            &nightly_info
        ));
    }
}
