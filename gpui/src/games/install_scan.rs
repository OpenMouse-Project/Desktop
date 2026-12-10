//! Filesystem-only launcher detection. Manifest IDs, never display names, are
//! matched to the catalog; each scan recomputes installed state from scratch.

use super::Game;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
struct Roots {
    steam: Vec<PathBuf>,
    /// Official Epic Games Launcher `Data/Manifests` directories.
    epic: Vec<PathBuf>,
    /// Heroic / Legendary / Rare `installed.json` manifest files.
    legendary_installed: Vec<PathBuf>,
    /// Wine prefixes whose `drive_c/ProgramData/Epic/EpicGamesLauncher/Data/Manifests`
    /// may contain Windows Epic Games Launcher `.item` manifests.
    wine_prefixes: Vec<PathBuf>,
    /// True when an existing Bottles directory (or an entry inside it) failed
    /// to read with a non-NotFound I/O error; callers should preserve prior
    /// Epic installs rather than pruning them as uninstalled.
    incomplete_epic_scan: bool,
    riot: Vec<PathBuf>,
    league_bundles: Vec<PathBuf>,
}

impl Roots {
    fn discover() -> Self {
        #[cfg(target_os = "macos")]
        {
            let mut roots = Self::default();
            if let Some(home) = dirs::home_dir() {
                roots
                    .steam
                    .push(home.join("Library/Application Support/Steam"));
                // Observed macOS EGL deployment: jpallagrosi/unrealEpic_multiUser,
                // epicManifests_cp.sh (the author's tested ARM/Intel deployment).
                roots.epic.push(
                    home.join("Library/Application Support/Epic/EpicGamesLauncher/Data/Manifests"),
                );
                roots.legendary_installed.push(
                    home.join("Library/Application Support/heroic/legendaryConfig/legendary/installed.json"),
                );
                roots
                    .legendary_installed
                    .push(home.join(".config/legendary/installed.json"));
                roots
                    .league_bundles
                    .push(home.join("Applications/League of Legends.app"));
            }
            // Riot's Mac reinstall article documents /Applications and
            // /Users/Shared/Riot Games. The install JSON at this shared root is
            // independently observed in reddit.com/r/leagueoflegends/comments/137bwla.
            roots.riot.push(PathBuf::from("/Users/Shared/Riot Games"));
            roots
                .league_bundles
                .push(PathBuf::from("/Applications/League of Legends.app"));
            roots
        }
        #[cfg(target_os = "windows")]
        {
            let mut roots = Self::default();
            roots.steam.extend(windows_registry::steam_roots());
            for (key, default) in [
                ("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                ("ProgramFiles", r"C:\Program Files"),
            ] {
                roots.steam.push(env_path(key, default).join("Steam"));
            }
            let data = env_path("ProgramData", r"C:\ProgramData");
            roots
                .epic
                .push(data.join("Epic/EpicGamesLauncher/Data/Manifests"));
            if let Some(config) = dirs::config_dir() {
                roots
                    .legendary_installed
                    .push(config.join("heroic/legendaryConfig/legendary/installed.json"));
            }
            if let Some(home) = dirs::home_dir() {
                roots
                    .legendary_installed
                    .push(home.join(".config/legendary/installed.json"));
            }
            roots.riot.push(data.join("Riot Games"));
            roots
        }
        #[cfg(target_os = "linux")]
        {
            let mut roots = Self::default();
            let config = dirs::config_dir();
            if let Some(home) = dirs::home_dir() {
                roots.steam.extend(linux_steam_roots(&home, dirs::data_dir().as_deref()));
                roots
                    .legendary_installed
                    .extend(linux_legendary_files(&home, config.as_deref()));
                let (wine_prefixes, incomplete_epic_scan) = linux_wine_prefixes(&home);
                roots.wine_prefixes.extend(wine_prefixes);
                roots.incomplete_epic_scan |= incomplete_epic_scan;
            }
            roots
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        Self::default()
    }
}

#[cfg(target_os = "linux")]
fn linux_steam_roots(home: &Path, data_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".steam/root"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join("snap/steam/common/.local/share/Steam"),
    ];
    if let Some(data) = data_dir {
        roots.push(data.join("Steam"));
    }
    roots
}

#[cfg(target_os = "linux")]
fn linux_legendary_files(home: &Path, config_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut files = vec![
        home.join(".config/heroic/legendaryConfig/legendary/installed.json"),
        home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic/legendaryConfig/legendary/installed.json"),
        home.join(".config/legendary/installed.json"),
        home.join(".var/app/io.github.dummerle.rare/config/legendary/installed.json"),
    ];
    if let Some(config) = config_dir {
        files.push(config.join("heroic/legendaryConfig/legendary/installed.json"));
        files.push(config.join("legendary/installed.json"));
    }
    files
}

#[cfg(target_os = "linux")]
fn linux_wine_prefixes(home: &Path) -> (Vec<PathBuf>, bool) {
    let mut prefixes = vec![
        home.join(".wine"),
        home.join("Games/epic-games-store"),
    ];
    let (bottles, incomplete) = collect_bottles_prefixes(&[
        home.join(".local/share/bottles/bottles"),
        home.join(".var/app/com.usebottles.bottles/data/bottles/bottles"),
    ]);
    prefixes.extend(bottles);
    (prefixes, incomplete)
}

#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn collect_bottles_prefixes(bottles_dirs: &[PathBuf]) -> (Vec<PathBuf>, bool) {
    let mut prefixes = Vec::new();
    let mut incomplete = false;
    for bottles_dir in bottles_dirs {
        match std::fs::read_dir(bottles_dir) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => {
                            let path = entry.path();
                            if path.is_dir() {
                                prefixes.push(path);
                            }
                        }
                        Err(_) => incomplete = true,
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => incomplete = true,
        }
    }
    (prefixes, incomplete)
}

