//! Adding samples and scribble icons: files the user picks are copied into the
//! GoXLR folders, which the worker watches and lists.

use std::path::{Path, PathBuf};

const MAX_SAMPLE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;
pub const SAMPLE_EXTENSIONS: &[&str] = &["wav", "mp3", "ogg", "flac"];
pub const ICON_EXTENSIONS: &[&str] = &["gif", "jpg", "png"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Samples,
    Icons,
}

impl Kind {
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Samples => SAMPLE_EXTENSIONS,
            Kind::Icons => ICON_EXTENSIONS,
        }
    }

    fn limit(self) -> u64 {
        match self {
            Kind::Samples => MAX_SAMPLE_BYTES,
            Kind::Icons => MAX_ICON_BYTES,
        }
    }
}

/// A bare file name with one of `extensions` (exact, as goxlr-utility lists
/// them), or None for anything that could leave the folder or match others.
pub fn confined_name<'a>(name: &'a str, extensions: &[&str]) -> Option<&'a str> {
    let unsafe_char = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '[' | ']' | '"' | '<' | '>' | '|');
    if name.is_empty() || name.len() > 255 || name.starts_with('.') || name.contains(unsafe_char) {
        return None;
    }
    let extension = Path::new(name).extension()?.to_str()?;
    extensions.contains(&extension).then_some(name)
}

/// Copies `source` into the folder for `kind`, never replacing a file there.
pub fn add(kind: Kind, source: &Path) -> Result<String, String> {
    let paths = super::paths().ok_or("GoXLR is unavailable")?;
    let file_name = source.file_name().and_then(|n| n.to_str()).ok_or("that file has no usable name")?;
    let name = confined_name(file_name, kind.extensions())
        .ok_or_else(|| format!("choose a {} file", kind.extensions().join(", ")))?
        .to_string();
    let size = std::fs::metadata(source).map_err(|e| e.to_string())?.len();
    if size == 0 || size > kind.limit() {
        return Err(format!("the file must be 1 to {} MB", kind.limit() / (1024 * 1024)));
    }
    let directory: PathBuf = match kind {
        Kind::Samples => paths.samples,
        Kind::Icons => paths.icons,
    };
    let target = directory.join(&name);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "a file with that name already exists".to_string(),
        _ => e.to_string(),
    })?;
    let mut input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    if let Err(error) = std::io::copy(&mut input, &mut out) {
        drop(out);
        let _ = std::fs::remove_file(&target);
        return Err(error.to_string());
    }
    Ok(name)
}

/// The icon file a scribble uses, if it is still in the icons folder.
pub fn icon_path(name: &str) -> Option<PathBuf> {
    let name = confined_name(name, ICON_EXTENSIONS)?;
    let path = super::paths()?.icons.join(name);
    path.exists().then_some(path)
}

/// Where a sample from the library lives (samples may sit in sub folders).
pub fn sample_path(name: &str) -> Option<PathBuf> {
    let name = confined_name(name.rsplit(['/', '\\']).next()?, SAMPLE_EXTENSIONS)?;
    crate::daemon::files::find_file_in_path(super::paths()?.samples, name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_stay_inside_their_folder() {
        assert_eq!(confined_name("Intro.wav", SAMPLE_EXTENSIONS), Some("Intro.wav"));
        assert_eq!(confined_name("mic 3.png", ICON_EXTENSIONS), Some("mic 3.png"));
        for name in ["", "../settings.json.wav", "..\\x.wav", "a/b.wav", "C:x.wav", ".hidden.wav", "*.wav", "x.wav.", "x.WAV", "x.exe", "x", "a\0.wav"] {
            assert_eq!(confined_name(name, SAMPLE_EXTENSIONS), None, "{name:?}");
        }
        assert_eq!(confined_name("x.png", SAMPLE_EXTENSIONS), None);
    }
}
