//! Game catalog: static list + install detection.
//!
//! Mirrors `use-game-watcher.ts`'s `Game` shape and `public/games.json`.
//! The catalog ships embedded (no network at startup); artwork URLs resolve
//! lazily per card via `img()`. Native install detection reads launcher
//! manifests on Linux, macOS, and Windows and discovers additional installed
//! Steam and Epic games without touching artwork or running state.

use serde::{Deserialize, Serialize};

pub mod custom;
mod install_scan;
pub mod running_apps;

/// One catalog entry, mirroring the TS `Game` interface.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub artwork: Option<String>,
    #[serde(default, rename = "steamAppId", deserialize_with = "de_steam_id")]
    pub steam_app_id: Option<u32>,
    #[serde(default, rename = "epicId")]
    pub epic_id: Option<String>,
    #[serde(default, rename = "riotId")]
    pub riot_id: Option<String>,
    #[serde(default)]
    pub executables: Vec<String>,
    #[serde(skip)]
    pub installed: bool,
    #[serde(skip)]
    pub running: bool,
    /// Added by the user (see [`custom`]).
    #[serde(skip)]
    pub custom: bool,
    /// Auto-discovered from an installed Steam or Epic manifest.
    #[serde(skip)]
    pub discovered: bool,
    /// On-disk install directory discovered from a launcher manifest.
    #[serde(skip)]
    pub install_dir: Option<std::path::PathBuf>,
}

impl Game {
    /// Card art URL: explicit artwork, else Steam CDN cover. Mirrors the
    /// `GameCard` src chain (`artwork ?? steam library_600x900_2x.jpg`).
    pub fn art_url(&self) -> Option<String> {
        if let Some(url) = self.artwork.as_ref() {
            return Some(url.clone());
        }
        self.steam_app_id.map(|id| {
            format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900_2x.jpg")
        })
    }

    /// Secondary cover URL when the primary Steam portrait capsule is missing
    /// (common for older Steam titles).
    pub fn fallback_art_url(&self) -> Option<String> {
        if self.artwork.is_some() {
            return None;
        }
        self.steam_app_id.map(|id| {
            format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/header.jpg")
        })
    }

    /// Fallback letter when no art resolves (mirrors `.game-card-mark`).
    pub fn mark(&self) -> char {
        self.name.chars().next().unwrap_or('?')
    }
}

/// `steamAppId` is inconsistently typed in the catalog (number for some
/// titles, string for others) - accept both.
fn de_steam_id<'de, D>(d: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flexible {
        Number(u32),
        Text(String),
        Empty,
    }
    match Flexible::deserialize(d).unwrap_or(Flexible::Empty) {
        Flexible::Number(id) => Ok(Some(id)),
        Flexible::Text(text) => Ok(text.trim().parse::<u32>().ok()),
        Flexible::Empty => Ok(None),
    }
}

/// On-disk art cache: `<cache_dir>/openmouse/game-art/<id>.jpg`.
/// Prefetched at startup on a background thread (mirrors the web app's lazy
/// `<img loading="lazy">`, but ahead-of-time: one small batch instead of
/// per-card fetches during scroll). Cards read `cached_art_path` and fall
/// back to the letter tile until the file lands.
pub fn art_cache_dir() -> Option<std::path::PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("openmouse").join("game-art"))
}

// Include an explicit source in cache identity so catalog artwork changes
// cannot keep displaying the previously downloaded image.
fn art_cache_path(dir: &std::path::Path, game: &Game) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    match game.artwork.as_deref() {
        Some(url) => {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            url.hash(&mut hash);
            dir.join(format!("{}-{:016x}.jpg", game.id, hash.finish()))
        }
        None => dir.join(format!("{}.jpg", game.id)),
    }
}

/// Longest edge of the card-sized copy handed to `img()`.
///
/// Cards are 148×200 logical (267×400 device pixels at 1.5× scale). The
/// originals are 460×215-1440×2160, so decoding them costs 0.4-12.4 MB of RGBA
/// each, and GPUI's asset store retains every decoded image until the process
/// exits. Resampling once to 400 px keeps a full page of 15 cards at ~6 MB
/// instead of ~58 MB.
const CARD_ART_LONGEST: u32 = 400;

/// Card-sized copy of an original art file: `<stem>@card.jpg` beside it.
fn card_art_file(original: &std::path::Path) -> std::path::PathBuf {
    let stem = original.file_stem().unwrap_or_default().to_string_lossy();
    original.with_file_name(format!("{stem}@card.jpg"))
}