#[cfg(target_os = "windows")]
fn env_path(key: &str, default: &str) -> PathBuf {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}

struct SteamInstall {
    app_id: u32,
    name: Option<String>,
    install_dir: PathBuf,
}

struct EpicInstall {
    app_name: String,
    display_name: Option<String>,
    install_location: PathBuf,
    executables: Vec<String>,
    artwork: Option<String>,
    /// True for playable games; false for Unreal Engine installs, plugins, and DLCs.
    discoverable: bool,
}

#[derive(Default)]
struct Installed {
    steam: HashMap<u32, SteamInstall>,
    epic: HashMap<String, EpicInstall>,
    riot: HashSet<&'static str>,
    /// Catalog ids found in the OS's installed-programs list. A last resort
    /// for launchers with no manifest of their own (EA's Apex, Battle.net's
    /// Overwatch, and so on).
    programs: HashSet<String>,
}

pub(crate) struct ScanResult {
    pub(crate) discovered: Vec<Game>,
    /// True when an optional Epic source directory (such as Bottles) existed
    /// but failed to read, so missing Epic entries must not be pruned as
    /// uninstalled on this pass.
    pub(crate) incomplete_epic_scan: bool,
}

pub(super) fn scan_and_discover(games: &mut [Game]) -> ScanResult {
    scan_with_roots(games, &Roots::discover())
}

#[cfg(test)]
fn mark_with_roots(games: &mut [Game], roots: &Roots) {
    let _ = scan_with_roots(games, roots);
}

fn scan_with_roots(games: &mut [Game], roots: &Roots) -> ScanResult {
    let mut installed = Installed::default();
    let mut incomplete_epic_scan = roots.incomplete_epic_scan;
    scan_steam(&roots.steam, &mut installed.steam);
    incomplete_epic_scan |= scan_epic(&roots.epic, None, &mut installed.epic);
    for prefix in unique_existing_dirs(&roots.wine_prefixes) {
        let manifests = prefix.join("drive_c/ProgramData/Epic/EpicGamesLauncher/Data/Manifests");
        incomplete_epic_scan |= scan_epic(&[manifests], Some(&prefix), &mut installed.epic);
    }
    scan_legendary(&roots.legendary_installed, &mut installed.epic);
    scan_riot(roots, &mut installed.riot);
    scan_installed_programs(games, &mut installed.programs);

    // Track launcher IDs already covered by static catalog entries so we never
    // emit duplicate cards for games in `public/games.json`.
    let mut catalog_steam: HashSet<u32> = HashSet::new();
    let mut catalog_epic: HashSet<String> = HashSet::new();
    for game in games.iter().filter(|g| !g.discovered && !g.custom) {
        if let Some(id) = game.steam_app_id {
            catalog_steam.insert(id);
        }
        if let Some(id) = game.epic_id.as_deref() {
            catalog_epic.insert(id.to_ascii_lowercase());
        }
    }

    for game in games.iter_mut() {
        let steam = game
            .steam_app_id
            .and_then(|id| installed.steam.get(&id));
        let epic = game
            .epic_id
            .as_deref()
            .and_then(|id| installed.epic.get(&id.to_ascii_lowercase()));
        let riot = game
            .riot_id
            .as_deref()
            .is_some_and(|id| installed.riot.contains(id));
        game.installed = steam.is_some()
            || epic.is_some()
            || riot
            || installed.programs.contains(&game.id);
        game.install_dir = steam
            .map(|entry| entry.install_dir.clone())
            .or_else(|| epic.map(|entry| entry.install_location.clone()));
    }

    let mut discovered = Vec::new();
    let mut seen_ids = HashSet::new();

    for entry in installed.steam.values() {
        if catalog_steam.contains(&entry.app_id) {
            continue;
        }
        let Some(name) = entry.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) else {
            continue;
        };
        if is_steam_tool(entry.app_id, name) {
            continue;
        }
        let id = format!("steam-{}", entry.app_id);
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        discovered.push(Game {
            id,
            name: name.to_string(),
            artwork: None,
            steam_app_id: Some(entry.app_id),
            epic_id: None,
            riot_id: None,
            executables: Vec::new(),
            installed: true,
            running: false,
            custom: false,
            discovered: true,
            install_dir: Some(entry.install_dir.clone()),
        });
    }

    for entry in installed.epic.values() {
        if !entry.discoverable || catalog_epic.contains(&entry.app_name.to_ascii_lowercase()) {
            continue;
        }
        let name = entry
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(entry.app_name.as_str());
        let id = epic_game_id(&entry.app_name);
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        discovered.push(Game {
            id,
            name: name.to_string(),
            artwork: entry.artwork.clone(),
            steam_app_id: None,
            epic_id: Some(entry.app_name.clone()),
            riot_id: None,
            executables: entry.executables.clone(),
            installed: true,
            running: false,
            custom: false,
            discovered: true,
            install_dir: Some(entry.install_location.clone()),
        });
    }

    discovered.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    ScanResult {
        discovered,
        incomplete_epic_scan,
    }
}

