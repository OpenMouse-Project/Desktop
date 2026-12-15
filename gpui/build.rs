// Builds the embedded JS bundle (js/dist/bundle.js) that src/hid.rs runs in
// QuickJS. It is generated from @openmouse/protocol and js/native-hid in the
// repo root, so it needs the root `npm install` to have been run.

use std::path::Path;
use std::process::Command;

fn main() {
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
        res.set("ProductName", "OpenMouse Desktop");
        res.set("FileDescription", "OpenMouse Desktop");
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
            emit_js_rerun_hints(&path);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}
