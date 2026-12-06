use crate::http::get_bytes_capped;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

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