/// Stable, collision-free, filesystem-safe ID for an auto-discovered Epic Games
/// title. Pure `[a-z0-9_]` names map directly to `epic-<name>`; any other name
/// includes a deterministic 64-bit FNV-1a hash of the full canonical app name
/// after a `-` separator so distinct names like `Foo-Bar` and `Foo.Bar` never
/// collide and never depend on scan order.
fn epic_game_id(app_name: &str) -> String {
    let canonical = app_name.trim().to_ascii_lowercase();
    if !canonical.is_empty()
        && canonical
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return format!("epic-{canonical}");
    }
    let mut slug = String::with_capacity(canonical.len().min(40));
    let mut prev_dash = false;
    for ch in canonical.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    let hash = fnv1a_64(canonical.as_bytes());
    if slug.is_empty() {
        format!("epic--{hash:016x}")
    } else {
        format!("epic-{slug}-{hash:016x}")
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x00000100000001b3);
    }
    hash
}

/// Steam tools, runtimes, and redistributables that live in `steamapps/`
/// alongside real games and should not appear as game cards.
fn is_steam_tool(app_id: u32, name: &str) -> bool {
    const KNOWN_TOOL_IDS: &[u32] = &[
        228980,  // Steamworks Common Redistributables
        250820,  // SteamVR
        1070560, // Steam Linux Runtime 1.0 (scout)
        1391110, // Steam Linux Runtime 2.0 (soldier)
        1628350, // Steam Linux Runtime 3.0 (sniper)
        1161040, // Proton BattlEye Runtime
        1826330, // Proton EasyAntiCheat Runtime
        858280,  // Proton 3.7
        930400,  // Proton 3.7 Beta
        961940,  // Proton 3.16
        1054830, // Proton 4.2
        1113280, // Proton 4.11
        1245040, // Proton 5.0
        1420170, // Proton 5.13
        1493710, // Proton Experimental
        1580130, // Proton 6.3
        1887720, // Proton 7.0
        2180100, // Proton Hotfix
        2230260, // Proton Next
        2348590, // Proton 8.0
        2805730, // Proton 9.0
        3658110, // Proton 10.0
    ];
    if KNOWN_TOOL_IDS.contains(&app_id) {
        return true;
    }
    let lower = name.trim().to_ascii_lowercase();
    if lower == "steamworks common redistributables"
        || lower == "steamvr"
        || lower.starts_with("steam linux runtime")
        || lower.ends_with(" dedicated server")
    {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("proton ") {
        if rest.starts_with("experimental")
            || rest.starts_with("hotfix")
            || rest.starts_with("next")
            || rest.starts_with("battleye")
            || rest.starts_with("easyanticheat")
            || rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

/// Non-Windows platforms have no central uninstall registry; launcher
/// manifests above cover the games we know about there.
#[cfg(not(target_os = "windows"))]
fn scan_installed_programs(_games: &[Game], _ids: &mut HashSet<String>) {}

/// Windows records every installed game under Uninstall, including EA and
/// Battle.net titles that publish no manifest we recognise. Only an exact
/// catalog name with a real executable on disk counts: stale entries and
/// similarly named tools never make a game look installed.
#[cfg(target_os = "windows")]
fn scan_installed_programs(games: &[Game], ids: &mut HashSet<String>) {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    let index = build_executable_index(games);
    let mut seen_dirs = HashSet::new();

    for (root, path) in [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ] {
        let Ok(key) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for name in key.enum_keys().flatten() {
            let Ok(entry) = key.open_subkey(&name) else { continue };
            // `DisplayIcon` may point at a .ico resource; that is not evidence
            // the game is installed. Only an executable counts, otherwise look
            // in InstallLocation (also covers Store entries with no icon).
            let icon = entry
                .get_value::<String, _>("DisplayIcon")
                .ok()
                .map(|value| icon_file(&value).to_path_buf());
            if let Some(id) = icon
                .as_deref()
                .and_then(|path| match_executable_icon(&index, path))
            {
                ids.insert(id.to_string());
                continue;
            }
            let Some(location) = entry
                .get_value::<String, _>("InstallLocation")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .map(PathBuf::from)
            else {
                continue;
            };
            if !seen_dirs.insert(location.clone()) {
                continue;
            }
            if let Some(id) = match_install_dir(&index, &location) {
                ids.insert(id.to_string());
            }
        }
    }
}

fn build_executable_index(games: &[Game]) -> HashMap<String, &str> {
    let mut index = HashMap::new();
    for game in games {
        for candidate in &game.executables {
            index
                .entry(executable_key(candidate))
                .or_insert(game.id.as_str());
        }
    }
    index
}

fn match_executable_icon<'a>(index: &HashMap<String, &'a str>, path: &Path) -> Option<&'a str> {
    if !is_executable(path) {
        return None;
    }
    let id = index.get(&executable_key(path)).copied()?;
    path.is_file().then_some(id)
}

/// The display name may differ from the catalog's, so also check the install
/// directory for one of the executables the catalog knows.
fn match_install_dir<'a>(index: &HashMap<String, &'a str>, dir: &Path) -> Option<&'a str> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_executable(&path) {
            continue;
        }
        let Some(&id) = index.get(&executable_key(&path)) else {
            continue;
        };
        if entry.file_type().is_ok_and(|ft| ft.is_file()) {
            return Some(id);
        }
    }
    None
}