/// Resample `original` to [`CARD_ART_LONGEST`] and cache the result. Blocking;
/// callers must run this off the UI thread. Returns `None` when the original
/// cannot be decoded, leaving the card on its letter tile.
fn shrink_card_art(original: &std::path::Path) -> Option<std::path::PathBuf> {
    let small = card_art_file(original);
    if small.is_file() {
        return Some(small);
    }
    // Decode the image first so a corrupt or non-image cached original (e.g.
    // an HTML error page from an earlier run) is discarded and eligible for
    // re-download, while write failures keep a valid original intact.
    let decoded = image::ImageReader::open(original)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.decode().ok());
    let Some(img) = decoded else {
        let _ = std::fs::remove_file(original);
        return None;
    };
    let (width, height) = (img.width(), img.height());
    let scale = (CARD_ART_LONGEST as f32 / width.max(height) as f32).min(1.0);
    let (w, h) = (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    );
    // JPEG has no alpha; RGB also halves the transient buffer for big covers.
    let resized = image::imageops::resize(&img.to_rgb8(), w, h, image::imageops::FilterType::Lanczos3);
    let seq = PART_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = small.with_extension(format!("{seq}.part.jpg"));
    let file = std::fs::File::create(&tmp).ok()?;
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 88);
    if resized.write_with_encoder(encoder).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    if std::fs::rename(&tmp, &small).is_ok() {
        Some(small)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

/// Local art file for a game, if already prefetched.
pub fn cached_art_path(game: &Game) -> Option<std::path::PathBuf> {
    let path = art_cache_path(&art_cache_dir()?, game);
    path.is_file().then_some(path)
}

/// Monotonic sequence for temporary download/resize filenames so concurrent
/// art jobs for the same game never race on the same `.part` path.
static PART_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// In-memory cache of resolved card-art paths keyed by `(game_id, art_url)` so
/// `render()` does not issue 100+ synchronous filesystem `stat()` calls per
/// frame on the Games page, and artwork URL updates are never masked by an old
/// hit or miss.
static CARD_ART_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(String, Option<String>), Option<std::path::PathBuf>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn card_art_key(game: &Game) -> (String, Option<String>) {
    (game.id.clone(), game.art_url())
}

/// Art file cards should load: only the card-sized copy.
///
/// Falling back to the original would decode a 12 MB cover the moment a card
/// paints, before prefetch has finished shrinking it - the exact spike this
/// cache exists to avoid. Until the copy lands the card shows its letter tile,
/// then repaints when prefetch notifies.
pub fn card_art_path(game: &Game) -> Option<std::path::PathBuf> {
    let key = card_art_key(game);
    if let Ok(cache) = CARD_ART_CACHE.lock() {
        if let Some(cached) = cache.get(&key) {
            return cached.clone();
        }
    }
    let resolved = cached_art_path(game)
        .map(|original| card_art_file(&original))
        .filter(|small| small.is_file());
    if let Ok(mut cache) = CARD_ART_CACHE.lock() {
        cache.insert(key, resolved.clone());
    }
    resolved
}

fn is_valid_image(path: &std::path::Path) -> bool {
    image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.decode().ok())
        .is_some()
}

fn finalize_download(ok: bool, tmp: &std::path::Path, target: &std::path::Path) -> bool {
    if ok && tmp.is_file() && is_valid_image(tmp) && std::fs::rename(tmp, target).is_ok() {
        true
    } else {
        let _ = std::fs::remove_file(tmp);
        false
    }
}

fn download_art(url: &str, tmp: &std::path::Path, target: &std::path::Path) -> bool {
    let status = crate::proc::quiet(
        std::process::Command::new("curl")
            .args([
                "-sSfL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-filesize",
                "20971520",
                "-m",
                "20",
                "-o",
            ])
            .arg(tmp)
            .arg("--")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()),
    )
    .status();
    finalize_download(status.is_ok_and(|s| s.success()), tmp, target)
}

/// Download missing art for all games with a resolvable URL using a small
/// bounded worker pool so first-launch cover art populates quickly without
/// hammering the CDN. Blocking; callers must run this off the UI thread.
pub fn prefetch_art(games: &[Game]) {
    let Some(dir) = art_cache_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = games.len().min(4).max(1);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(game) = games.get(idx) else { break };
                let Some(url) = game.art_url() else { continue };
                let target = art_cache_path(&dir, game);
                if !target.is_file() {
                    let seq = PART_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let tmp = dir.join(format!("{}.{}.part", game.id, seq));
                    if !download_art(&url, &tmp, &target) {
                        if let Some(fallback) = game.fallback_art_url() {
                            let seq = PART_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let fallback_tmp = dir.join(format!("{}.{}.part", game.id, seq));
                            let _ = download_art(&fallback, &fallback_tmp, &target);
                        }
                    }
                }
                if target.is_file() {
                    match shrink_card_art(&target) {
                        Some(small) => {
                            if let Ok(mut cache) = CARD_ART_CACHE.lock() {
                                cache.insert(card_art_key(game), Some(small));
                            }
                        }
                        None => {
                            crate::logging::log(&format!("[games] could not prepare card art for {}", game.id));
                        }
                    }
                }
            });
        }
    });
}

#[derive(Deserialize)]
struct GamesFile {
    games: Vec<Game>,
}

/// Embedded catalog (`public/games.json` at build time).
const GAMES_JSON: &str = include_str!("../../public/games.json");

/// Parsed once: the app, both watchers, and the art prefetch each call
/// `load_catalog` at startup, and every caller needs its own mutable copy.
static CATALOG: std::sync::LazyLock<Vec<Game>> = std::sync::LazyLock::new(|| {
    match serde_json::from_str::<GamesFile>(GAMES_JSON) {
        Ok(file) => file.games,
        Err(e) => {
            crate::logging::log(&format!("[games] catalog failed to parse: {e}"));
            Vec::new()
        }
    }
});

