use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "openmouse-install-fixture-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn file(&self, relative: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn app(&self, relative: &str) -> PathBuf {
        self.file(&format!("{relative}/Contents/Info.plist"), "plist fixture");
        self.file(
            &format!("{relative}/Contents/MacOS/Game"),
            "executable fixture",
        );
        self.path(relative)
    }

    fn steam(&self, library: &str, id: u32, directory: &str) {
        self.file(&format!("{library}/steamapps/appmanifest_{id}.acf"), format!(
            "\"AppState\" {{ \"AppId\" \"{id}\" \"InstallDir\" \"{directory}\" \"StateFlags\" \"4\" }}"
        ));
        std::fs::create_dir_all(self.path(&format!("{library}/steamapps/common/{directory}")))
            .unwrap();
    }

    fn epic(
        &self,
        name: &str,
        id: &str,
        path: &Path,
        executable: &str,
        incomplete: bool,
    ) -> PathBuf {
        self.file(
            &format!("epic/{name}.item"),
            serde_json::to_vec(&serde_json::json!({
                "AppName": id, "InstallLocation": path, "LaunchExecutable": executable,
                "bIsIncompleteInstall": incomplete
            }))
            .unwrap(),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn game(steam: Option<u32>, epic: Option<&str>, riot: Option<&str>) -> Game {
    Game {
        id: "fixture".into(),
        name: "Unrelated Display Name".into(),
        artwork: None,
        steam_app_id: steam,
        epic_id: epic.map(str::to_owned),
        riot_id: riot.map(str::to_owned),
        executables: Vec::new(),
        installed: false,
        running: false,
        custom: false,
        discovered: false,
        install_dir: None,
    }
}

fn quoted_path(path: &Path) -> String {
    path.to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[test]
fn icon_file_keeps_commas_in_paths_and_strips_only_resource_indexes() {
    let cases = [
        (r"C:\Games\Apex, Legends\r5apex.exe,0", r"C:\Games\Apex, Legends\r5apex.exe"),
        (r#" "C:\Games\Apex, Legends\r5apex.exe",0 "#, r"C:\Games\Apex, Legends\r5apex.exe"),
        (r"C:\Games\Apex, Legends\r5apex.exe", r"C:\Games\Apex, Legends\r5apex.exe"),
        (r"C:\Games\game.exe, 12", r"C:\Games\game.exe"),
    ];
    for (value, expected) in cases {
        assert_eq!(icon_file(value).to_string_lossy(), expected, "{value}");
    }
}

#[test]
fn installed_programs_need_executable_evidence() {
    let dir = std::env::temp_dir().join(format!("openmouse-uninstall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("r5apex.exe");
    let dx12 = dir.join("r5apex_dx12.exe");
    let helper = dir.join("EADesktop.exe");
    let icon = dir.join("apex.ico");
    for path in [&exe, &dx12, &helper, &icon] {
        std::fs::write(path, b"fake").unwrap();
    }
    let mut games = vec![game(None, None, None)];
    games[0].name = "Apex Legends".into();
    games[0].executables = vec!["r5apex.exe".into()];

    assert_eq!(installed_program(&games, Some(&exe), None), Some("fixture"));
    assert_eq!(installed_program(&games, Some(&dx12), None), Some("fixture"));
    // An icon resource on its own is not evidence, and neither is nothing.
    assert_eq!(installed_program(&games, Some(&icon), None), None);
    assert_eq!(installed_program(&games, None, None), None);
    // A helper executable and a different display name do not hide a catalog
    // executable that is present in InstallLocation.
    assert_eq!(installed_program(&games, Some(&helper), Some(&dir)), Some("fixture"));
    assert_eq!(installed_program(&games, None, Some(&dir)), Some("fixture"));
    // Stale entry: no catalog executable anywhere.
    games[0].executables = vec!["missing.exe".into()];
    assert_eq!(installed_program(&games, Some(&helper), Some(&dir)), None);

    // Paths containing commas must reach the check intact.
    games[0].executables = vec!["r5apex.exe".into()];
    let comma = dir.join("Apex, Legends");
    std::fs::create_dir_all(&comma).unwrap();
    let comma_exe = comma.join("r5apex.exe");
    std::fs::write(&comma_exe, b"fake").unwrap();
    assert_eq!(installed_program(&games, Some(&comma_exe), None), Some("fixture"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn steam_scans_modern_and_legacy_extra_libraries_and_deduplicates_roots() {
    let f = Fixture::new();
    f.steam("Steam", 10, "Main Game");
    f.steam("Extra", 20, "Extra Game");
    f.steam("Legacy", 30, "Legacy Game");
    f.file("Steam/steamapps/libraryfolders.vdf", format!(
        "// heading\n\"LiBrArYfOlDeRs\" {{\n\"0\" {{ \"PaTh\" \"{}\" }}\n\"1\" {{ \"path\" \"{}\" \"apps\" {{ \"20\" \"1\" }} }}\n\"2\" {{ \"path\" \"{}\" }}\n}}",
        quoted_path(&f.path("Steam")), quoted_path(&f.path("Extra")), quoted_path(&f.path("Extra"))
    ));
    f.file(
        "Steam/config/libraryfolders.vdf",
        format!(
            "/* legacy */ libraryfolders {{ 1 \"{}\" TimeNextStatsReport \"1234\" }}",
            quoted_path(&f.path("Legacy"))
        ),
    );
    let roots = vec![f.path("Steam"), f.path("Steam/.")];
    assert_eq!(steam_libraries(&roots).len(), 3);
    let mut games = [
        game(Some(10), None, None),
        game(Some(20), None, None),
        game(Some(30), None, None),
    ];
    mark_with_roots(
        &mut games,
        &Roots {
            steam: roots,
            ..Roots::default()
        },
    );
    assert!(games.iter().all(|game| game.installed));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_steam_roots_include_native_flatpak_snap_and_symlinked_defaults() {
    let f = Fixture::new();
    let roots = linux_steam_roots(&f.path("home"), None);
    assert_eq!(
        roots,
        vec![
            f.path("home/.local/share/Steam"),
            f.path("home/.steam/steam"),
            f.path("home/.steam/root"),
            f.path("home/.var/app/com.valvesoftware.Steam/.local/share/Steam"),
            f.path("home/snap/steam/common/.local/share/Steam"),
        ]
    );

    f.steam("home/.local/share/Steam", 40, "Native");
    std::fs::create_dir_all(f.path("home/.steam")).unwrap();
    std::os::unix::fs::symlink(
        f.path("home/.local/share/Steam"),
        f.path("home/.steam/steam"),
    )
    .unwrap();
    f.steam("home/.var/app/com.valvesoftware.Steam/.local/share/Steam", 50, "Flatpak");
    f.steam("home/snap/steam/common/.local/share/Steam", 60, "Snap");

    let libraries = steam_libraries(&roots);
    assert_eq!(libraries.len(), 3);
    let mut games = [
        game(Some(40), None, None),
        game(Some(50), None, None),
        game(Some(60), None, None),
    ];
    mark_with_roots(&mut games, &Roots { steam: roots, ..Roots::default() });
    assert!(games.iter().all(|game| game.installed));
}

#[test]
fn vdf_decodes_windows_paths_quotes_unicode_and_comments_without_mangling_paths() {
    let text = r#"// preamble
        "LIBRARYFOLDERS" {
            "1" { "PATH" "D:\\SteamLibrary" }
            "2" "E:\\Games\\Steam"
            "3" { "path" "C:\tools\Steam" } // literal single slash is preserved
            "4" { "path" "/Volumes/遊戲/Steam \"Library\"" }
            TimeNextStatsReport "999"
        }
    "#;
    let mut paths = library_paths(text);
    paths.sort();
    let mut expected = [
        r"D:\SteamLibrary",
        r"E:\Games\Steam",
        r"C:\tools\Steam",
        "/Volumes/遊戲/Steam \"Library\"",
    ]
    .map(PathBuf::from)
    .to_vec();
    expected.sort();
    assert_eq!(paths, expected);
}

#[test]
fn malformed_vdf_is_rejected_not_partially_scanned() {
    for text in [
        r#""libraryfolders" { "1" { "path" "x" }"#,
        r#""libraryfolders" { "1" "x }"#,
        r#""libraryfolders" { "1" "x" }}"#,
        r#""libraryfolders" { "1" "x" "1" "y" }"#,
        r#""libraryfolders" { /* unterminated"#,
        r#""libraryfolders" { "1" }"#,
    ] {
        assert!(vdf::parse(text).is_none(), "accepted {text}");
        assert!(library_paths(text).is_empty());
    }
}

#[test]
fn steam_rejects_stale_incomplete_malformed_mismatched_and_traversing_manifests() {
    let f = Fixture::new();
    f.steam("Steam", 10, "Valid");
    f.steam("Steam", 20, "Removed");
    std::fs::remove_dir(f.path("Steam/steamapps/common/Removed")).unwrap();
    f.file(
        "Steam/steamapps/appmanifest_30.acf",
        r#""AppState" { "appid" "30" "installdir" "Valid" "StateFlags" "1024" }"#,
    );
    f.file(
        "Steam/steamapps/appmanifest_40.acf",
        r#""AppState" { "appid" "40" "installdir" "Valid""#,
    );
    f.file(
        "Steam/steamapps/appmanifest_50.acf",
        r#""AppState" { "appid" "10" "installdir" "Valid" }"#,
    );
    f.file(
        "Steam/steamapps/appmanifest_60.acf",
        r#""AppState" { "appid" "60" "installdir" "../.." }"#,
    );
    f.file(
        "Steam/steamapps/appmanifest_70.acf",
        r#""AppState" { "appid" "70" "installdir" "Valid" "StateFlags" "invalid" }"#,
    );
    let mut found = HashMap::new();
    scan_steam(&[f.path("Steam")], &mut found);
    assert_eq!(found.keys().copied().collect::<HashSet<_>>(), HashSet::from([10]));
    std::fs::remove_dir(f.path("Steam/steamapps/common/Valid")).unwrap();
    let mut games = [game(Some(10), None, None)];
    games[0].installed = true;
    mark_with_roots(
        &mut games,
        &Roots {
            steam: vec![f.path("Steam")],
            ..Roots::default()
        },
    );
    assert!(!games[0].installed);
}

#[test]
fn epic_matches_appname_and_rejects_incomplete_stale_and_missing_payloads() {
    let f = Fixture::new();
    let location = f
        .file("Games/ArbitraryFolder/Binaries/Game.exe", "fixture")
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    f.epic("valid", "Fortnite", &location, "Binaries/Game.exe", false);
    f.epic(
        "incomplete",
        "Pending",
        &location,
        "Binaries/Game.exe",
        true,
    );
    f.epic("removed", "Gone", &f.path("Removed"), "Game.exe", false);
    f.epic("missing-exe", "Empty", &location, "missing.exe", false);
    f.epic(
        "traversal",
        "Traversal",
        &location,
        "../ArbitraryFolder/Binaries/Game.exe",
        false,
    );
    f.file("epic/broken.item", "{broken");
    f.file(
        "epic/missing-field.item",
        r#"{"AppName":"Missing","InstallLocation":"/"}"#,
    );
    let mut games = [
        game(None, Some("Fortnite"), None),
        game(None, Some("fort"), None),
        game(None, Some("Pending"), None),
    ];
    let roots = Roots {
        epic: vec![f.path("epic"), f.path("epic/.")],
        ..Roots::default()
    };
    mark_with_roots(&mut games, &roots);
    assert!(games[0].installed);
    assert!(!games[1].installed);
    assert!(!games[2].installed);
    let mut found = HashMap::new();
    scan_epic(&roots.epic, None, &mut found);
    assert_eq!(
        found.keys().cloned().collect::<HashSet<_>>(),
        HashSet::from(["fortnite".to_owned()])
    );
    assert_eq!(found["fortnite"].app_name, "Fortnite");
    std::fs::remove_file(f.path("Games/ArbitraryFolder/Binaries/Game.exe")).unwrap();
    mark_with_roots(&mut games, &roots);
    assert!(!games[0].installed);
}

#[test]
fn epic_supports_mac_app_payload_and_detects_uninstallation() {
    let f = Fixture::new();
    f.app("Games/MacTitle/Game.app");
    f.epic(
        "mac",
        "NativeMacTitle",
        &f.path("Games/MacTitle"),
        "Game.app",
        false,
    );
    let roots = Roots {
        epic: vec![f.path("epic")],
        ..Roots::default()
    };
    let mut games = [game(None, Some("NativeMacTitle"), None)];
    mark_with_roots(&mut games, &roots);
    assert!(games[0].installed);
    std::fs::remove_dir_all(f.path("Games/MacTitle/Game.app/Contents/MacOS")).unwrap();
    mark_with_roots(&mut games, &roots);
    assert!(!games[0].installed);
}

#[test]
fn riot_associated_installs_use_payload_identity_even_in_custom_folders() {
    let f = Fixture::new();
    f.file("Custom/Unrelated/LeagueClient.exe", "fixture");
    f.file(
        "Custom/Other/live/ShooterGame/Binaries/Win64/VALORANT-Win64-Shipping.exe",
        "fixture",
    );
    std::fs::create_dir_all(f.path("Custom/League of Legends backup")).unwrap();
    f.file(
        "riot/RiotClientInstalls.json",
        serde_json::to_vec(&serde_json::json!({
            "associated_client": {
                f.path("Custom/Unrelated").to_str().unwrap(): "unused-client.exe",
                f.path("Custom/Other/live").to_str().unwrap(): "unused-client.exe",
                f.path("Custom/League of Legends backup").to_str().unwrap(): "unused-client.exe"
            }
        }))
        .unwrap(),
    );
    let roots = Roots {
        riot: vec![f.path("riot"), f.path("riot/.")],
        ..Roots::default()
    };
    let mut games = [
        game(None, None, Some("league_of_legends")),
        game(None, None, Some("valorant")),
        game(None, None, Some("league")),
    ];
    mark_with_roots(&mut games, &roots);
    assert!(games[0].installed && games[1].installed);
    assert!(!games[2].installed);
    std::fs::remove_file(f.path("Custom/Unrelated/LeagueClient.exe")).unwrap();
    std::fs::remove_dir_all(f.path("Custom/Other/live/ShooterGame")).unwrap();
    mark_with_roots(&mut games, &roots);
    assert!(games.iter().all(|game| !game.installed));
}

#[test]
fn riot_product_metadata_is_exact_and_uninstalled_metadata_does_not_count() {
    let f = Fixture::new();
    f.file("Custom/Live/LeagueClient.exe", "fixture");
    let settings = f.file(
        "riot/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml",
        format!(
            "product_install_full_path: {}\nproduct_install_root: unused\n",
            serde_json::to_string(&f.path("Custom/Live")).unwrap()
        ),
    );
    f.file(
        "riot/Metadata/valorant.live/valorant.live.product_settings.yaml",
        format!(
            "product_install_full_path: {}\n",
            serde_json::to_string(&f.path("Custom/Live")).unwrap()
        ),
    );
    let roots = Roots {
        riot: vec![f.path("riot")],
        ..Roots::default()
    };
    let mut games = [
        game(None, None, Some("league_of_legends")),
        game(None, None, Some("valorant")),
    ];
    mark_with_roots(&mut games, &roots);
    assert!(games[0].installed);
    assert!(!games[1].installed);
    std::fs::write(settings, "product_install_root: unused\n").unwrap();
    mark_with_roots(&mut games, &roots);
    assert!(!games[0].installed);
}

#[test]
fn riot_mac_manifest_and_installed_bundle_fallback_clear_after_uninstall() {
    let f = Fixture::new();
    let bundle = f.path("Applications/League of Legends.app");
    f.app("Applications/League of Legends.app/Contents/LoL/LeagueClient.app");
    f.file("riot/RiotClientInstalls.json", serde_json::to_vec(&serde_json::json!({
        "associated_client": { bundle.join("Contents/LoL").to_str().unwrap(): "Riot Client.app" }
    })).unwrap());
    let mut games = [game(None, None, Some("league_of_legends"))];
    let roots = Roots {
        riot: vec![f.path("riot")],
        ..Roots::default()
    };
    mark_with_roots(&mut games, &roots);
    assert!(games[0].installed);
    let fallback = Roots {
        league_bundles: vec![bundle.clone()],
        ..Roots::default()
    };
    mark_with_roots(&mut games, &fallback);
    assert!(games[0].installed);
    std::fs::remove_dir_all(bundle).unwrap();
    mark_with_roots(&mut games, &roots);
    assert!(!games[0].installed);
    mark_with_roots(&mut games, &fallback);
    assert!(!games[0].installed);
}

#[test]
fn riot_path_scalar_accepts_launcher_formats_and_rejects_malformed_fields() {
    for (text, expected) in [
        (
            "product_install_full_path: \"D:/Riot Games/live\" # comment",
            "D:/Riot Games/live",
        ),
        (
            "product_install_full_path: 'D:/Player''s Games/live'",
            "D:/Player's Games/live",
        ),
        (
            "product_install_full_path: D:/Riot Games/live # comment",
            "D:/Riot Games/live",
        ),
        (
            r#"product_install_full_path: "D:\\Riot Games\\live""#,
            r"D:\Riot Games\live",
        ),
    ] {
        assert_eq!(product_install_path(text), Some(PathBuf::from(expected)));
    }
    for text in [
        "product_install_root: D:/Riot Games",
        "product_install_full_path: \"unterminated",
        "product_install_full_path: 'unterminated",
        "product_install_full_path: []",
        "product_install_full_path: \"x\" garbage",
        " product_install_full_path: x",
        "product_install_full_path: x\nproduct_install_full_path: y",
        "product_install_full_path: ",
    ] {
        assert!(product_install_path(text).is_none(), "accepted {text}");
    }
}

#[test]
fn missing_launchers_and_malformed_manifests_clear_installed_only() {
    let f = Fixture::new();
    f.file("riot/RiotClientInstalls.json", "malformed");
    f.file("epic/broken.item", "malformed");
    f.file("Steam/steamapps/libraryfolders.vdf", "malformed");
    let mut games = [game(Some(10), Some("Fortnite"), Some("league_of_legends"))];
    games[0].installed = true;
    games[0].running = true;
    games[0].artwork = Some("https://example.com/art.jpg".into());
    mark_with_roots(
        &mut games,
        &Roots {
            steam: vec![f.path("Steam"), f.path("MissingSteam")],
            epic: vec![f.path("epic")],
            riot: vec![f.path("riot")],
            league_bundles: vec![f.path("Absent.app")],
            ..Roots::default()
        },
    );
    assert!(!games[0].installed);
    assert!(games[0].running);
    assert_eq!(
        games[0].art_url().as_deref(),
        Some("https://example.com/art.jpg")
    );
}

#[test]
fn discovers_non_catalog_steam_and_epic_games_without_duplicating_catalog() {
    let f = Fixture::new();
    // Catalog Steam game (CS2) + discovered Steam game (Hades)
    f.file(
        "Steam/steamapps/appmanifest_730.acf",
        r#""AppState" { "appid" "730" "name" "Counter-Strike 2" "installdir" "CS2" "StateFlags" "4" }"#,
    );
    std::fs::create_dir_all(f.path("Steam/steamapps/common/CS2")).unwrap();
    f.file(
        "Steam/steamapps/appmanifest_1145360.acf",
        r#""AppState" { "appid" "1145360" "name" "Hades" "installdir" "Hades" "StateFlags" "4" }"#,
    );
    std::fs::create_dir_all(f.path("Steam/steamapps/common/Hades")).unwrap();

    // Catalog Epic game (Fortnite) + discovered Epic game (Rocket League) + macOS .app Epic game
    let fortnite_dir = f
        .file("Epic/Fortnite/FortniteClient-Win64-Shipping.exe", "bin")
        .parent()
        .unwrap()
        .to_path_buf();
    f.file(
        "epic/fortnite.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "Fortnite",
            "DisplayName": "Fortnite",
            "InstallLocation": fortnite_dir,
            "LaunchExecutable": "FortniteClient-Win64-Shipping.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    let rl_dir = f
        .file("Epic/RocketLeague/Binaries/Win64/RocketLeague.exe", "bin")
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    f.file(
        "epic/rocketleague.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "Sugar",
            "DisplayName": "Rocket League",
            "InstallLocation": rl_dir,
            "LaunchExecutable": "Binaries/Win64/RocketLeague.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    f.app("Epic/MacGame/Celeste.app");
    f.file(
        "epic/celeste.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "CelesteApp",
            "DisplayName": "Celeste",
            "InstallLocation": f.path("Epic/MacGame"),
            "LaunchExecutable": "Celeste.app",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );

    let mut catalog = [game(Some(730), None, None), game(None, Some("Fortnite"), None)];
    let roots = Roots {
        steam: vec![f.path("Steam")],
        epic: vec![f.path("epic")],
        ..Roots::default()
    };
    let discovered = scan_with_roots(&mut catalog, &roots).discovered;

    assert!(catalog[0].installed);
    assert!(catalog[1].installed);
    let ids: Vec<&str> = discovered.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["epic-celesteapp", "steam-1145360", "epic-sugar"]);

    let hades = discovered.iter().find(|g| g.id == "steam-1145360").unwrap();
    assert_eq!(hades.name, "Hades");
    assert!(hades.discovered && hades.installed);
    assert_eq!(hades.steam_app_id, Some(1145360));
    assert!(hades.install_dir.as_ref().is_some_and(|p| p.ends_with("Hades")));
    assert!(hades.art_url().is_some());

    let rl = discovered.iter().find(|g| g.id == "epic-sugar").unwrap();
    assert_eq!(rl.name, "Rocket League");
    assert_eq!(rl.epic_id.as_deref(), Some("Sugar"));
    assert_eq!(rl.executables, vec!["RocketLeague.exe"]);

    let celeste = discovered.iter().find(|g| g.id == "epic-celesteapp").unwrap();
    assert_eq!(celeste.executables, vec!["Game"]);
}

#[test]
fn filters_out_steam_tools_and_epic_engines_and_dlcs() {
    let f = Fixture::new();
    for (id, name, dir) in [
        (228980, "Steamworks Common Redistributables", "Steamworks Shared"),
        (1493710, "Proton Experimental", "Proton - Experimental"),
        (2805730, "Proton 9.0", "Proton 9.0"),
        (1628350, "Steam Linux Runtime 3.0 (sniper)", "SteamLinuxRuntime_sniper"),
        (999001, "Proton 11.0", "Proton 11.0"),
        (999002, "Valheim Dedicated Server", "Valheim dedicated server"),
        (999003, "Proton Bus Simulator", "ProtonBus"),
    ] {
        f.file(
            &format!("Steam/steamapps/appmanifest_{id}.acf"),
            format!(r#""AppState" {{ "appid" "{id}" "name" "{name}" "installdir" "{dir}" "StateFlags" "4" }}"#),
        );
        std::fs::create_dir_all(f.path(&format!("Steam/steamapps/common/{dir}"))).unwrap();
    }

    let ue_dir = f.file("Epic/UE_5.4/Engine/UnrealEditor.exe", "bin")
        .parent().unwrap().parent().unwrap().to_path_buf();
    f.file(
        "epic/ue.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "UE_5.4",
            "DisplayName": "Unreal Engine 5.4",
            "InstallLocation": ue_dir,
            "LaunchExecutable": "Engine/UnrealEditor.exe",
            "AppCategories": ["public", "engines"]
        }))
        .unwrap(),
    );
    let dlc_dir = f.file("Epic/GameDLC/pack.exe", "bin").parent().unwrap().to_path_buf();
    f.file(
        "epic/dlc.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "BaseGameDLC1",
            "MainGameAppName": "BaseGame",
            "DisplayName": "Base Game Soundtrack",
            "InstallLocation": dlc_dir,
            "LaunchExecutable": "pack.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );

    let mut catalog = [];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            steam: vec![f.path("Steam")],
            epic: vec![f.path("epic")],
            ..Roots::default()
        },
    )
    .discovered;
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id, "steam-999003");
    assert_eq!(discovered[0].name, "Proton Bus Simulator");
}

#[test]
fn discovers_heroic_and_legendary_epic_games_with_metadata_artwork() {
    let f = Fixture::new();
    let aw2_dir = f
        .file("Games/AlanWake2/AlanWake2.exe", "bin")
        .parent()
        .unwrap()
        .to_path_buf();
    let fn_dir = f
        .file("Games/Fortnite/FortniteClient-Win64-Shipping.exe", "bin")
        .parent()
        .unwrap()
        .to_path_buf();
    let dlc_dir = f
        .file("Games/AlanWake2DLC/dlc.exe", "bin")
        .parent()
        .unwrap()
        .to_path_buf();

    let installed_json = f.file(
        "heroic/legendary/installed.json",
        serde_json::to_vec(&serde_json::json!({
            "Fortnite": {
                "app_name": "Fortnite",
                "title": "Fortnite",
                "install_path": fn_dir,
                "executable": "FortniteClient-Win64-Shipping.exe",
                "is_dlc": false
            },
            "dc9d2e595d0e4650b35d659f90d41059": {
                "app_name": "dc9d2e595d0e4650b35d659f90d41059",
                "title": "Alan Wake 2",
                "install_path": aw2_dir,
                "executable": "AlanWake2.exe",
                "is_dlc": false
            },
            "aw2_dlc": {
                "app_name": "aw2_dlc",
                "title": "Night Springs DLC",
                "install_path": dlc_dir,
                "executable": "dlc.exe",
                "is_dlc": true
            }
        }))
        .unwrap(),
    );
    f.file(
        "heroic/legendary/metadata/dc9d2e595d0e4650b35d659f90d41059.json",
        serde_json::to_vec(&serde_json::json!({
            "metadata": {
                "keyImages": [
                    { "type": "DieselGameBox", "url": "https://cdn1.epicgames.com/wide.jpg" },
                    { "type": "DieselGameBoxTall", "url": "https://cdn1.epicgames.com/tall.jpg" }
                ]
            }
        }))
        .unwrap(),
    );

    let mut catalog = [game(None, Some("Fortnite"), None)];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            legendary_installed: vec![installed_json],
            ..Roots::default()
        },
    )
    .discovered;
    assert!(catalog[0].installed);
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id, "epic-dc9d2e595d0e4650b35d659f90d41059");
    assert_eq!(discovered[0].name, "Alan Wake 2");
    assert_eq!(discovered[0].executables, vec!["AlanWake2.exe"]);
    assert_eq!(
        discovered[0].artwork.as_deref(),
        Some("https://cdn1.epicgames.com/tall.jpg")
    );
}

#[test]
fn discovers_epic_games_inside_wine_prefixes() {
    let f = Fixture::new();
    f.file("wine/drive_c/Program Files/Epic Games/HadesII/Ship/Hades2.exe", "bin");
    f.file(
        "wine/drive_c/ProgramData/Epic/EpicGamesLauncher/Data/Manifests/hades2.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "HadesII",
            "DisplayName": "Hades II",
            "InstallLocation": r"C:\Program Files\Epic Games\HadesII",
            "LaunchExecutable": r"Ship\Hades2.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );

    let mut catalog = [];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            wine_prefixes: vec![f.path("wine")],
            ..Roots::default()
        },
    )
    .discovered;
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id, "epic-hadesii");
    assert_eq!(discovered[0].name, "Hades II");
    assert_eq!(discovered[0].executables, vec!["Hades2.exe"]);
    assert!(discovered[0]
        .install_dir
        .as_ref()
        .is_some_and(|p| p.ends_with("drive_c/Program Files/Epic Games/HadesII")));
}

#[test]
fn epic_case_insensitive_lookup_matches_catalog_without_suppressing_or_duplicating() {
    let f = Fixture::new();
    let dir = f
        .file("Epic/Fortnite/FortniteClient-Win64-Shipping.exe", "bin")
        .parent()
        .unwrap()
        .to_path_buf();
    f.file(
        "epic/fortnite.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "fortnite",
            "DisplayName": "Fortnite",
            "InstallLocation": dir,
            "LaunchExecutable": "FortniteClient-Win64-Shipping.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    let mut catalog = [game(None, Some("Fortnite"), None)];
    let result = scan_with_roots(
        &mut catalog,
        &Roots {
            epic: vec![f.path("epic")],
            ..Roots::default()
        },
    );
    assert!(catalog[0].installed);
    assert!(catalog[0].install_dir.is_some());
    assert!(result.discovered.is_empty());
}

#[test]
fn distinct_epic_app_names_produce_distinct_deterministic_ids() {
    let f = Fixture::new();
    let dir_a = f.file("Epic/A/a.exe", "bin").parent().unwrap().to_path_buf();
    let dir_b = f.file("Epic/B/b.exe", "bin").parent().unwrap().to_path_buf();
    f.file(
        "epic/a.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "Foo-Bar",
            "DisplayName": "Foo Dash Bar",
            "InstallLocation": dir_a,
            "LaunchExecutable": "a.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    f.file(
        "epic/b.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "Foo.Bar",
            "DisplayName": "Foo Dot Bar",
            "InstallLocation": dir_b,
            "LaunchExecutable": "b.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    assert_ne!(epic_game_id("Foo-Bar"), epic_game_id("Foo.Bar"));
    assert_ne!(epic_game_id("Foo-Bar"), epic_game_id("Foo--Bar"));
    assert_eq!(epic_game_id("Foo-Bar"), epic_game_id("foo-bar"));

    let mut catalog = [];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            epic: vec![f.path("epic")],
            ..Roots::default()
        },
    )
    .discovered;
    assert_eq!(discovered.len(), 2);
    assert_ne!(discovered[0].id, discovered[1].id);
}

#[test]
fn wine_resolve_install_location_accepts_mapped_drive_root_and_rejects_traversal() {
    let f = Fixture::new();
    let prefix = f.path("wine");
    assert_eq!(
        resolve_install_location(r"C:\", Some(&prefix)),
        Some(prefix.join("drive_c"))
    );
    assert_eq!(
        resolve_install_location(r"C:\Games", Some(&prefix)),
        Some(prefix.join("drive_c").join("Games"))
    );
    assert_eq!(resolve_install_location(r"D:\..\Escape", Some(&prefix)), None);
    assert_eq!(resolve_install_location(r"D:\Games\..\Escape", Some(&prefix)), None);
}

#[cfg(unix)]
#[test]
fn wine_scan_discovers_game_at_mapped_drive_root() {
    let f = Fixture::new();
    f.file("wine/dosdevices/d:/Game.exe", "bin");
    f.file(
        "wine/drive_c/ProgramData/Epic/EpicGamesLauncher/Data/Manifests/rootgame.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "RootGame",
            "DisplayName": "Root Game",
            "InstallLocation": r"D:\",
            "LaunchExecutable": "Game.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    let prefix = f.path("wine");
    assert_eq!(
        resolve_install_location(r"D:\", Some(&prefix)),
        Some(prefix.join("dosdevices/d:"))
    );
    assert_eq!(
        resolve_install_location(r"D:\Games", Some(&prefix)),
        Some(prefix.join("dosdevices/d:/Games"))
    );
    let mut catalog = [];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            wine_prefixes: vec![prefix],
            ..Roots::default()
        },
    )
    .discovered;
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id, "epic-rootgame");
    assert_eq!(discovered[0].executables, vec!["Game.exe"]);
}

#[test]
fn legendary_backfills_artwork_without_overwriting_wine_install_or_existing_art() {
    let f = Fixture::new();
    f.file("wine/drive_c/Games/HadesII/Ship/Hades2.exe", "bin");
    f.file(
        "wine/drive_c/ProgramData/Epic/EpicGamesLauncher/Data/Manifests/hades2.item",
        serde_json::to_vec(&serde_json::json!({
            "AppName": "HadesII",
            "DisplayName": "Hades II",
            "InstallLocation": r"C:\Games\HadesII",
            "LaunchExecutable": r"Ship\Hades2.exe",
            "AppCategories": ["public", "games"]
        }))
        .unwrap(),
    );
    let leg_dir = f.file("legendary/HadesII/Other.exe", "bin").parent().unwrap().to_path_buf();
    let installed_json = f.file(
        "heroic/legendary/installed.json",
        serde_json::to_vec(&serde_json::json!({
            "hadesii": {
                "app_name": "hadesii",
                "title": "Hades II Legendary",
                "install_path": leg_dir,
                "executable": "Other.exe",
                "is_dlc": false
            }
        }))
        .unwrap(),
    );
    f.file(
        "heroic/legendary/metadata/hadesii.json",
        serde_json::to_vec(&serde_json::json!({
            "metadata": {
                "keyImages": [
                    { "type": "DieselGameBoxTall", "url": "https://cdn1.epicgames.com/hades2.jpg" }
                ]
            }
        }))
        .unwrap(),
    );
    let second_installed = f.file(
        "heroic2/legendary/installed.json",
        serde_json::to_vec(&serde_json::json!({
            "hadesii": {
                "app_name": "hadesii",
                "title": "Hades II Second",
                "install_path": leg_dir,
                "executable": "Other.exe",
                "is_dlc": false
            }
        }))
        .unwrap(),
    );
    f.file(
        "heroic2/legendary/metadata/hadesii.json",
        serde_json::to_vec(&serde_json::json!({
            "metadata": {
                "keyImages": [
                    { "type": "DieselGameBoxTall", "url": "https://cdn1.epicgames.com/second.jpg" }
                ]
            }
        }))
        .unwrap(),
    );

    let mut catalog = [];
    let discovered = scan_with_roots(
        &mut catalog,
        &Roots {
            wine_prefixes: vec![f.path("wine")],
            legendary_installed: vec![installed_json, second_installed],
            ..Roots::default()
        },
    )
    .discovered;
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].executables, vec!["Hades2.exe"]);
    assert!(discovered[0]
        .install_dir
        .as_ref()
        .is_some_and(|p| p.ends_with("drive_c/Games/HadesII")));
    assert_eq!(
        discovered[0].artwork.as_deref(),
        Some("https://cdn1.epicgames.com/hades2.jpg")
    );
}