/// Pure part of the uninstall scan, kept separate so it can be tested
/// without touching the real registry. The display name is irrelevant: a
/// catalog executable must exist, either as the icon target itself or in the
/// install directory. No executable match means not installed.
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
fn installed_program<'a>(
    games: &'a [Game],
    icon: Option<&Path>,
    install_dir: Option<&Path>,
) -> Option<&'a str> {
    let index = build_executable_index(games);
    icon.and_then(|path| match_executable_icon(&index, path))
        .or_else(|| install_dir.and_then(|dir| match_install_dir(&index, dir)))
}

fn is_executable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

/// `DisplayIcon` is often `"C:\...\game.exe"` or `"...\game.exe",0`.
/// Only a trailing numeric resource index is decoration; a comma inside the
/// path (`Apex, Legends`) is part of the file name.
fn icon_file(value: &str) -> &Path {
    let value = value.trim();
    let path = if let Some(rest) = value.strip_prefix('"') {
        rest.split_once('"').map_or(rest, |(path, _)| path)
    } else {
        let end = value
            .rfind(',')
            .filter(|&comma| {
                let index = value[comma + 1..].trim();
                !index.is_empty() && index.chars().all(|ch| ch.is_ascii_digit())
            })
            .unwrap_or(value.len());
        &value[..end]
    };
    Path::new(path.trim())
}

/// Compare executables without the launcher's build suffixes: EA's
/// `r5apex_dx12.exe` and Steam's `r5apex.exe` are the same game.
fn executable_key(value: impl AsRef<Path>) -> String {
    let stem = value
        .as_ref()
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let mut key: String = stem.chars().filter(|ch| ch.is_ascii_alphanumeric()).collect();
    for suffix in ["win64shipping", "win32shipping", "dx12", "dx11", "win64", "shipping", "retail", "x64"] {
        if let Some(bare) = key.strip_suffix(suffix) {
            key = bare.to_string();
            break;
        }
    }
    key
}

