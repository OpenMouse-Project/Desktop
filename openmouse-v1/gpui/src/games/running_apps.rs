//! The programs open right now, with their icons, to pick a custom profile from.
//!
//! Windows lists what has a window on the taskbar. macOS lists the apps
//! with a Dock icon. Elsewhere there is no list, and the user
//! browses for the program instead.

use std::path::{Path, PathBuf};

/// One open program.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningApp {
    /// The executable (an `.app` folder on macOS), as `custom::entry_for` takes.
    pub path: PathBuf,
    pub name: String,
    /// Its window title, when there is one that adds to the name.
    pub title: String,
    /// A PNG of its icon, kept in the cache folder.
    pub icon: Option<PathBuf>,
}

/// Every open program, by name. Blocking; call off the UI thread.
pub fn list() -> Vec<RunningApp> {
    let mut apps = platform::list();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// The cached icon of a program, extracting it the first time.
pub fn icon_for(program: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    program.hash(&mut hash);
    // An updated program may have a new icon.
    std::fs::metadata(program).ok()?.modified().ok().hash(&mut hash);
    let dir = dirs::cache_dir()?.join("openmouse").join("app-icons");
    let file = dir.join(format!("{:016x}.png", hash.finish()));
    if file.is_file() {
        return Some(file);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let temporary = file.with_extension("part.png");
    if platform::write_icon(program, &temporary) && std::fs::rename(&temporary, &file).is_ok() {
        Some(file)
    } else {
        let _ = std::fs::remove_file(temporary);
        None
    }
}

#[cfg(windows)]
mod platform {
    use super::RunningApp;
    use std::collections::HashSet;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Path, PathBuf};

    /// Parts of Windows itself that own windows but are nobody's app.
    const SHELL: [&str; 7] = [
        "explorer.exe",
        "applicationframehost.exe",
        "systemsettings.exe",
        "textinputhost.exe",
        "shellexperiencehost.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
    ];

    const GW_OWNER: u32 = 4;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const DWMWA_CLOAKED: u32 = 14;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ICON_SIZE: u32 = 64;

    #[repr(C)]
    struct IconInfo {
        icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        mask: isize,
        color: isize,
    }

    #[repr(C)]
    struct Bitmap {
        kind: i32,
        width: i32,
        height: i32,
        width_bytes: i32,
        planes: u16,
        bits_per_pixel: u16,
        bits: *mut c_void,
    }

    /// `BITMAPINFO`: the header, with room for the masks some formats add.
    #[repr(C)]
    #[derive(Default)]
    struct BitmapInfo {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_per_meter: i32,
        y_per_meter: i32,
        colors_used: u32,
        colors_important: u32,
        masks: [u32; 3],
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(callback: unsafe extern "system" fn(isize, isize) -> i32, data: isize) -> i32;
        fn IsWindowVisible(window: isize) -> i32;
        fn GetWindow(window: isize, relation: u32) -> isize;
        fn GetWindowLongPtrW(window: isize, index: i32) -> isize;
        fn GetWindowTextW(window: isize, text: *mut u16, capacity: i32) -> i32;
        fn GetWindowThreadProcessId(window: isize, process: *mut u32) -> u32;
        fn GetIconInfo(icon: isize, info: *mut IconInfo) -> i32;
        fn DestroyIcon(icon: isize) -> i32;
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, dc: isize) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(window: isize, attribute: u32, value: *mut c_void, size: u32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, process: u32) -> isize;
        fn QueryFullProcessImageNameW(process: isize, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetObjectW(object: isize, size: i32, data: *mut c_void) -> i32;
        fn GetDIBits(
            dc: isize,
            bitmap: isize,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            info: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
        fn DeleteObject(object: isize) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHDefExtractIconW(
            file: *const u16,
            index: i32,
            flags: u32,
            large: *mut isize,
            small: *mut isize,
            size: u32,
        ) -> i32;
    }

    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(file: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(file: *const u16, handle: u32, size: u32, data: *mut c_void) -> i32;
        fn VerQueryValueW(block: *const c_void, path: *const u16, value: *mut *const c_void, length: *mut u32) -> i32;
    }

    fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        text.as_ref().encode_wide().chain(Some(0)).collect()
    }

    /// Collects the windows that would have a taskbar button, front to back.
    unsafe extern "system" fn collect(window: isize, data: isize) -> i32 {
        // SAFETY: `data` is the vector `windows` passes, alive during the call.
        let found = unsafe { &mut *(data as *mut Vec<(u32, String)>) };
        unsafe {
            if IsWindowVisible(window) == 0
                || GetWindow(window, GW_OWNER) != 0
                || GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOOLWINDOW != 0
            {
                return 1;
            }
            // Hidden by Windows: suspended apps and other virtual desktops' ghosts.
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(window, DWMWA_CLOAKED, std::ptr::from_mut(&mut cloaked).cast(), 4);
            let mut title = [0u16; 256];
            let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
            if cloaked != 0 || length <= 0 {
                return 1;
            }
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            found.push((process, String::from_utf16_lossy(&title[..length as usize])));
        }
        1
    }

    fn program_of(process: u32) -> Option<PathBuf> {
        // SAFETY: the handle is checked and closed, and the buffer's size passed.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            if handle == 0 {
                return None;
            }
            let mut name = [0u16; 1024];
            let mut size = name.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, name.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            (ok != 0).then(|| OsString::from_wide(&name[..size as usize]).into())
        }
    }

    /// The name a program gives itself, such as "Google Chrome".
    fn description(program: &Path) -> Option<String> {
        let file = wide(program);
        // SAFETY: every pointer read comes from `VerQueryValueW` and points into
        // `block`, with the length it reports.
        unsafe {
            let mut ignored = 0;
            let size = GetFileVersionInfoSizeW(file.as_ptr(), &mut ignored);
            if size == 0 {
                return None;
            }
            let mut block = vec![0u8; size as usize];
            if GetFileVersionInfoW(file.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
                return None;
            }
            let query = |path: &str| {
                let mut value = std::ptr::null();
                let mut length = 0;
                let ok = VerQueryValueW(block.as_ptr().cast(), wide(path).as_ptr(), &mut value, &mut length);
                (ok != 0 && length > 0 && !value.is_null()).then_some((value, length))
            };
            let (translation, bytes) = query("\\VarFileInfo\\Translation")?;
            if bytes < 4 {
                return None;
            }
            let language = std::ptr::read_unaligned(translation.cast::<u16>());
            let codepage = std::ptr::read_unaligned(translation.cast::<u16>().add(1));
            let key = format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription");
            let (text, characters) = query(&key)?;
            let text = std::slice::from_raw_parts(text.cast::<u16>(), characters as usize);
            let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            let name = String::from_utf16_lossy(&text[..end]).trim().to_string();
            (!name.is_empty()).then_some(name)
        }
    }

    pub fn list() -> Vec<RunningApp> {
        let mut windows: Vec<(u32, String)> = Vec::new();
        // SAFETY: the callback only uses the vector for the length of the call.
        unsafe { EnumWindows(collect, std::ptr::from_mut(&mut windows) as isize) };
        let mut seen = HashSet::new();
        windows
            .into_iter()
            .filter(|(process, _)| *process != std::process::id())
            .filter_map(|(process, title)| {
                let path = program_of(process)?;
                let file = path.file_name()?.to_str()?.to_ascii_lowercase();
                if SHELL.contains(&file.as_str()) || !seen.insert(path.clone()) {
                    return None;
                }
                let name = description(&path)
                    .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))?;
                let title = if title.eq_ignore_ascii_case(&name) { String::new() } else { title };
                let icon = super::icon_for(&path);
                Some(RunningApp { path, name, title, icon })
            })
            .collect()
    }

    /// Reads a bitmap as top-down 32-bit pixels (blue, green, red, alpha).
    unsafe fn pixels(dc: isize, bitmap: isize, width: i32, height: i32) -> Option<Vec<u8>> {
        let mut info = BitmapInfo {
            size: 40,
            width,
            height: -height,
            planes: 1,
            bit_count: 32,
            ..Default::default()
        };
        let mut data = vec![0u8; (width * height * 4) as usize];
        // SAFETY: the buffer holds `height` rows of `width` 32-bit pixels.
        let lines =
            unsafe { GetDIBits(dc, bitmap, 0, height as u32, data.as_mut_ptr().cast(), &mut info, 0) };
        (lines == height).then_some(data)
    }

    pub fn write_icon(program: &Path, to: &Path) -> bool {
        read_icon(program).is_some_and(|icon| icon.save(to).is_ok())
    }

    fn read_icon(program: &Path) -> Option<image::RgbaImage> {
        let file = wide(program);
        // SAFETY: the icon and both its bitmaps are released before returning.
        unsafe {
            let mut icon = 0;
            let result = SHDefExtractIconW(file.as_ptr(), 0, 0, &mut icon, std::ptr::null_mut(), ICON_SIZE);
            if result != 0 || icon == 0 {
                return None;
            }
            let mut info = IconInfo { icon: 0, x_hotspot: 0, y_hotspot: 0, mask: 0, color: 0 };
            if GetIconInfo(icon, &mut info) == 0 {
                DestroyIcon(icon);
                return None;
            }
            let dc = GetDC(0);
            let mut bitmap: Bitmap = std::mem::zeroed();
            let size = std::mem::size_of::<Bitmap>() as i32;
            let image = if info.color != 0
                && GetObjectW(info.color, size, std::ptr::from_mut(&mut bitmap).cast()) != 0
                && (1..=256).contains(&bitmap.width)
                && (1..=256).contains(&bitmap.height)
            {
                pixels(dc, info.color, bitmap.width, bitmap.height).and_then(|mut data| {
                    // Old icons have no alpha; their mask says what shows.
                    if data.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
                        let mask = pixels(dc, info.mask, bitmap.width, bitmap.height)?;
                        for (pixel, hidden) in data.as_chunks_mut::<4>().0.iter_mut().zip(mask.as_chunks::<4>().0) {
                            pixel[3] = if hidden[0] == 0 { 255 } else { 0 };
                        }
                    }
                    for pixel in data.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                    }
                    image::RgbaImage::from_raw(bitmap.width as u32, bitmap.height as u32, data)
                })
            } else {
                None
            };
            ReleaseDC(0, dc);
            DeleteObject(info.color);
            DeleteObject(info.mask);
            DestroyIcon(icon);
            image
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::RunningApp;
    use std::path::{Path, PathBuf};

    /// The apps with a Dock icon, which leaves out menu bar items, helpers and
    /// background processes.
    #[cfg(target_os = "macos")]
    pub fn list() -> Vec<RunningApp> {
        dock_apps()
            .into_iter()
            .map(|(path, name)| {
                let icon = super::icon_for(&path);
                RunningApp { path, name, title: String::new(), icon }
            })
            .collect()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn list() -> Vec<RunningApp> {
        Vec::new()
    }

    /// The bundle and display name of each app in the Dock, but for Finder
    /// (part of macOS, like Explorer on Windows) and this app.
    #[cfg(target_os = "macos")]
    fn dock_apps() -> Vec<(PathBuf, String)> {
        use cocoa::base::{id, nil};
        use cocoa::foundation::{NSAutoreleasePool, NSString};
        use objc::{class, msg_send, sel, sel_impl};

        /// `NSApplicationActivationPolicyRegular`.
        const REGULAR: isize = 0;

        /// SAFETY: `string` must be nil or an `NSString`.
        unsafe fn text(string: id) -> Option<String> {
            if string == nil {
                return None;
            }
            // SAFETY: the bytes live as long as the autorelease pool.
            let bytes = unsafe { string.UTF8String() };
            (!bytes.is_null())
                .then(|| unsafe { std::ffi::CStr::from_ptr(bytes) }.to_string_lossy().into_owned())
        }

        let mut apps = Vec::new();
        // SAFETY: every object is checked for nil and used before the pool drains.
        unsafe {
            let pool = NSAutoreleasePool::new(nil);
            let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
            let running: id = msg_send![workspace, runningApplications];
            let count: usize = msg_send![running, count];
            for index in 0..count {
                let app: id = msg_send![running, objectAtIndex: index];
                let policy: isize = msg_send![app, activationPolicy];
                let process: i32 = msg_send![app, processIdentifier];
                if policy != REGULAR || process as u32 == std::process::id() {
                    continue;
                }
                let identifier: id = msg_send![app, bundleIdentifier];
                if text(identifier).as_deref() == Some("com.apple.finder") {
                    continue;
                }
                let url: id = msg_send![app, bundleURL];
                if url == nil {
                    continue;
                }
                let path: id = msg_send![url, path];
                let Some(path) = text(path).map(PathBuf::from) else { continue };
                // A bare binary has no bundle to add.
                if path.extension().is_none_or(|e| e != "app") {
                    continue;
                }
                let name: id = msg_send![app, localizedName];
                let Some(name) = text(name) else { continue };
                apps.push((path, name));
            }
            pool.drain();
        }
        apps
    }

    /// Converts the app's `.icns` with `sips`, which every Mac has.
    pub fn write_icon(program: &Path, to: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(program.join("Contents/Resources")) else { return false };
        let mut icons: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "icns"))
            .collect();
        icons.sort_by_key(|path| (!path.ends_with("AppIcon.icns"), path.clone()));
        let Some(icon) = icons.first() else { return false };
        crate::proc::quiet(
            std::process::Command::new("sips")
                .args(["-s", "format", "png", "-Z", "64"])
                .arg(icon)
                .arg("--out")
                .arg(to)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null()),
        )
        .status()
        .is_ok_and(|status| status.success())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_program_icon_is_extracted_as_a_visible_png() {
        let notepad = Path::new(&std::env::var("WINDIR").unwrap()).join("System32/notepad.exe");
        let icon = icon_for(&notepad).expect("an icon");
        let image = image::open(icon).unwrap().to_rgba8();
        assert!(image.width() >= 32);
        assert!(image.pixels().any(|p| p[3] > 200), "not fully transparent");
    }
}
