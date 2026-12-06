//! Credits, sponsors and open-source attributions shown on the About page.
//!
//! Ships a bundled copy of `public/credits.json` so the page works offline and
//! never blocks startup, and optionally refreshes from GitHub in the background
//! when the user opens the About page so new sponsors appear without needing a
//! new app release.

use serde::Deserialize;
use std::path::PathBuf;

const BUNDLED: &str = include_str!("../../public/credits.json");
const REMOTE_URL: &str =
    "https://raw.githubusercontent.com/OpenMouse-Project/Desktop/main/public/credits.json";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Links {
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub github: String,
    #[serde(default)]
    pub sponsor: String,
    #[serde(default)]
    pub license: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sponsor {
    pub name: String,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Contributor {
    pub name: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Reference {
    pub name: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Credits {
    #[serde(default)]
    pub links: Links,
    #[serde(default)]
    pub sponsors: Vec<Sponsor>,
    #[serde(default)]
    pub contributors: Vec<Contributor>,
    #[serde(default)]
    pub upstream: Vec<Reference>,
    #[serde(default)]
    pub stack: Vec<Reference>,
}

fn cache_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("openmouse").join("credits.json"))
}

/// Loads the best local copy (cached remote copy if valid, else the bundled JSON).
pub fn load() -> Credits {
    if let Some(cached) = cache_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Credits>(&text).ok())
    {
        return cached;
    }
    serde_json::from_str(BUNDLED).unwrap_or_default()
}

/// Fetches the latest `credits.json` off the UI thread and updates the cache.
/// Returns `Some(Credits)` only when a valid updated copy was downloaded.
pub fn fetch_remote() -> Option<Credits> {
    let output = crate::proc::quiet(
        std::process::Command::new("curl")
            .args(["-sSfL", "-m", "10", REMOTE_URL])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()),
    )
    .output()
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let parsed: Credits = serde_json::from_str(&text).ok()?;
    if let Some(path) = cache_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, text);
    }
    Some(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_credits_json_parses() {
        let credits: Credits = serde_json::from_str(BUNDLED).expect("valid public/credits.json");
        assert!(!credits.links.github.is_empty());
        assert!(!credits.links.sponsor.is_empty());
        assert!(!credits.contributors.is_empty());
        assert!(!credits.upstream.is_empty());
        assert!(!credits.stack.is_empty());
    }
}