#[test]
fn collect_bottles_prefixes_distinguishes_absent_dir_from_read_error() {
    let f = Fixture::new();
    // Absent directory is not an error.
    let (prefixes, incomplete) = collect_bottles_prefixes(&[f.path("does-not-exist")]);
    assert!(prefixes.is_empty());
    assert!(!incomplete);

    // Passing a regular file where a Bottles directory is expected causes
    // `read_dir` to fail with a non-NotFound error, flagging an incomplete scan.
    let not_a_dir = f.file("bottles-not-a-dir", "x");
    let (_, incomplete) = collect_bottles_prefixes(&[not_a_dir]);
    assert!(incomplete);

    // Incomplete Epic scan reports only observed installs and signals
    // `incomplete_epic_scan = true` so UI reconciliation preserves current
    // cards without reviving games that a complete scan already cleared.
    let mut catalog = [game(None, Some("Fortnite"), None)];
    catalog[0].installed = true;
    catalog[0].install_dir = Some(f.path("prev/Fortnite"));
    let result = scan_with_roots(
        &mut catalog,
        &Roots {
            incomplete_epic_scan: true,
            ..Roots::default()
        },
    );
    assert!(result.incomplete_epic_scan);
    assert!(!catalog[0].installed);
    assert_eq!(catalog[0].install_dir, None);

    // An unreadable Epic manifests root also flags an incomplete scan.
    let bad_epic_root = f.file("epic-not-a-dir", "x");
    let result = scan_with_roots(
        &mut catalog,
        &Roots {
            epic: vec![bad_epic_root],
            ..Roots::default()
        },
    );
    assert!(result.incomplete_epic_scan);
}
