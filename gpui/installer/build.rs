use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::env;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

fn compress_file(src: &Path, dst: &Path) -> io::Result<u64> {
    let mut reader = BufReader::new(File::open(src)?);
    let writer = BufWriter::new(File::create(dst)?);
    let mut encoder = DeflateEncoder::new(writer, Compression::best());
    let raw_bytes = io::copy(&mut reader, &mut encoder)?;
    encoder.finish()?.flush()?;
    Ok(raw_bytes)
}

fn main() {
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("../assets/icon.ico");
        res.set("ProductName", "OpenMouse Desktop Setup");
        res.set("FileDescription", "OpenMouse Desktop Setup");
        res.set("CompanyName", "OpenMouse Project");
        if let Err(error) = res.compile() {
            println!("cargo:warning=could not embed the app icon: {error}");
        }
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    // Overridable so a developer can point this at a differently-located
    // build without first `cargo build --release`-ing gpui/ into the
    // default spot (CI always uses the default: it builds gpui/ first).
    let app_exe = env::var("OPENMOUSE_GPUI_EXE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("../target/release/openmouse-gpui.exe"));

    let exe_bytes = compress_file(&app_exe, &out_dir.join("openmouse-gpui.exe.deflate")).unwrap_or_else(|error| {
        panic!(
            "could not read/compress the built app at {} ({error}) — run `cargo build --release` \
             in gpui/ first, or set OPENMOUSE_GPUI_EXE to its path",
            app_exe.display()
        )
    });
    println!("cargo:rerun-if-changed={}", app_exe.display());

    // Sibling Windows symbol file so release crash reports include function names
    // and file/line locations instead of `<unknown>`.
    let app_pdb = env::var("OPENMOUSE_GPUI_PDB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| app_exe.with_file_name("openmouse_gpui.pdb"));

    let pdb_bytes = compress_file(&app_pdb, &out_dir.join("openmouse_gpui.pdb.deflate")).unwrap_or_else(|error| {
        panic!(
            "could not read/compress the built app symbols at {} ({error}) — run \
             `cargo build --release` in gpui/ first, or set OPENMOUSE_GPUI_PDB to its path",
            app_pdb.display()
        )
    });
    println!("cargo:rerun-if-changed={}", app_pdb.display());
    println!("cargo:rustc-env=OPENMOUSE_APP_UNCOMPRESSED_BYTES={}", exe_bytes + pdb_bytes);
    let _ = fs::metadata(&app_exe);
}