fn unique_existing_dirs<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Vec<PathBuf> {
    let mut paths: Vec<_> = paths
        .into_iter()
        .filter_map(|path| {
            let path = std::fs::canonicalize(path).ok()?;
            path.is_dir().then_some(path)
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn steam_libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let roots = unique_existing_dirs(roots);
    let mut libraries = Vec::new();
    for root in roots {
        // Current Steam uses steamapps; older clients used config.
        for relative in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
            if let Ok(text) = std::fs::read_to_string(root.join(relative)) {
                libraries.extend(library_paths(&text));
            }
        }
        libraries.push(root);
    }
    unique_existing_dirs(libraries)
}

fn library_paths(text: &str) -> Vec<PathBuf> {
    let Some(vdf) = vdf::parse(text) else {
        return Vec::new();
    };
    let Some(folders) = vdf.map("libraryfolders") else {
        return Vec::new();
    };
    folders
        .0
        .iter()
        .filter_map(|(index, value)| {
            // Ignore legacy TimeNextStatsReport etc., even if their values are strings.
            if index.parse::<u32>().is_err() {
                return None;
            }
            let path = match value {
                vdf::Value::Text(path) => path.as_str(),
                vdf::Value::Map(map) => map.text("path")?,
            };
            (!path.trim().is_empty()).then(|| PathBuf::from(path))
        })
        .collect()
}

fn scan_steam(roots: &[PathBuf], found: &mut HashMap<u32, SteamInstall>) {
    for library in steam_libraries(roots) {
        let Ok(entries) = std::fs::read_dir(library.join("steamapps")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            let Some(file_id) = name
                .strip_prefix("appmanifest_")
                .and_then(|name| name.strip_suffix(".acf"))
                .and_then(|id| id.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(doc) = vdf::parse(&text) else {
                continue;
            };
            let Some(state) = doc.map("appstate") else {
                continue;
            };
            let Some(id) = state.text("appid").and_then(|id| id.parse::<u32>().ok()) else {
                continue;
            };
            if id != file_id {
                continue;
            }
            if let Some(flags) = state.text("stateflags") {
                // Steam EAppStateFullyInstalled (4); incomplete downloads must
                // not become installed simply because they created a folder.
                let updating = state.map("installeddepots").is_some_and(|depots| !depots.0.is_empty());
                if !flags
                    .parse::<u32>()
                    .is_ok_and(|flags| flags & 4 != 0 || (updating && flags & 1 == 0 && flags & 0x702 != 0))
                {
                    continue;
                }
            }
            let Some(dir) = state.text("installdir").and_then(safe_relative) else {
                continue;
            };
            let install_dir = library.join("steamapps/common").join(dir);
            if install_dir.is_dir() {
                let title = state
                    .text("name")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                found.entry(id).or_insert(SteamInstall {
                    app_id: id,
                    name: title,
                    install_dir,
                });
            }
        }
    }
}

// Manifest-relative payload paths must not resolve to the install root itself
// or outside it. Handle Windows separators on fixture-host platforms too.
fn safe_relative(text: &str) -> Option<PathBuf> {
    let normalized = text.replace('\\', "/");
    if normalized.trim().is_empty() || normalized.contains(':') {
        return None;
    }
    let path = PathBuf::from(normalized);
    if !path
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    app_name: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    main_game_app_name: Option<String>,
    #[serde(default)]
    app_categories: Vec<String>,
    install_location: String,
    launch_executable: String,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: bool,
}

fn scan_epic(
    roots: &[PathBuf],
    wine_prefix: Option<&Path>,
    found: &mut HashMap<String, EpicInstall>,
) -> bool {
    let mut seen_roots = HashSet::new();
    let mut incomplete = false;
    for root in roots {
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if !seen_roots.insert(key) {
            continue;
        }
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                incomplete = true;
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                incomplete = true;
                continue;
            };
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("item"))
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_str::<EpicManifest>(&text) else {
                continue;
            };
            let app_name = manifest.app_name.trim();
            if app_name.is_empty() || manifest.incomplete {
                continue;
            }
            let Some(install_location) =
                resolve_install_location(&manifest.install_location, wine_prefix)
            else {
                continue;
            };
            if !install_location.is_dir() {
                continue;
            }
            let Some(executable_rel) = safe_relative(&manifest.launch_executable) else {
                continue;
            };
            let executable = install_location.join(executable_rel);
            let Some(executables) = payload_executables(&executable) else {
                continue;
            };
            let is_dlc = manifest
                .main_game_app_name
                .as_deref()
                .map(str::trim)
                .is_some_and(|main| !main.is_empty() && !main.eq_ignore_ascii_case(app_name));
            let is_non_game = !manifest.app_categories.is_empty()
                && !manifest
                    .app_categories
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case("games"));
            let discoverable = !is_dlc && !is_non_game;
            found
                .entry(app_name.to_ascii_lowercase())
                .or_insert(EpicInstall {
                    app_name: app_name.to_string(),
                    display_name: manifest
                        .display_name
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    install_location,
                    executables,
                    artwork: None,
                    discoverable,
                });
        }
    }
    incomplete
}

