// Builds the embedded JS bundle (js/dist/bundle.js) that src/hid.rs runs in
// QuickJS. It is generated from @openmouse/protocol and js/native-hid in the
// repo root, so it needs the root `npm install` to have been run.

use std::path::Path;
use std::process::Command;

/// Release-channel metadata CI injects for nightly builds. Each is forwarded to
/// rustc only when set and non-empty, so `option_env!` in the app is `None` on
/// local and stable builds, and a change to any of them rebuilds the crate.
const CHANNEL_ENV_VARS: [&str; 4] = ["OPENMOUSE_CHANNEL", "OPENMOUSE_BUILD", "OPENMOUSE_COMMIT", "OPENMOUSE_PREV_COMMIT"];

fn main() {
    for name in CHANNEL_ENV_VARS {
        println!("cargo:rerun-if-env-changed={name}");
        if let Ok(value) = std::env::var(name) {
            let value = value.trim();
            if !value.is_empty() {
                println!("cargo:rustc-env={name}={value}");
            }
        }
    }

    // Windows default stack is 1 MiB. Unoptimized debug builds of the device
    // page (nested flex rows) need 16 MiB; optimized release builds need far
    // less, so cap release at 4 MiB to keep per-thread stack reserves lean.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let stack = if std::env::var("PROFILE").as_deref() == Ok("debug") {
            16 * 1024 * 1024
        } else {
            4 * 1024 * 1024
        };
        println!("cargo:rustc-link-arg-bins=/STACK:{stack}");
    }
    // Watch JS sources (never `js/dist`, which this script itself writes —
    // watching the whole `js` directory caused `build.rs` and `openmouse-gpui`
    // to rebuild on every `cargo build` / `cargo test`).
    emit_js_rerun_hints(Path::new("js"));
    println!("cargo:rerun-if-changed=js/dist/bundle.js");
    println!("cargo:rerun-if-changed=js/dist/changelog.json");
    emit_git_rerun_hints();
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=../node_modules/@openmouse/protocol/dist");
    println!("cargo:rerun-if-changed=../node_modules/@openmouse/keyboard-protocol/dist");

    if !Path::new("../node_modules/esbuild").exists() {
        panic!("gpui: run `npm install` in the repo root first (esbuild builds the embedded protocol bundle)");
    }
    let status = Command::new("node")
        .arg("js/build.mjs")
        .status()
        .expect("gpui: could not run `node js/build.mjs` (is Node installed?)");
    assert!(status.success(), "gpui: js/build.mjs failed");

    // openmouse-gpui.exe shipped with no icon/version resource at all until
    // now; reuses the same source art as the Tauri build's bundler.
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        let product_name = if std::env::var("OPENMOUSE_CHANNEL").as_deref() == Ok("nightly") {
            "OpenMouse Desktop Nightly"
        } else {
            "OpenMouse Desktop"
        };
        res.set("ProductName", product_name);
        res.set("FileDescription", product_name);
        res.set("CompanyName", "OpenMouse Project");
        if let Err(error) = res.compile() {
            println!("cargo:warning=could not embed the app icon: {error}");
        }
    }
}

/// Emits `cargo:rerun-if-changed` for every JS/TS source file under `dir`,
/// skipping `dist/` so writing `js/dist/{bundle.js,changelog.json}` never
/// triggers a spurious rebuild on the next `cargo` invocation.
fn emit_js_rerun_hints(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some("dist") {
            continue;
        }
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            emit_js_rerun_hints(&path);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

/// Watches Git HEAD, its active branch ref, packed-refs, and tags so Rust-only
/// commits still trigger `js/build.mjs` to refresh `changelog.json`.
fn emit_git_rerun_hints() {
    let dot_git = Path::new("../.git");
    let git_dir = if dot_git.is_file() {
        // Linked worktree: `.git` contains `gitdir: <path>`
        let Ok(content) = std::fs::read_to_string(dot_git) else { return };
        let Some(rest) = content.trim().strip_prefix("gitdir:") else { return };
        let p = Path::new(rest.trim());
        if p.is_absolute() { p.to_path_buf() } else { Path::new("..").join(p) }
    } else if dot_git.is_dir() {
        dot_git.to_path_buf()
    } else {
        return;
    };

    let head = git_dir.join("HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
        if let Ok(text) = std::fs::read_to_string(&head) {
            if let Some(ref_path) = text.trim().strip_prefix("ref:") {
                let ref_rel = ref_path.trim();
                let target = git_dir.join(ref_rel);
                if target.exists() {
                    println!("cargo:rerun-if-changed={}", target.display());
                } else if let Ok(common) = std::fs::read_to_string(git_dir.join("commondir")) {
                    let common_dir = git_dir.join(common.trim());
                    let common_target = common_dir.join(ref_rel);
                    if common_target.exists() {
                        println!("cargo:rerun-if-changed={}", common_target.display());
                    }
                }
            }
        }
    }
    let common_dir = std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|c| git_dir.join(c.trim()))
        .unwrap_or(git_dir);
    for extra in ["packed-refs", "refs/tags"] {
        let path = common_dir.join(extra);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}
