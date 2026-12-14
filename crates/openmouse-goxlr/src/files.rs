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
    literal_name(name, extensions).filter(|name| !name.contains(['[', ']']))
}

fn literal_name<'a>(name: &'a str, extensions: &[&str]) -> Option<&'a str> {
    let unsafe_char = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
    if name.is_empty() || name.len() > 255 || name.starts_with('.') || name.contains(unsafe_char) {
        return None;
    }
    let extension = Path::new(name).extension()?.to_str()?;
    extensions.contains(&extension).then_some(name)
}

pub fn add(kind: Kind, source: &Path) -> Result<String, String> {
    let paths = super::paths().ok_or("GoXLR is unavailable")?;
    add_to(match kind {
        Kind::Samples => paths.samples,
        Kind::Icons => paths.icons,
    }, kind, source)
}

fn add_to(directory: PathBuf, kind: Kind, source: &Path) -> Result<String, String> {
    let file_name = source.file_name().and_then(|n| n.to_str()).ok_or("that file has no usable name")?;
    let name = confined_name(file_name, kind.extensions())
        .ok_or_else(|| format!("choose a {} file", kind.extensions().join(", ")))?
        .to_string();
    let size = std::fs::metadata(source).map_err(|e| e.to_string())?.len();
    if size == 0 || size > kind.limit() {
        return Err(format!("the file must be 1 to {} MB", kind.limit() / (1024 * 1024)));
    }
    let target = directory.join(&name);
    let mut input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "a file with that name already exists".to_string(),
        _ => e.to_string(),
    })?;
    let copied = std::io::copy(&mut std::io::Read::take(&mut input, kind.limit() + 1), &mut out);
    if !matches!(copied, Ok(n) if n > 0 && n <= kind.limit()) {
        drop(out);
        let _ = std::fs::remove_file(&target);
        return Err(match copied {
            Err(error) => error.to_string(),
            Ok(_) => format!("the file must be 1 to {} MB", kind.limit() / (1024 * 1024)),
        });
    }
    Ok(name)
}

pub fn icon_path(name: &str) -> Option<PathBuf> {
    let name = literal_name(name, ICON_EXTENSIONS)?;
    let path = super::paths()?.icons.join(name);
    path.exists().then_some(path)
}

pub fn sample_path(name: &str) -> Option<PathBuf> {
    sample_in(super::paths()?.samples, name)
}

fn sample_in(root: PathBuf, name: &str) -> Option<PathBuf> {
    // A path inside the library ("Drums/Kick.wav") names one file exactly.
    if let Some(exact) = relative_sample(name).map(|relative| root.join(relative)).filter(|path| path.is_file()) {
        return Some(exact);
    }
    let file = confined_name(name, SAMPLE_EXTENSIONS)?;
    crate::daemon::files::find_file_in_path(root, file.into())
}

/// `name` as a path under the samples folder, or None if any part could leave it.
fn relative_sample(name: &str) -> Option<PathBuf> {
    let mut parts: Vec<&str> = name.split(['/', '\\']).collect();
    let file = literal_name(parts.pop()?, SAMPLE_EXTENSIONS)?;
    let folder_ok = |part: &&str| !part.is_empty() && !part.starts_with('.') && !part.contains([':', '*', '?', '"', '<', '>', '|', '\0']);
    parts.iter().all(folder_ok).then(|| parts.iter().collect::<PathBuf>().join(file))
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

    #[test]
    fn sample_paths_keep_their_folder_but_stay_inside() {
        assert_eq!(relative_sample("Drums/Kick.wav"), Some(PathBuf::from("Drums").join("Kick.wav")));
        assert_eq!(relative_sample("Kick.wav"), Some(PathBuf::from("Kick.wav")));
        assert_eq!(relative_sample("Drums/Kick [v2].wav"), Some(PathBuf::from("Drums").join("Kick [v2].wav")));
        assert_eq!(confined_name("Kick [v2].wav", SAMPLE_EXTENSIONS), None);
        for name in ["../Kick.wav", "Drums/../../x.wav", "/Kick.wav", "C:/x.wav", "Drums//Kick.wav", ".git/x.wav"] {
            assert_eq!(relative_sample(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_missing_sample_in_a_folder_is_not_swapped_for_a_namesake() {
        let root = std::env::temp_dir().join(format!("goxlr-samples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let kick = root.join("Recorded").join("Kick.wav");
        std::fs::create_dir_all(kick.parent().unwrap()).unwrap();
        std::fs::write(&kick, "s").unwrap();

        assert_eq!(sample_in(root.clone(), "Recorded/Kick.wav"), Some(kick.clone()));
        assert_eq!(sample_in(root.clone(), "Drums/Kick.wav"), None);
        assert_eq!(sample_in(root.clone(), "Kick.wav"), Some(kick));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_source_that_cannot_be_read_leaves_no_empty_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("goxlr-add-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (library, source) = (root.join("samples"), root.join("Locked.wav"));
        std::fs::create_dir_all(&library).unwrap();
        std::fs::write(&source, "s").unwrap();

        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&source).unwrap();
        assert!(std::fs::metadata(&source).is_ok());
        assert!(add_to(library.clone(), Kind::Samples, &source).is_err());
        assert!(!library.join("Locked.wav").exists());
        drop(lock);
        assert_eq!(add_to(library, Kind::Samples, &source), Ok("Locked.wav".to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