/// Resolve an Epic manifest's `InstallLocation`. Inside a Wine prefix, translate
/// Windows drive paths (`C:\...`, `Z:\...`, or `dosdevices/<drive>:`) onto the host filesystem.
fn resolve_install_location(raw: &str, wine_prefix: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Some(prefix) = wine_prefix else {
        return Some(PathBuf::from(trimmed));
    };
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let root = match drive {
            'c' => prefix.join("drive_c"),
            'z' => PathBuf::from("/"),
            other => prefix.join("dosdevices").join(format!("{other}:")),
        };
        let tail = trimmed[3..].trim_start_matches(['\\', '/']);
        if tail.is_empty() {
            return Some(root);
        }
        let rest = safe_relative(tail)?;
        return Some(root.join(rest));
    }
    let direct = PathBuf::from(trimmed);
    direct.is_absolute().then_some(direct)
}

/// Verify a launch target exists on disk (file or macOS `.app` bundle) and
/// return the executable basename(s) it launches as.
fn payload_executables(executable: &Path) -> Option<Vec<String>> {
    if is_app_bundle(executable) {
        let stem = executable.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let mut inside: Vec<String> = std::fs::read_dir(executable.join("Contents/MacOS"))
            .ok()?
            .flatten()
            .filter(|entry| entry.path().is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        inside.sort();
        if let Some(pos) = inside.iter().position(|n| n.eq_ignore_ascii_case(stem)) {
            let main = inside.remove(pos);
            inside.insert(0, main);
        }
        return Some(inside);
    }
    if executable.is_file() {
        let name = executable
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        return Some(name.into_iter().collect());
    }
    None
}

#[derive(serde::Deserialize)]
struct LegendaryEntry {
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    install_path: String,
    #[serde(default)]
    executable: String,
    #[serde(default)]
    is_dlc: bool,
}

/// Scan Heroic Games Launcher / Legendary / Rare `installed.json` manifests
/// (primarily how Epic Games titles are installed on Linux, and also usable on
/// macOS and Windows).
fn scan_legendary(files: &[PathBuf], found: &mut HashMap<String, EpicInstall>) {
    let mut seen_files = HashSet::new();
    for file in files {
        let Ok(canonical) = std::fs::canonicalize(file) else {
            continue;
        };
        if !canonical.is_file() || !seen_files.insert(canonical.clone()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&canonical) else {
            continue;
        };
        let Ok(entries) = serde_json::from_str::<HashMap<String, LegendaryEntry>>(&text) else {
            continue;
        };
        let meta_dir = canonical.parent().map(|dir| dir.join("metadata"));
        for (key, entry) in entries {
            let app_name = if entry.app_name.trim().is_empty() {
                key.trim().to_string()
            } else {
                entry.app_name.trim().to_string()
            };
            if app_name.is_empty() || entry.install_path.trim().is_empty() {
                continue;
            }
            let install_location = PathBuf::from(entry.install_path.trim());
            if !install_location.is_dir() {
                continue;
            }
            let executables = if entry.executable.trim().is_empty() {
                Vec::new()
            } else if let Some(rel) = safe_relative(&entry.executable) {
                let target = install_location.join(rel);
                match payload_executables(&target) {
                    Some(exes) => exes,
                    None => continue,
                }
            } else {
                continue;
            };
            let artwork = meta_dir
                .as_deref()
                .and_then(|dir| legendary_artwork(dir, &app_name));
            let display_name = {
                let title = entry.title.trim();
                (!title.is_empty()).then(|| title.to_string())
            };
            match found.entry(app_name.to_ascii_lowercase()) {
                std::collections::hash_map::Entry::Occupied(mut existing) => {
                    if existing.get().artwork.is_none() && artwork.is_some() {
                        existing.get_mut().artwork = artwork;
                    }
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(EpicInstall {
                        app_name,
                        display_name,
                        install_location,
                        executables,
                        artwork,
                        discoverable: !entry.is_dlc,
                    });
                }
            }
        }
    }
}

/// Read cover art URL from Legendary's local per-game metadata cache, if present.
fn legendary_artwork(meta_dir: &Path, app_name: &str) -> Option<String> {
    let safe_name = safe_relative(app_name)?;
    if safe_name.components().count() != 1 {
        return None;
    }
    let path = meta_dir.join(format!("{}.json", safe_name.to_string_lossy()));
    let text = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let images = json
        .get("metadata")
        .and_then(|m| m.get("keyImages"))
        .and_then(|v| v.as_array())?;
    for preferred in [
        "DieselGameBoxTall",
        "OfferImageTall",
        "DieselGameBox",
        "Thumbnail",
    ] {
        for image in images {
            let kind = image.get("type").and_then(|v| v.as_str()).unwrap_or_default();
            let url = image.get("url").and_then(|v| v.as_str()).unwrap_or_default();
            if kind == preferred && url.starts_with("https://") {
                return Some(url.to_string());
            }
        }
    }
    None
}

fn is_app_bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        && path.join("Contents/Info.plist").is_file()
        && std::fs::read_dir(path.join("Contents/MacOS"))
            .is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_file()))
}

