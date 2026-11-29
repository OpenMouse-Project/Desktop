//! The main app's already-built `.exe` and sibling `.pdb`, embedded at build
//! time (see `build.rs`). Shipping the `.pdb` alongside the `.exe` lets
//! Windows crash reports resolve function names and file/line locations.

pub const APP_EXE_NAME: &str = "openmouse-gpui.exe";
pub const APP_EXE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/openmouse-gpui.exe"));

pub const APP_PDB_NAME: &str = "openmouse_gpui.pdb";
pub const APP_PDB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/openmouse_gpui.pdb"));