/// Load the catalog; `installed` starts false until a scan completes.
pub fn load_catalog() -> Vec<Game> {
    CATALOG.clone()
}

/// Refresh installed state from Steam, Epic, and Riot manifests. Blocking;
/// callers must run this off the UI thread. Missing launchers clear old state.
pub fn mark_installed(games: &mut [Game]) {
    let _ = scan_and_discover(games);
}

pub(crate) use install_scan::ScanResult;

/// Refresh installed state on `games` and return all additionally installed
/// Steam and Epic games discovered from launcher manifests. Blocking; callers
/// must run this off the UI thread.
pub fn scan_and_discover(games: &mut [Game]) -> Vec<Game> {
    scan_and_discover_with_status(games).discovered
}

/// Same as [`scan_and_discover`], also reporting whether an optional Epic
/// source directory failed to read so reconciliation can defer pruning.
pub(crate) fn scan_and_discover_with_status(games: &mut [Game]) -> ScanResult {
    let result = install_scan::scan_and_discover(games);
    // No launcher knows about user-added custom entries.
    for game in games.iter_mut().filter(|g| g.custom) {
        game.installed = true;
    }
    result
}

/// The catalog followed by the user's own entries.
pub fn load_all() -> Vec<Game> {
    let mut games = load_catalog();
    games.extend(custom::load().iter().map(custom::Entry::to_game));
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_loads_with_art_chain() {
        let games = load_catalog();
        assert!(!games.is_empty());
        let cs2 = games.iter().find(|g| g.id == "counter-strike-2").unwrap();
        assert_eq!(
            cs2.art_url().as_deref(),
            Some("https://cdn.cloudflare.steamstatic.com/steam/apps/730/library_600x900_2x.jpg")
        );
        assert_eq!(cs2.mark(), 'C');
    }

    #[test]
    fn catalog_retains_launcher_ids_and_skips_runtime_state() {
        let games = load_catalog();
        assert_eq!(
            games
                .iter()
                .find(|game| game.id == "fortnite")
                .unwrap()
                .epic_id
                .as_deref(),
            Some("Fortnite")
        );
        assert_eq!(
            games
                .iter()
                .find(|game| game.id == "league-of-legends")
                .unwrap()
                .riot_id
                .as_deref(),
            Some("league_of_legends")
        );
        assert!(games.iter().all(|game| !game.installed && !game.running));
        let mut game = games[0].clone();
        game.installed = true;
        game.running = true;
        let json = serde_json::to_value(game).unwrap();
        assert!(json.get("installed").is_none());
        assert!(json.get("running").is_none());
        assert!(json.get("epicId").is_some());
        assert!(json.get("riotId").is_some());
    }

    #[test]
    fn explicit_artwork_wins_over_steam() {
        let game = Game {
            id: "x".into(),
            name: "X".into(),
            artwork: Some("https://example.com/a.jpg".into()),
            steam_app_id: Some(1),
            epic_id: None,
            riot_id: None,
            executables: vec![],
            installed: false,
            running: false,
            custom: false,
            discovered: false,
            install_dir: None,
        };
        assert_eq!(game.art_url().as_deref(), Some("https://example.com/a.jpg"));
    }

    #[test]
    fn card_art_shrinks_to_400px() {
        let dir = std::env::temp_dir().join(format!("openmouse-card-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let original = dir.join("cover.jpg");
        let cover = image::RgbImage::from_fn(1200, 1800, |x, y| image::Rgb([x as u8, y as u8, 96]));
        cover.save(&original).unwrap();

        let small = shrink_card_art(&original).expect("shrink failed");
        assert_eq!(small, dir.join("cover@card.jpg"));
        assert_eq!(image::image_dimensions(&small).unwrap(), (267, 400));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finalize_download_removes_temp_file_when_rename_fails() {
        let dir = std::env::temp_dir().join(format!("openmouse-art-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("target/nested")).unwrap();
        let tmp = dir.join("game.0.part");
        let target = dir.join("target");
        std::fs::write(&tmp, b"downloaded").unwrap();

        assert!(!finalize_download(true, &tmp, &target));
        assert!(!tmp.exists(), "temp file must be removed when rename fails");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn card_art_cache_key_tracks_artwork_url_changes() {
        let mut g = Game {
            id: "epic-cache-key-test".into(),
            name: "Test".into(),
            artwork: None,
            steam_app_id: None,
            epic_id: Some("Test".into()),
            riot_id: None,
            executables: vec![],
            installed: true,
            running: false,
            custom: false,
            discovered: true,
            install_dir: None,
        };
        let key_none = card_art_key(&g);
        g.artwork = Some("https://cdn.example.com/v1.jpg".into());
        let key_v1 = card_art_key(&g);
        g.artwork = Some("https://cdn.example.com/v2.jpg".into());
        let key_v2 = card_art_key(&g);
        assert_ne!(key_none, key_v1);
        assert_ne!(key_v1, key_v2);
    }
}
