//! Release channel identification (compile-time build metadata + channel URLs).
//!
//! Compile-time env vars (`OPENMOUSE_CHANNEL`, `OPENMOUSE_BUILD`, `OPENMOUSE_COMMIT`)
//! are forwarded by `build.rs` and define what *this binary* is. The user's
//! preferred channel is stored separately in `settings.rs`.

use serde::{Deserialize, Serialize};

pub const STABLE_LATEST_JSON_URL: &str =
    "https://github.com/OpenMouse-Project/Desktop/releases/latest/download/latest.json";
pub const NIGHTLY_LATEST_JSON_URL: &str =
    "https://github.com/OpenMouse-Project/Desktop/releases/download/nightly/latest.json";

pub const STABLE_RELEASE_URL: &str =
    "https://github.com/OpenMouse-Project/Desktop/releases/latest";
pub const NIGHTLY_RELEASE_URL: &str =
    "https://github.com/OpenMouse-Project/Desktop/releases/tag/nightly";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
}

impl Channel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Channel::Stable => "Stable",
            Channel::Nightly => "Nightly",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Channel::Stable),
            "nightly" => Some(Channel::Nightly),
            _ => None,
        }
    }

    pub const fn latest_json_url(self) -> &'static str {
        match self {
            Channel::Stable => STABLE_LATEST_JSON_URL,
            Channel::Nightly => NIGHTLY_LATEST_JSON_URL,
        }
    }

    pub const fn release_page_url(self) -> &'static str {
        match self {
            Channel::Stable => STABLE_RELEASE_URL,
            Channel::Nightly => NIGHTLY_RELEASE_URL,
        }
    }
}

/// The channel this binary was compiled for (`Stable` unless `OPENMOUSE_CHANNEL=nightly`).
pub const BUILD_CHANNEL: Channel = match option_env!("OPENMOUSE_CHANNEL") {
    Some(s) if matches!(s.as_bytes(), b"nightly" | b"NIGHTLY" | b"Nightly") => Channel::Nightly,
    _ => Channel::Stable,
};

/// Raw UTC build timestamp (`YYYYMMDDHHMM`) embedded by CI for nightly builds.
pub const BUILD_ID_RAW: Option<&'static str> = option_env!("OPENMOUSE_BUILD");

/// Full git commit SHA embedded by CI for nightly builds.
pub const BUILD_COMMIT: Option<&'static str> = option_env!("OPENMOUSE_COMMIT");

/// True when this binary was built as a Nightly release.
pub const fn is_nightly() -> bool {
    matches!(BUILD_CHANNEL, Channel::Nightly)
}

/// Numeric nightly build id (`YYYYMMDDHHMM`), if embedded and valid.
pub fn build_id() -> Option<u64> {
    BUILD_ID_RAW.and_then(|s| s.trim().parse::<u64>().ok())
}

/// Short 7-character git commit hash, if embedded.
pub fn short_commit() -> Option<&'static str> {
    BUILD_COMMIT.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(&trimmed[..trimmed.len().min(7)])
        }
    })
}

/// Human-readable version string for display (e.g. `1.10.0` or `1.10.0-nightly.202612180312`).
pub fn display_version(base_version: &str) -> String {
    if is_nightly() {
        if let Some(id) = build_id() {
            format!("{base_version}-nightly.{id}")
        } else {
            format!("{base_version}-nightly")
        }
    } else {
        base_version.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_round_trips_strings() {
        assert_eq!(Channel::from_str_opt("stable"), Some(Channel::Stable));
        assert_eq!(Channel::from_str_opt("NIGHTLY"), Some(Channel::Nightly));
        assert_eq!(Channel::from_str_opt("  nightly "), Some(Channel::Nightly));
        assert_eq!(Channel::from_str_opt("beta"), None);
        assert_eq!(Channel::Stable.as_str(), "stable");
        assert_eq!(Channel::Nightly.as_str(), "nightly");
    }

    #[test]
    fn channel_urls_are_distinct() {
        assert_ne!(Channel::Stable.latest_json_url(), Channel::Nightly.latest_json_url());
        assert_ne!(Channel::Stable.release_page_url(), Channel::Nightly.release_page_url());
        assert!(Channel::Nightly.latest_json_url().contains("/download/nightly/latest.json"));
    }
}