fn riot_id_at(path: &Path) -> Option<&'static str> {
    // Recognize known products by exact payload/client names, not an arbitrary
    // substring of their install folder (custom install roots are supported).
    if path
        .join("ShooterGame/Binaries/Win64/VALORANT-Win64-Shipping.exe")
        .is_file()
    {
        return Some("valorant");
    }
    if path.join("LeagueClient.exe").is_file() || mac_league_payload(path) {
        return Some("league_of_legends");
    }
    None
}

fn mac_league_payload(path: &Path) -> bool {
    let lol = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        path.join("Contents/LoL")
    } else {
        path.to_path_buf()
    };
    is_app_bundle(&lol.join("LeagueClient.app"))
        || is_app_bundle(&lol.join("Game/League of Legends.app"))
}

fn scan_riot(roots: &Roots, ids: &mut HashSet<&'static str>) {
    for root in unique_existing_dirs(&roots.riot) {
        if let Ok(text) = std::fs::read_to_string(root.join("RiotClientInstalls.json")) {
            if let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(associated) = manifest
                    .get("associated_client")
                    .and_then(|value| value.as_object())
                {
                    for path in associated.keys() {
                        if let Some(id) = riot_id_at(Path::new(path)) {
                            ids.insert(id);
                        }
                    }
                }
            }
        }
        // Riot's product settings provide stable IDs even for installs with
        // shortcuts disabled. Uninstalled products omit product_install_full_path.
        // Observed schema: galaxy-riot-integration issue #6.
        for id in ["league_of_legends", "valorant"] {
            let product = format!("{id}.live");
            let settings = root
                .join("Metadata")
                .join(&product)
                .join(format!("{product}.product_settings.yaml"));
            let Ok(text) = std::fs::read_to_string(settings) else {
                continue;
            };
            let Some(path) = product_install_path(&text) else {
                continue;
            };
            if riot_id_at(&path) == Some(id) {
                ids.insert(id);
            }
        }
    }
    for bundle in &roots.league_bundles {
        if mac_league_payload(bundle) {
            ids.insert("league_of_legends");
        }
    }
}

// Only consume Riot's documented top-level path scalar, not arbitrary YAML.
// JSON double-quoted strings and YAML single-quoted/plain paths cover the
// launcher-generated field; unsupported compound/indented values are rejected.
fn product_install_path(text: &str) -> Option<PathBuf> {
    let mut found = None;
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let Some(value) = line.strip_prefix("product_install_full_path:") else {
            continue;
        };
        if found.is_some() {
            return None;
        }
        let value = value.trim();
        let value = if value.starts_with('"') {
            let mut stream = serde_json::Deserializer::from_str(value).into_iter::<String>();
            let parsed = stream.next()?.ok()?;
            let rest = value[stream.byte_offset()..].trim();
            if !rest.is_empty() && !rest.starts_with('#') {
                return None;
            }
            parsed
        } else if let Some(quoted) = value.strip_prefix('\'') {
            let mut chars = quoted.chars().peekable();
            let mut parsed = String::new();
            loop {
                match chars.next()? {
                    '\'' if chars.peek() == Some(&'\'') => {
                        chars.next();
                        parsed.push('\'');
                    }
                    '\'' => {
                        let rest: String = chars.collect();
                        if !rest.trim().is_empty() && !rest.trim().starts_with('#') {
                            return None;
                        }
                        break;
                    }
                    ch => parsed.push(ch),
                }
            }
            parsed
        } else {
            if value.starts_with(['[', '{', '&', '*', '|', '>', '!']) {
                return None;
            }
            value.split(" #").next()?.trim().to_owned()
        };
        if value.is_empty() {
            return None;
        }
        found = Some(PathBuf::from(value));
    }
    found
}

mod vdf {
    use super::HashMap;

    pub(super) enum Value {
        Text(String),
        Map(Map),
    }

    pub(super) struct Map(pub(super) HashMap<String, Value>);

    impl Map {
        pub(super) fn text(&self, key: &str) -> Option<&str> {
            match self.0.get(key)? {
                Value::Text(text) => Some(text),
                _ => None,
            }
        }
        pub(super) fn map(&self, key: &str) -> Option<&Map> {
            match self.0.get(key)? {
                Value::Map(map) => Some(map),
                _ => None,
            }
        }
    }

    pub(super) fn parse(text: &str) -> Option<Map> {
        let mut parser = Parser {
            text: text.trim_start_matches('\u{feff}').as_bytes(),
            pos: 0,
        };
        parser.entries(false, 0)
    }

