use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OmarchySeed {
    pub theme_name: String,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub accent: [u8; 3],
    pub is_light: bool,
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some([
        u8::from_str_radix(&t[0..2], 16).ok()?,
        u8::from_str_radix(&t[2..4], 16).ok()?,
        u8::from_str_radix(&t[4..6], 16).ok()?,
    ])
}

fn clean_value(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        return t[1..t.len() - 1].trim().to_string();
    }
    // Unquoted: first token; leading '#' is hex, later '#' starts a comment.
    let token = t.split_whitespace().next().unwrap_or("");
    token.trim_matches('"').trim_matches('\'').trim().to_string()
}

fn parse_kv_file(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.push((k.trim().to_string(), clean_value(v)));
        }
    }
    out
}

type Rgb = [u8; 3];

fn theme_name_of(dir: &Path) -> String {
    let resolved = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "omarchy".to_string())
}

fn parse_colors_toml(dir: &Path) -> Option<(Rgb, Rgb, Option<Rgb>, String)> {
    let text = fs::read_to_string(dir.join("colors.toml")).ok()?;
    let mut bg = None;
    let mut fg = None;
    let mut accent = None;
    let mut mode = String::new();
    for (k, v) in parse_kv_file(&text) {
        match k.as_str() {
            "background" => bg = parse_hex(&v),
            "foreground" => fg = parse_hex(&v),
            "accent" => accent = parse_hex(&v),
            "mode" => mode = v,
            _ => {}
        }
    }
    Some((bg?, fg?, accent, mode))
}

fn parse_alacritty_toml(dir: &Path) -> Option<(Rgb, Rgb, Rgb)> {
    let text = fs::read_to_string(dir.join("alacritty.toml")).ok()?;
    let mut section = String::new();
    let mut bg = None;
    let mut fg = None;
    let mut blue = None;
    let mut cyan = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let value = parse_hex(&clean_value(v));
        match (section.as_str(), k.trim()) {
            ("colors.primary", "background") => bg = value,
            ("colors.primary", "foreground") => fg = value,
            ("colors.normal", "blue") => blue = value,
            ("colors.normal", "cyan") => cyan = value,
            _ => {}
        }
    }
    Some((bg?, fg?, blue.or(cyan)?))
}

pub fn load_omarchy_theme_from_dir(dir: &Path) -> Option<OmarchySeed> {
    if !dir.is_dir() {
        return None;
    }
    let theme_name = theme_name_of(dir);
    if let Some((bg, fg, accent_opt, mode)) = parse_colors_toml(dir) {
        let accent = accent_opt.or_else(|| parse_alacritty_toml(dir).map(|(_, _, a)| a));
        if let Some(accent) = accent {
            let is_light = mode.eq_ignore_ascii_case("light") || dir.join("light.mode").exists();
            return Some(OmarchySeed { theme_name, bg, fg, accent, is_light });
        }
    }
    if let Some((bg, fg, accent)) = parse_alacritty_toml(dir) {
        let is_light = dir.join("light.mode").exists();
        return Some(OmarchySeed { theme_name, bg, fg, accent, is_light });
    }
    None
}

#[cfg(target_os = "linux")]
fn candidate_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let state_base = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{home}/.local/state"));
    let config_base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{home}/.config"));
    vec![
        PathBuf::from(state_base).join("omarchy/current/theme"),
        PathBuf::from(config_base).join("omarchy/current/theme"),
    ]
}

pub fn load_omarchy_theme() -> Option<OmarchySeed> {
    #[cfg(target_os = "linux")]
    {
        for dir in candidate_dirs() {
            if let Some(seed) = load_omarchy_theme_from_dir(&dir) {
                return Some(seed);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub fn spawn_omarchy_watcher(
    on_change: impl Fn(Option<OmarchySeed>) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("openmouse-omarchy-watch".into())
        .spawn(move || {
            let mut last: Option<OmarchySeed> = None;
            loop {
                let current = load_omarchy_theme();
                if current != last {
                    on_change(current.clone());
                    last = current;
                }
                std::thread::sleep(Duration::from_millis(1000));
            }
        })
        .expect("spawn omarchy watcher")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_theme(tag: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join(format!("openmouse-omarchy-{tag}-{}", std::process::id()))
            .join("catppuccin");
        let _ = fs::remove_dir_all(d.parent().expect("parent"));
        fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[test]
    fn parses_colors_toml_dark() {
        let dir = temp_theme("dark");
        fs::write(
            dir.join("colors.toml"),
            "# comment\nbackground = \"#1e1e2e\"\nforeground = '#cdd6f4' # trailing\naccent = #89b4fa\nmode = \"dark\"\n",
        )
        .expect("write colors");
        let seed = load_omarchy_theme_from_dir(&dir).expect("seed");
        assert_eq!(seed.bg, [0x1e, 0x1e, 0x2e]);
        assert_eq!(seed.fg, [0xcd, 0xd6, 0xf4]);
        assert_eq!(seed.accent, [0x89, 0xb4, 0xfa]);
        assert!(!seed.is_light);
        assert_eq!(seed.theme_name, "catppuccin");
    }

    #[test]
    fn parses_colors_toml_light_marker() {
        let dir = temp_theme("light");
        fs::write(
            dir.join("colors.toml"),
            "background = \"#eff1f5\"\nforeground = \"#4c4f69\"\naccent = \"#1e66f5\"\n",
        )
        .expect("write colors");
        fs::write(dir.join("light.mode"), "").expect("marker");
        let seed = load_omarchy_theme_from_dir(&dir).expect("seed");
        assert_eq!(seed.bg, [0xef, 0xf1, 0xf5]);
        assert!(seed.is_light);
    }

    #[test]
    fn falls_back_to_alacritty_toml() {
        let dir = temp_theme("alacritty");
        fs::write(
            dir.join("alacritty.toml"),
            "[colors.primary]\nbackground = \"#181825\"\nforeground = \"#bac2de\"\n[colors.normal]\nblue = \"#89b4fa\"\ncyan = \"#94e2d5\"\n",
        )
        .expect("write alacritty");
        let seed = load_omarchy_theme_from_dir(&dir).expect("seed");
        assert_eq!(seed.bg, [0x18, 0x18, 0x25]);
        assert_eq!(seed.fg, [0xba, 0xc2, 0xde]);
        assert_eq!(seed.accent, [0x89, 0xb4, 0xfa]);
    }

    #[test]
    fn missing_dir_returns_none() {
        let dir = PathBuf::from("/tmp/openmouse-omarchy-does-not-exist-xyz");
        assert!(load_omarchy_theme_from_dir(&dir).is_none());
    }
}
