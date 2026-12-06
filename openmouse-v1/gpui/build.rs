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
    println!("cargo:rerun-if-changed=js");
    println!("cargo:rerun-if-changed=js/build.mjs");
    println!("cargo:rerun-if-changed=js/shims");
    println!("cargo:rerun-if-changed=js/lib");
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