    struct Parser<'a> {
        text: &'a [u8],
        pos: usize,
    }

    impl Parser<'_> {
        fn skip(&mut self) -> Option<()> {
            loop {
                while self.text.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
                    self.pos += 1;
                }
                if self.text.get(self.pos..self.pos + 2) == Some(b"//") {
                    while self.text.get(self.pos).is_some_and(|ch| *ch != b'\n') {
                        self.pos += 1;
                    }
                } else if self.text.get(self.pos..self.pos + 2) == Some(b"/*") {
                    self.pos += 2;
                    while self.text.get(self.pos..self.pos + 2) != Some(b"*/") {
                        if self.pos >= self.text.len() {
                            return None;
                        }
                        self.pos += 1;
                    }
                    self.pos += 2;
                } else {
                    return Some(());
                }
            }
        }

        fn entries(&mut self, nested: bool, depth: usize) -> Option<Map> {
            if depth > 32 {
                return None;
            }
            let mut entries = HashMap::new();
            loop {
                self.skip()?;
                match self.text.get(self.pos) {
                    None => return (!nested).then_some(Map(entries)),
                    Some(b'}') => {
                        if !nested {
                            return None;
                        }
                        self.pos += 1;
                        return Some(Map(entries));
                    }
                    _ => {}
                }
                let key = self.token()?.to_ascii_lowercase();
                self.skip()?;
                let value = if self.text.get(self.pos) == Some(&b'{') {
                    self.pos += 1;
                    Value::Map(self.entries(true, depth + 1)?)
                } else {
                    Value::Text(self.token()?)
                };
                // Ambiguous duplicate keys are malformed, rather than accepting
                // whichever directory/hash iteration happened to win.
                if entries.insert(key, value).is_some() {
                    return None;
                }
            }
        }

        fn token(&mut self) -> Option<String> {
            self.skip()?;
            if self.text.get(self.pos) == Some(&b'"') {
                self.pos += 1;
                let mut result = Vec::new();
                loop {
                    let ch = *self.text.get(self.pos)?;
                    self.pos += 1;
                    match ch {
                        b'"' => return String::from_utf8(result).ok(),
                        b'\\' => {
                            let escaped = *self.text.get(self.pos)?;
                            if escaped == b'\\' || escaped == b'"' {
                                result.push(escaped);
                                self.pos += 1;
                            } else {
                                result.push(ch);
                            }
                        }
                        _ => result.push(ch),
                    }
                }
            }
            let start = self.pos;
            while let Some(ch) = self.text.get(self.pos) {
                if ch.is_ascii_whitespace() || matches!(ch, b'{' | b'}' | b'"') {
                    break;
                }
                self.pos += 1;
            }
            if start == self.pos {
                return None;
            }
            String::from_utf8(self.text[start..self.pos].to_vec()).ok()
        }
    }
}

#[cfg(target_os = "windows")]
mod windows_registry {
    use super::PathBuf;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;

    type Hkey = *mut c_void;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            key: Hkey,
            subkey: *const u16,
            options: u32,
            access: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    fn read_path(root: Hkey, name: &str, view: u32) -> Option<PathBuf> {
        let subkey: Vec<u16> = "Software\\Valve\\Steam\0".encode_utf16().collect();
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let mut key = std::ptr::null_mut();
        // These pointers reference live, NUL-terminated UTF-16 buffers; the
        // fixed-size value buffer is sized in bytes for RegQueryValueExW.
        unsafe {
            if RegOpenKeyExW(root, subkey.as_ptr(), 0, 0x20019 | view, &mut key) != 0 {
                return None;
            }
            let mut data = [0u16; 32768];
            let mut size = std::mem::size_of_val(&data) as u32;
            let mut kind = 0;
            let status = RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                data.as_mut_ptr().cast(),
                &mut size,
            );
            RegCloseKey(key);
            if status != 0
                || kind != 1
                || !size.is_multiple_of(2)
                || size as usize > std::mem::size_of_val(&data)
            {
                return None;
            }
            let data = &data[..size as usize / 2];
            let end = data.iter().position(|ch| *ch == 0).unwrap_or(data.len());
            (end > 0).then(|| PathBuf::from(OsString::from_wide(&data[..end])))
        }
    }

    pub(super) fn steam_roots() -> Vec<PathBuf> {
        // Predefined HKEYs are sign-extended 32-bit constants, including on Win64.
        let user = 0x80000001u32 as i32 as isize as Hkey;
        let machine = 0x80000002u32 as i32 as isize as Hkey;
        let mut roots = Vec::new();
        if let Some(path) = read_path(user, "SteamPath", 0) {
            roots.push(path);
        }
        for view in [0x0200, 0x0100] {
            if let Some(path) = read_path(machine, "InstallPath", view) {
                roots.push(path);
            }
        }
        roots
    }
}

#[cfg(test)]
mod tests;
