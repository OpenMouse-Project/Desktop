//! Device support for the GPUI app.
//!
//! The mouse protocols live in `@openmouse/protocol` (TypeScript, shared with
//! the web app), so they are not ported: `js/build.mjs` bundles that package
//! plus the Tauri app's own `src/native-hid/{scan,brands,tauri-hid-device}.ts`
//! - unmodified - and this module runs the bundle in an embedded QuickJS
//! runtime. The only things the bundle needs from the host are what the Tauri
//! app gets from its webview: the `hid_*` commands (served here by the shared
//! `openmouse-hid` crate, the same transport the Tauri app uses) and the
//! `hid-input-report` event.
//!
//! Cost model: nothing runs until `HidService` is first used, then one thread
//! owns the runtime. It sleeps on a channel while idle, and each HID call is a
//! short-lived thread, so a connected-but-quiet app does no polling beyond the
//! reader threads `openmouse-hid` already keeps per open interface.

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use futures::channel::{mpsc, oneshot};
use futures::{FutureExt, StreamExt};
use openmouse_hid as core;
use rquickjs::function::Async;
use rquickjs::promise::Promise;
use rquickjs::{AsyncContext, AsyncRuntime, Ctx, Exception, Function, Object, TypedArray};
use serde::Deserialize;
use serde_json::Value;

const BUNDLE: &str = include_str!("../js/dist/bundle.js");

#[derive(Debug, Clone, Deserialize)]
pub struct Interface {
    pub key: String,
    #[serde(rename = "vendorId")]
    pub vendor_id: u16,
    #[serde(rename = "productId")]
    pub product_id: u16,
    #[serde(rename = "productString")]
    pub product_string: String,
    #[serde(rename = "manufacturerString")]
    pub manufacturer_string: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Candidate {
    pub info: Interface,
    pub brands: Vec<String>,
    #[serde(default, rename = "displayBrand")]
    pub display_brand: Option<String>,
    /// `keyboard`, or empty for a mouse.
    #[serde(default)]
    pub kind: String,
    #[serde(default, rename = "dpiLost")]
    pub dpi_lost: bool,
}

/// Where the visible mouse sits in its artwork, pre-normalised by the shared
/// `device-images.ts` so every model renders at a comparable size.
#[derive(Debug, Clone, Deserialize)]
pub struct ArtPlacement {
    /// Image height as a percentage of the (square) art box.
    pub height: f32,
    /// Canvas width / height.
    pub aspect: f32,
    /// Subject-centering shift, as a percentage of the image's own size.
    #[serde(rename = "offsetX")]
    pub offset_x: f32,
    #[serde(rename = "offsetY")]
    pub offset_y: f32,
}

impl ArtPlacement {
    pub fn measure(img: &image::RgbaImage) -> Option<Self> {
        let (cw, ch) = img.dimensions();
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (x, y, px) in img.enumerate_pixels() {
            if px[3] > 16 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
        if x0 > x1 || ch == 0 {
            return None;
        }
        let (fw, fh) = (cw as f32, ch as f32);
        let (x, y, w, h, aspect) = (x0 as f32 / fw, y0 as f32 / fh, (x1 - x0 + 1) as f32 / fw, (y1 - y0 + 1) as f32 / fh, fw / fh);
        let linear = (w * h * aspect).sqrt();
        Some(Self {
            height: (50.0 / linear).min(50.0 / (aspect * w).max(0.01)).min(50.0 / h.max(0.01)),
            aspect,
            offset_x: (0.5 - (x + w / 2.0)) * 100.0,
            offset_y: (0.5 - (y + h / 2.0)) * 100.0,
        })
    }
}

#[cfg(test)]
mod art_tests {
    use super::ArtPlacement;

    #[test]
    fn full_bleed_art_is_shrunk_and_centred() {
        let p = ArtPlacement::measure(&image::RgbaImage::from_pixel(60, 100, image::Rgba([0, 0, 0, 255]))).unwrap();
        assert!(p.height <= 50.0 && p.height * p.aspect <= 50.0, "{p:?}");
        assert!(p.offset_x.abs() < 1e-3 && p.offset_y.abs() < 1e-3);
        let mut img = image::RgbaImage::new(100, 100);
        for x in 0..50 { for y in 0..50 { img.put_pixel(x, y, image::Rgba([0, 0, 0, 255])); } }
        let p = ArtPlacement::measure(&img).unwrap();
        assert!(p.offset_x > 0.0 && p.offset_y > 0.0);
        assert!(ArtPlacement::measure(&image::RgbaImage::new(10, 10)).is_none());
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArtCandidate {
    pub filename: String,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceArt {
    pub filename: String,
    pub url: String,
    pub art: Option<ArtPlacement>,
    #[serde(default)]
    pub fallbacks: Vec<ArtCandidate>,
}

impl DeviceArt {
    /// Local file for this artwork, downloading it first if needed. Blocking
    /// (curl, like the game art); call off the UI thread.
    pub fn fetch(&self) -> Option<std::path::PathBuf> {
        let (path, filename) = self.fetch_original()?;
        Some(Self::shrunk(path, filename))
    }

    pub fn fetch_placed(&self) -> Option<(std::path::PathBuf, Option<ArtPlacement>)> {
        let (path, filename) = self.fetch_original()?;
        let known = self.art.clone().filter(|_| filename == self.filename);
        let path = Self::shrunk(path, filename);
        let placement = known.or_else(|| image::open(&path).ok().and_then(|img| ArtPlacement::measure(&img.to_rgba8())));
        Some((path, placement))
    }

    /// Artwork can be several times larger than it is ever drawn (2500 px for a
    /// ~350 px slot). The GPU's plain bilinear downscale of that looks grainy with
    /// jagged edges, so big images are resampled once, with a proper filter, to a
    /// cached copy at a size that still covers a Retina display.
    fn shrunk(path: std::path::PathBuf, filename: &str) -> std::path::PathBuf {
        const LONGEST: u32 = 768;
        let Some(dir) = dirs::cache_dir().map(|d| d.join("openmouse").join("device-art")) else { return path };
        let small = dir.join(format!("{}@{LONGEST}p.png", filename.trim_end_matches(".png")));
        if small.is_file() {
            return small;
        }
        let Ok(img) = image::open(&path) else { return path };
        if img.width().max(img.height()) <= LONGEST {
            return path;
        }
        // Resample with premultiplied alpha: filtering straight-alpha pixels mixes in
        // the colour hidden under transparent ones and leaves a dark/light fringe on
        // the silhouette.
        let mut rgba = img.to_rgba8();
        for px in rgba.pixels_mut() {
            let a = px[3] as u32;
            for c in &mut px.0[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
        let scale = LONGEST as f32 / rgba.width().max(rgba.height()) as f32;
        let (w, h) = (((rgba.width() as f32 * scale).round() as u32).max(1), ((rgba.height() as f32 * scale).round() as u32).max(1));
        let mut resized = image::imageops::resize(&rgba, w, h, image::imageops::FilterType::Lanczos3);
        for px in resized.pixels_mut() {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut px.0[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let tmp = small.with_extension("part.png");
        if resized.save(&tmp).is_ok() && std::fs::rename(&tmp, &small).is_ok() {
            small
        } else {
            let _ = std::fs::remove_file(&tmp);
            path
        }
    }

    fn fetch_original(&self) -> Option<(std::path::PathBuf, &str)> {
        let dir = dirs::cache_dir()?.join("openmouse").join("device-art");
        let _ = std::fs::create_dir_all(&dir);
        let candidates = std::iter::once((self.filename.as_str(), self.url.as_str()))
            .chain(self.fallbacks.iter().map(|c| (c.filename.as_str(), c.url.as_str())));

        for (filename, url) in candidates {
            let mut components = std::path::Path::new(filename).components();
            if !matches!((components.next(), components.next()), (Some(std::path::Component::Normal(_)), None)) {
                continue;
            }
            let target = dir.join(filename);
            if target.is_file() && std::fs::metadata(&target).is_ok_and(|m| m.len() > 0) {
                return Some((target, filename));
            }
            // Art not yet uploaded to img.openmouse.app uses `/devices/<file>`
            // (LOCAL_OVERRIDES in device-images.ts). Embed those PNGs in the
            // binary so shipped builds don't depend on a dev-tree path, and
            // fall back to img.openmouse.app if an unlisted override appears.
            let download_url: std::borrow::Cow<'_, str> = if url.starts_with("/devices/") {
                if let Some(bytes) = bundled_device_art(filename) {
                    let tmp = dir.join(format!("{filename}.part"));
                    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &target).is_ok() {
                        return Some((target, filename));
                    }
                    let _ = std::fs::remove_file(&tmp);
                }
                let rel = std::path::Path::new(url.trim_start_matches('/'));
                if rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                    let local = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../public")
                        .join(rel);
                    if local.is_file() && std::fs::metadata(&local).is_ok_and(|m| m.len() > 0) {
                        return Some((local, filename));
                    }
                }
                std::borrow::Cow::Owned(format!("https://img.openmouse.app/{filename}"))
            } else {
                std::borrow::Cow::Borrowed(url)
            };
            let tmp = dir.join(format!("{filename}.part"));
            let ok = crate::proc::quiet(
                std::process::Command::new("curl")
                    .args([
                        "-sSfL",
                        "--proto",
                        "=https",
                        "--proto-redir",
                        "=https",
                        "--max-filesize",
                        "20971520",
                        "-m",
                        "20",
                        "-o",
                    ])
                    .arg(&tmp)
                    .arg("--")
                    .arg(download_url.as_ref())
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null()),
            )
            .status()
            .is_ok_and(|s| s.success());
            let valid = ok
                && std::fs::metadata(&tmp).is_ok_and(|m| m.len() > 0)
                && is_valid_image(&tmp);
            if valid && std::fs::rename(&tmp, &target).is_ok() {
                return Some((target, filename));
            }
            let _ = std::fs::remove_file(&tmp);
        }
        None
    }
}

/// Validates a downloaded image by sniffing its file header rather than its
/// extension - temp files end in `.part`, which `image::image_dimensions`
/// rejects as an unsupported extension.
fn is_valid_image(path: &std::path::Path) -> bool {
    image::ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.into_dimensions().ok())
        .is_some()
}

/// Embedded device illustrations for `LOCAL_OVERRIDES` entries in
/// `device-images.ts` that are not yet hosted on `img.openmouse.app`.
pub(crate) fn bundled_device_art(filename: &str) -> Option<&'static [u8]> {
    match filename {
        "attackshark-x11.png" => Some(include_bytes!("../../public/devices/attackshark-x11.png")),
        "keychron-nape-pro.png" => Some(include_bytes!("../../public/devices/keychron-nape-pro.png")),
        "logitech-g502-x-plus-side.png" => Some(include_bytes!("../../public/devices/logitech-g502-x-plus-side.png")),
        "logitech-g502-x-side.png" => Some(include_bytes!("../../public/devices/logitech-g502-x-side.png")),
        "logitech-mx-master-4.png" => Some(include_bytes!("../../public/devices/logitech-mx-master-4.png")),
        "mchose-ace68-v2.png" => Some(include_bytes!("../../public/devices/mchose-ace68-v2.png")),
        "pulsar-pro-dongle.png" => Some(include_bytes!("../../public/devices/pulsar-pro-dongle.png")),
        _ => None,
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DpiBounds {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    #[serde(default)]
    pub options: Vec<f64>,
}

impl DpiBounds {
    pub fn snap(&self, requested: f64, current: Option<f64>) -> Option<f64> {
        let nearest = self.options.iter().copied().min_by(|a, b| (a - requested).abs().total_cmp(&(b - requested).abs()))?;
        let Some(from) = current.filter(|from| requested != *from && (nearest - from) * (requested - from) <= 0.0) else { return Some(nearest) };
        Some(self.nudge(from, requested - from))
    }

    pub fn nudge(&self, from: f64, by: f64) -> f64 {
        let to = from + by;
        let next = if by > 0.0 {
            self.options.iter().rev().copied().find(|o| *o > from && *o <= to).or_else(|| self.options.iter().copied().find(|o| *o > from))
        } else {
            self.options.iter().copied().find(|o| *o < from && *o >= to).or_else(|| self.options.iter().rev().copied().find(|o| *o < from))
        };
        next.unwrap_or(if self.options.is_empty() { to } else { from })
    }
}

/// What the device page may offer, resolved by the shared JS (per-product DPI
/// limits, the preset list, valid surface modes).
#[derive(Debug, Clone, Deserialize)]
pub struct Controls {
    pub dpi: DpiBounds,
    #[serde(rename = "dpiPresets")]
    pub dpi_presets: Vec<f64>,
    #[serde(rename = "surfaceModes")]
    pub surface_modes: Vec<String>,
}

/// What reading a Logitech mouse's stored profiles returns: the profiles, and
/// every action a button can be given on this protocol.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OnboardProfiles {
    pub profiles: Vec<OnboardProfile>,
    #[serde(rename = "unitId", default)]
    pub unit_id: Option<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    /// Everything a button can be set to (actions, shortcuts, media keys), in
    /// groups; values are what a button's `action` reads back as.
    #[serde(default)]
    pub commands: Vec<CommandSection>,
}

/// One group of [`OnboardProfiles::commands`].
#[derive(Debug, Clone, Deserialize)]
pub struct CommandSection {
    pub title: String,
    pub options: Vec<OptionSpec>,
}

/// One reading of the two primary buttons' travel, as a share of full travel
/// (0-100), `age_ms` before it was collected.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct DepthSample {
    #[serde(rename = "ageMs")]
    pub age_ms: f64,
    pub depths: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct TakeoverEvent {
    pub control: u16,
    pub down: bool,
    #[serde(rename = "ageMs")]
    pub age_ms: u64,
    #[serde(default)]
    pub stored: Option<[u8; 4]>,
}

/// A DPI change the mouse made on its own (its DPI button). `stage` is 0-based,
/// when the mouse names one (Razer sends only the DPI); `dpi` when known.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DpiChange {
    pub key: String,
    pub stage: Option<u32>,
    pub dpi: Option<u32>,
    #[serde(rename = "dpiY")]
    pub dpi_y: Option<u32>,
}

#[derive(Default)]
struct DpiChanges {
    waiting: Mutex<Vec<DpiChange>>,
    reader: futures::task::AtomicWaker,
}

impl DpiChanges {
    fn push(&self, change: DpiChange) {
        let mut waiting = self.waiting.lock().unwrap();
        waiting.retain(|other| other.key != change.key);
        waiting.push(change);
        drop(waiting);
        self.reader.wake();
    }

    async fn next(&self) -> Vec<DpiChange> {
        std::future::poll_fn(|cx| {
            self.reader.register(cx.waker());
            let changes = std::mem::take(&mut *self.waiting.lock().unwrap());
            if changes.is_empty() { std::task::Poll::Pending } else { std::task::Poll::Ready(changes) }
        })
        .await
    }
}

/// A Logitech onboard profile, as decoded by the shared protocol library.
#[derive(Debug, Clone, Deserialize)]
pub struct OnboardProfile {
    pub sector: u32,
    pub enabled: bool,
    #[serde(rename = "isCurrent")]
    pub is_current: bool,
    #[serde(default)]
    pub name: Option<String>,
    /// Each stage is the library's `DpiStage`; the page reads its `dpi`.
    #[serde(rename = "dpiStages", default)]
    pub dpi_stages: Vec<Value>,
    #[serde(rename = "defaultDpiIndex", default)]
    pub default_dpi_index: Option<u32>,
    #[serde(rename = "dpiIndex", default)]
    pub dpi_index: Option<u32>,
    #[serde(rename = "reportRateWireless", default)]
    pub report_rate_wireless: Option<u32>,
    #[serde(rename = "reportRateWired", default)]
    pub report_rate_wired: Option<u32>,
    #[serde(rename = "buttonAssignments", default)]
    pub button_assignments: Vec<Value>,
    /// The layer used while the G-Shift button is held, same shape as above.
    #[serde(rename = "gShiftAssignments", default)]
    pub g_shift_assignments: Vec<Value>,
    #[serde(rename = "crcValid", default = "yes")]
    pub crc_valid: bool,
}

fn yes() -> bool {
    true
}

/// One selectable value of a [`ControlSpec`].
#[derive(Debug, Clone, Deserialize)]
pub struct OptionSpec {
    pub value: Value,
    pub label: String,
}

/// A Buttons/Advanced control, described by `js/controls.ts`. `current` is the
/// value as last read (or last written); `kind` is `choice`, `toggle`,
/// `number` or `info`.
#[derive(Debug, Clone, Deserialize)]
pub struct ControlSpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub options: Vec<OptionSpec>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// How far a number control moves per click (1 when absent).
    #[serde(default)]
    pub step: Option<f64>,
    /// Digits after the point to show and round to (0 when absent).
    #[serde(default)]
    pub decimals: Option<usize>,
    /// Unit shown after a number control's value.
    #[serde(default)]
    pub unit: Option<String>,
    /// Shown instead of the number when it sits at the minimum (a slider whose lowest stop is "Off").
    #[serde(rename = "zeroLabel", default)]
    pub zero_label: Option<String>,
    /// A text control that may be saved empty.
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub current: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Section {
    pub title: String,
    pub controls: Vec<ControlSpec>,
}

/// The device's lighting, in the protocol library's `MouseLighting` shape.
#[derive(Debug, Clone, Deserialize)]
pub struct LightingSpec {
    /// The zone's name, on devices that report several (`Tabs::lighting_zones`).
    #[serde(default)]
    pub zone: Option<String>,
    pub modes: Vec<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub color2: Option<String>,
    #[serde(rename = "colorModes", default)]
    pub color_modes: Vec<String>,
    #[serde(rename = "dualColorModes", default)]
    pub dual_color_modes: Vec<String>,
    #[serde(rename = "reactiveModes", default)]
    pub reactive_modes: Vec<String>,
    #[serde(default)]
    pub speeds: Vec<f64>,
    #[serde(default)]
    pub speed: Option<f64>,
    #[serde(default)]
    pub brightness: Option<f64>,
    #[serde(rename = "brightnessLevels", default)]
    pub brightness_levels: Vec<f64>,
    #[serde(rename = "brightnessModes", default)]
    pub brightness_modes: Option<Vec<String>>,
    #[serde(rename = "writeOnly", default)]
    pub write_only: bool,
}

impl LightingSpec {
    pub fn kept_brightness(&self) -> Option<f64> {
        self.brightness.filter(|level| *level > 0.0 || self.mode.as_deref() != Some("Off"))
    }

    pub fn brightness_choices(&self, mode: Option<&str>) -> &[f64] {
        let used = mode.is_some_and(|mode| self.brightness_modes.as_ref().is_none_or(|modes| modes.iter().any(|m| m == mode)));
        if used { &self.brightness_levels } else { &[] }
    }
}

/// Everything the Buttons, Lighting and Advanced tabs show for a device.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Tabs {
    /// The Performance tab's controls beyond DPI / polling / lift-off / surface.
    #[serde(default)]
    pub performance: Vec<Section>,
    #[serde(default)]
    pub buttons: Vec<Section>,
    #[serde(default)]
    pub advanced: Vec<Section>,
    #[serde(default)]
    pub lighting: Option<LightingSpec>,
    /// Every lighting zone, `lighting` being the first; empty when the device reports one.
    #[serde(rename = "lightingZones", default)]
    pub lighting_zones: Vec<LightingSpec>,
    /// A configurable receiver's own settings.
    #[serde(default)]
    pub receiver: Vec<Section>,
    #[serde(rename = "keyboardLighting", default)]
    pub keyboard_lighting: Vec<Section>,
    #[serde(rename = "lightingSections", default)]
    pub lighting_sections: Vec<Section>,
    /// The macro editor, where the mouse has one.
    #[serde(default)]
    pub macros: Option<MacroPanel>,
    /// Magnetic primary buttons, drawn as one panel.
    #[serde(default)]
    pub magnetic: Option<MagneticPanel>,
    #[serde(rename = "hitsTravel", default)]
    pub hits_travel: Option<HitsTravel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HitsTravel {
    pub triggers: Vec<Option<f32>>,
}

/// A slot or button a macro can go to.
#[derive(Debug, Clone, Deserialize)]
pub struct MacroChoice {
    pub value: i64,
    pub label: String,
}

/// What `js/macros.ts` says a mouse's macros allow.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroPanel {
    pub slots: Vec<MacroChoice>,
    pub buttons: Vec<MacroChoice>,
    pub max_steps: usize,
    pub modifiers: bool,
    pub mouse: bool,
    pub readable: bool,
    pub warning: Option<String>,
    pub note: String,
    #[serde(default)]
    pub takeover: bool,
    #[serde(default)]
    pub game_buttons: Vec<MacroChoice>,
    #[serde(default)]
    pub inline: bool,
}

/// An inclusive range of a magnetic setting's levels.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct MagneticRange {
    pub min: i64,
    pub max: i64,
}

/// One magnetic button's settings.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MagneticButton {
    /// `magnetic` or `optical`, on mice with both.
    pub switch_type: Option<String>,
    pub trigger_point: Option<i64>,
    /// None while the release follows the actuation point.
    pub release_point: Option<i64>,
    pub rapid_trigger: Option<i64>,
    pub rapid_trigger_enabled: bool,
}

/// What `js/magnetic-controls.ts` describes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MagneticPanel {
    pub brand: String,
    pub buttons: Vec<MagneticButton>,
    pub trigger: Option<MagneticRange>,
    pub release: Option<MagneticRange>,
    pub rapid: Option<MagneticRange>,
    pub rapid_unit: Option<String>,
    pub can_choose_switch: bool,
    pub calibration_needed: bool,
    pub live_depth: bool,
}

impl Tabs {
    /// Every control on every tab.
    pub fn controls(&self) -> impl Iterator<Item = &ControlSpec> {
        [&self.performance, &self.buttons, &self.advanced, &self.receiver, &self.keyboard_lighting, &self.lighting_sections]
            .into_iter()
            .flatten()
            .flat_map(|section| &section.controls)
    }

    /// Mutable iterator over every control on every tab.
    pub fn controls_mut(&mut self) -> impl Iterator<Item = &mut ControlSpec> {
        self.performance
            .iter_mut()
            .chain(self.buttons.iter_mut())
            .chain(self.advanced.iter_mut())
            .chain(self.receiver.iter_mut())
            .chain(self.keyboard_lighting.iter_mut())
            .chain(self.lighting_sections.iter_mut())
            .flat_map(|section| &mut section.controls)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectedDevice {
    /// The brand to show a person: the product's own, which can differ from
    /// `brand` (the registry's label for the driver that answered).
    #[serde(rename = "displayBrand", default)]
    pub display_brand: Option<String>,
    pub tabs: Option<Tabs>,
    pub controls: Option<Controls>,
    pub key: String,
    pub brand: String,
    pub driver: String,
    /// The protocol library's `MouseStatus`, as it came out of the driver.
    pub status: Value,
}

enum Msg {
    Call {
        function: &'static str,
        arg: Option<String>,
        finish: Box<dyn FnOnce(Result<String, String>) + Send>,
    },
    InputReport(core::HidInputReportPayload),
}

#[derive(Clone)]
pub struct HidService {
    tx: mpsc::UnboundedSender<Msg>,
    dpi_changes: Arc<DpiChanges>,
}

impl HidService {
    /// Starts the runtime thread. It loads the bundle before serving the first
    /// request, so construction itself is cheap.
    pub fn start() -> Self {
        // Held-open interfaces otherwise wake their reader threads dozens of
        // times a second forever; this app lets them back off while quiet.
        core::set_idle_backoff(true);
        let (tx, rx) = mpsc::unbounded();
        let sink_tx = tx.clone();
        let dpi_changes = Arc::new(DpiChanges::default());
        let changes = dpi_changes.clone();
        std::thread::Builder::new()
            .name("openmouse-hid-js".into())
            .spawn(move || {
                futures::executor::block_on(async move {
                    if let Err(error) = run(rx, sink_tx, changes).await {
                        crate::logging::log(&format!("[hid] js runtime stopped: {error}"));
                    }
                })
            })
            .expect("spawn hid js thread");
        Self { tx, dpi_changes }
    }

    /// Every connected interface at least one known driver might answer on.
    /// Read-only; opens nothing.
    pub fn list_candidates(&self) -> oneshot::Receiver<Result<Vec<Candidate>, String>> {
        self.call("listCandidates", None, |json| {
            let found: Vec<Candidate> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            log_device_changes(&found);
            Ok(found)
        })
    }

    /// Preferences the JS layer needs when it lays controls out. Sent before a
    /// connect; calls are served in order, so the connect sees them.
    pub fn set_prefs(&self, link_left_right: Option<bool>) {
        let args = serde_json::json!({ "linkLeftRight": link_left_right });
        drop(self.call("setPrefs", Some(args.to_string()), |_| Ok(())));
    }

    /// Product artwork for a device, from the same lookup the Tauri app uses.
    /// `name` is the name the device reports (receivers share product ids).
    pub fn device_image(&self, key: &str, name: &str) -> oneshot::Receiver<Result<DeviceArt, String>> {
        let args = serde_json::to_string(&[key, name]).unwrap_or_default();
        self.call("deviceImage", Some(args), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// Magnetic button travel since the last call. Asking keeps the device's
    /// stream open; it closes by itself shortly after the asking stops.
    pub fn button_depth(&self, key: &str) -> oneshot::Receiver<Result<Vec<DepthSample>, String>> {
        self.call("buttonDepth", Some(key.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    pub fn takeover_sync(&self, key: &str, plan: Value) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "plan": plan });
        self.call("takeoverSync", Some(args.to_string()), |json| serde_json::from_str(&json).map_err(|e| e.to_string()))
    }

    pub fn takeover_drain(&self, key: &str) -> oneshot::Receiver<Result<Vec<TakeoverEvent>, String>> {
        self.call("takeoverDrain", Some(key.to_string()), |json| serde_json::from_str(&json).map_err(|e| e.to_string()))
    }

    pub fn takeover_woke(&self, key: &str) {
        drop(self.call("takeoverWoke", Some(key.to_string()), |_| Ok(())));
    }

    pub fn takeover_stop(&self, key: &str, restore: Option<&str>) -> oneshot::Receiver<Result<(), String>> {
        let args = serde_json::json!({ "key": key, "restore": restore });
        self.call("takeoverStop", Some(args.to_string()), |_| Ok(()))
    }

    pub fn takeover_restore(&self, key: &str, mode: &str) -> oneshot::Receiver<Result<(), String>> {
        let args = serde_json::json!({ "key": key, "mode": mode });
        self.call("takeoverRestore", Some(args.to_string()), |_| Ok(()))
    }

    pub fn stop_button_depth(&self) {
        drop(self.call("stopButtonDepth", None, |_| Ok(())));
    }

    /// Waits for DPI changes mice make on their own (see `js/dpi-watch.ts`). For one reader.
    pub async fn next_dpi_changes(&self) -> Vec<DpiChange> {
        self.dpi_changes.next().await
    }

    /// The Logitech mouse's stored (onboard) profiles. Read on demand - a full
    /// pass is dozens of round trips.
    pub fn onboard_profiles(&self, key: &str) -> oneshot::Receiver<Result<OnboardProfiles, String>> {
        let args = serde_json::json!({ "key": key });
        self.call("onboardProfiles", Some(args.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// One keyboard operation (see `js/keyboards.ts`): reading or changing
    /// keys, actuation or lighting.
    pub fn keyboard(&self, key: &str, op: &str, args: Value) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "action": op, "args": args });
        self.call_with_action("keyboard", Some(op.to_string()), Some(args.to_string()), |json| serde_json::from_str(&json).map_err(|e| e.to_string()))
    }

    /// Reads or saves one of a mouse's macros (see `js/macros.ts`).
    pub fn macros(&self, key: &str, op: &str, args: Value) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "action": op, "args": args });
        self.call_with_action("macros", Some(op.to_string()), Some(args.to_string()), |json| serde_json::from_str(&json).map_err(|e| e.to_string()))
    }

    /// `useProfile` (value: the profile's sector) or `mode` (value: "Onboard" / "Host").
    pub fn onboard_action(&self, key: &str, action: &str, value: Value) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "action": action, "value": value });
        self.call_with_action("onboardAction", Some(action.to_string()), Some(args.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// Applies a game profile (`profiles::GameProfile::to_js`) in one device
    /// session, through the same `applyGameProfile` the Tauri app uses.
    /// Resolves to the values the mouse applied.
    pub fn apply_profile(&self, key: &str, profile: Value) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "profile": profile });
        self.call("applyProfile", Some(args.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// Writes one live setting and resolves to the value the device applied.
    /// `action` is one of `dpi`, `pollingRate`, `liftOff`, `surface`.
    pub fn write(
        &self,
        key: &str,
        brand: &str,
        action: &str,
        value: Value,
    ) -> oneshot::Receiver<Result<Value, String>> {
        let args = serde_json::json!({ "key": key, "brand": brand, "action": action, "value": value });
        self.call_with_action("write", Some(action.to_string()), Some(args.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// Battery-only re-read for the periodic tray/history poll: the same
    /// status shape as [`Self::connect`], without an X11's full configuration
    /// scan (see `connectBattery` in `js/entry.ts`). Not logged as a connect:
    /// it runs every few minutes for the app's whole life.
    pub fn connect_battery(&self, key: &str) -> oneshot::Receiver<Result<ConnectedDevice, String>> {
        self.call("connectBattery", Some(key.to_string()), |json| {
            serde_json::from_str(&json).map_err(|e| e.to_string())
        })
    }

    /// Opens one listed interface, finds the driver that answers and reads its
    /// status once.
    pub fn connect(&self, key: &str) -> oneshot::Receiver<Result<ConnectedDevice, String>> {
        self.call("connect", Some(key.to_string()), |json| {
            let device: ConnectedDevice = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            crate::logging::log(&format!("[device] connected: {} ({} driver)", device.brand, device.driver));
            Ok(device)
        })
    }

    fn call<T: Send + 'static>(
        &self,
        function: &'static str,
        arg: Option<String>,
        parse: impl FnOnce(String) -> Result<T, String> + Send + 'static,
    ) -> oneshot::Receiver<Result<T, String>> {
        self.call_with_action(function, None, arg, parse)
    }

    fn call_with_action<T: Send + 'static>(
        &self,
        function: &'static str,
        action: Option<String>,
        arg: Option<String>,
        parse: impl FnOnce(String) -> Result<T, String> + Send + 'static,
    ) -> oneshot::Receiver<Result<T, String>> {
        let (out_tx, out_rx) = oneshot::channel();
        let finish = Box::new(move |raw: Result<String, String>| {
            let result = match raw {
                Ok(json) => parse(json),
                Err(error) => Err(error),
            };
            let name = match &action {
                Some(action) => format!("{function} {action}"),
                None => function.to_string(),
            };
            match &result {
                Err(error) => crate::logging::log(&format!("[device] {name} failed: {error}")),
                Ok(_) if matches!(function, "write" | "applyProfile" | "onboardAction") => {
                    crate::logging::log(&format!("[device] {name} ok"))
                }
                Ok(_) => {}
            }
            let _ = out_tx.send(result);
        });
        let _ = self.tx.unbounded_send(Msg::Call { function, arg, finish });
        out_rx
    }
}

/// Notes a device appearing or disappearing; a scan that finds the same set as
/// the last one says nothing.
fn log_device_changes(found: &[Candidate]) {
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let mut devices: Vec<String> = found
        .iter()
        .map(|c| format!("{:04x}:{:04x} {}", c.info.vendor_id, c.info.product_id, c.info.product_string))
        .collect();
    devices.sort();
    let now = if devices.is_empty() { "none".to_string() } else { devices.join(", ") };
    let Ok(mut last) = LAST.lock() else { return };
    if last.as_ref() != Some(&now) {
        crate::logging::log(&format!("[device] available: {now}"));
        *last = Some(now);
    }
}

// The reader threads share the service-call queue with QuickJS. Route by
// physical interface before enqueueing, including when multiple clients share
// a receiver. The persistent mouse listeners only consume these protocol IDs.
type InputListeners = Arc<RwLock<Vec<(String, String)>>>;

fn accepts_input(listeners: &[(String, String)], report: &core::HidInputReportPayload) -> bool {
    listeners.iter().any(|(key, protocol)| {
        key == &report.key && match protocol.as_str() {
            "hidpp" => matches!(report.report_id, 0x10 | 0x11),
            "razer-dpi" => report.report_id == 0x05,
            _ => true,
        }
    })
}

async fn run(
    mut rx: mpsc::UnboundedReceiver<Msg>,
    sink_tx: mpsc::UnboundedSender<Msg>,
    dpi_changes: Arc<DpiChanges>,
) -> Result<(), String> {
    const GC_MIN_INTERVAL: Duration = Duration::from_secs(5);

    let rt = AsyncRuntime::new().map_err(|e| e.to_string())?;
    let ctx = AsyncContext::full(&rt).await.map_err(|e| e.to_string())?;

    let api = Arc::new(core::HidApiHandle::default());
    let registry = Arc::new(core::HidRegistry::default());
    let input_listeners = InputListeners::default();
    let sink_listeners = input_listeners.clone();
    let sink: core::ReportSink = Arc::new(move |payload| {
        crate::logitech_wake::note(&payload.key, payload.report_id, &payload.data);
        if !accepts_input(&sink_listeners.read().unwrap(), &payload) {
            return;
        }
        let _ = sink_tx.unbounded_send(Msg::InputReport(payload));
    });

    ctx.with(|ctx| {
        install_host(&ctx, api, registry, sink, input_listeners, dpi_changes)?;
        // OPENMOUSE_MOCK=slx,x3 adds fake devices (no hardware) for looking at their UI.
        if let Ok(wanted) = std::env::var("OPENMOUSE_MOCK") {
            let wanted: String = wanted.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ',' | '!')).collect();
            ctx.eval::<(), _>(format!("globalThis.__mock = '{wanted}';"))?;
        }
        ctx.eval::<(), _>(BUNDLE)
    })
        .await
        .map_err(|e| e.to_string())?;
    // Reclaim temporary parse/init objects from evaluating the driver bundle.
    rt.run_gc().await;
    let mut last_gc = Instant::now();
    let mut gc_dirty = false;

    loop {
        // Drive timers and promise continuations until there is nothing left,
        // but wake for a message as soon as one arrives. Once idle, run GC at
        // most once per GC_MIN_INTERVAL after real API calls (never per raw
        // input report), then block on the channel alone.
        let msg = futures::select_biased! {
            msg = rx.next().fuse() => msg,
            () = rt.idle().fuse() => {
                if gc_dirty && last_gc.elapsed() >= GC_MIN_INTERVAL {
                    rt.run_gc().await;
                    last_gc = Instant::now();
                    gc_dirty = false;
                }
                rx.next().await
            }
        };
        let Some(msg) = msg else { return Ok(()) };
        if matches!(msg, Msg::Call { .. }) {
            gc_dirty = true;
        }
        ctx.with(|ctx| handle(&ctx, msg)).await;
    }
}

fn handle(ctx: &Ctx<'_>, msg: Msg) {
    match msg {
        Msg::InputReport(payload) => {
            let result: rquickjs::Result<()> = (|| {
                let dispatch: Function = ctx.globals().get("__dispatchInputReport")?;
                let bytes = TypedArray::new(ctx.clone(), payload.data)?;
                dispatch.call::<_, ()>((payload.key, payload.report_id, bytes))
            })();
            if let Err(error) = result {
                crate::logging::log(&format!("[js error] input report dispatch failed: {error}"));
            }
        }
        Msg::Call { function, arg, finish } => {
            let started: rquickjs::Result<Promise> = (|| {
                let api: Object = ctx.globals().get("__api")?;
                let function: Function = api.get(function)?;
                match arg {
                    Some(arg) => function.call((arg,)),
                    None => function.call(()),
                }
            })();
            match started {
                Ok(promise) => {
                    let ctx = ctx.clone();
                    ctx.clone().spawn(async move {
                        let result = promise.into_future::<String>().await;
                        // A rejection leaves the JS error on the context; the
                        // Rust-side error alone is just "Exception generated".
                        finish(result.map_err(|error| describe(&ctx, error)));
                    })
                }
                Err(error) => {
                    finish(Err(error.to_string()));
                }
            }
        }
    }
}

fn describe(ctx: &Ctx<'_>, error: rquickjs::Error) -> String {
    if !matches!(error, rquickjs::Error::Exception) {
        return error.to_string();
    }
    let thrown = ctx.catch();
    if let Some(exception) = thrown.clone().into_exception() {
        if let Some(message) = exception.message() {
            if let Some(stack) = exception.stack().filter(|s| !s.is_empty()) {
                crate::logging::log(&format!("[js error] {message}\n{}", stack.trim_end()));
            }
            return message;
        }
    }
    thrown
        .get::<String>()
        .unwrap_or_else(|_| "unknown JS error".to_string())
}

fn install_host<'js>(
    ctx: &Ctx<'js>,
    api: Arc<core::HidApiHandle>,
    registry: Arc<core::HidRegistry>,
    sink: core::ReportSink,
    input_listeners: InputListeners,
    dpi_changes: Arc<DpiChanges>,
) -> rquickjs::Result<()> {
    // Everything that touches `HidApi` (enumerate, open) must stay on ONE
    // long-lived thread: on macOS the IOHID manager is bound to the run loop
    // of the thread that created it, and refreshing from a different (or
    // since-exited) thread aborts inside IOHIDDeviceScheduleWithRunLoop.
    // Reads and writes on already-open handles are thread-safe and run on a
    // small persistent worker pool instead of spawning an OS thread per packet.
    type Job = Box<dyn FnOnce() + Send>;
    let (api_jobs, api_rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("openmouse-hid-api".into())
        .spawn(move || {
            while let Ok(job) = api_rx.recv() {
                job();
            }
        })
        .map_err(|_| rquickjs::Error::Unknown)?;

    let (io_jobs, io_rx) = std::sync::mpsc::channel::<Job>();
    let io_rx = Arc::new(std::sync::Mutex::new(io_rx));
    for i in 0..4 {
        let rx = io_rx.clone();
        std::thread::Builder::new()
            .name(format!("openmouse-hid-io-{i}"))
            .spawn(move || loop {
                let job = {
                    let Ok(guard) = rx.lock() else { break };
                    guard.recv()
                };
                match job {
                    Ok(job) => job(),
                    Err(_) => break,
                }
            })
            .map_err(|_| rquickjs::Error::Unknown)?;
    }

    let host = Object::new(ctx.clone())?;
    host.set(
        "platform",
        if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        },
    )?;
    host.set(
        "log",
        Function::new(ctx.clone(), |line: String| {
            // Drivers chat on console.log and debug; keep warnings and errors.
            if line.starts_with("[js warn]") || line.starts_with("[js error]") {
                crate::logging::log(&line);
            }
        })?,
    )?;
    // Saved keyboard profiles: small text files in one folder of the app's own settings.
    host.set(
        "profileFiles",
        Function::new(ctx.clone(), |action: String, name: String, text: String| -> String { profile_files(&action, &name, &text) })?,
    )?;
    host.set(
        "sleep",
        Function::new(
            ctx.clone(),
            Async(|ms: f64| async move {
                futures_timer::Delay::new(Duration::from_millis(ms.max(0.0) as u64)).await;
                rquickjs::Result::Ok(())
            }),
        )?,
    )?;
    host.set(
        "setInputListeners",
        Function::new(ctx.clone(), move |listeners: Vec<rquickjs::prelude::List<(String, String)>>| {
            let routes = listeners.into_iter().map(|route| route.0).collect();
            *input_listeners.write().unwrap() = routes;
        })?,
    )?;
    host.set(
        "dpiChanged",
        Function::new(ctx.clone(), move |json: String| match serde_json::from_str(&json) {
            Ok(change) => dpi_changes.push(change),
            Err(error) => crate::logging::log(&format!("[device] unreadable DPI change: {error}")),
        })?,
    )?;
    let bin_reg = registry.clone();
    let bin_io = io_jobs.clone();
    host.set(
        "hidSendReport",
        Function::new(
            ctx.clone(),
            Async(move |ctx: Ctx<'js>, key: String, vendor_id: u16, product_id: u16, report_id: u8, data: TypedArray<'js, u8>| {
                // SAFETY: immediately copied into an owned Vec before any JS runs.
                let bytes = unsafe { data.as_bytes() }.map(|s| s.to_vec()).unwrap_or_default();
                let registry = bin_reg.clone();
                let io_jobs = bin_io.clone();
                async move {
                    let (done, wait) = oneshot::channel();
                    let _ = io_jobs.send(Box::new(move || {
                        let _ = done.send(core::hid_send_report(&registry, &key, vendor_id, product_id, report_id, bytes));
                    }));
                    match wait.await {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(message)) => Err(Exception::throw_message(&ctx, &message)),
                        Err(_) => Err(Exception::throw_message(&ctx, "device call dropped")),
                    }
                }
            }),
        )?,
    )?;
    let bin_reg = registry.clone();
    let bin_io = io_jobs.clone();
    host.set(
        "hidSendFeatureReport",
        Function::new(
            ctx.clone(),
            Async(move |ctx: Ctx<'js>, key: String, vendor_id: u16, product_id: u16, report_id: u8, data: TypedArray<'js, u8>| {
                // SAFETY: immediately copied into an owned Vec before any JS runs.
                let bytes = unsafe { data.as_bytes() }.map(|s| s.to_vec()).unwrap_or_default();
                let registry = bin_reg.clone();
                let io_jobs = bin_io.clone();
                async move {
                    let (done, wait) = oneshot::channel();
                    let _ = io_jobs.send(Box::new(move || {
                        let _ = done.send(core::hid_send_feature_report(&registry, &key, vendor_id, product_id, report_id, bytes));
                    }));
                    match wait.await {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(message)) => Err(Exception::throw_message(&ctx, &message)),
                        Err(_) => Err(Exception::throw_message(&ctx, "device call dropped")),
                    }
                }
            }),
        )?,
    )?;
    let bin_reg = registry.clone();
    let bin_io = io_jobs.clone();
    host.set(
        "hidGetFeatureReport",
        Function::new(
            ctx.clone(),
            Async(move |ctx: Ctx<'js>, key: String, vendor_id: u16, product_id: u16, report_id: u8, length: usize| {
                let registry = bin_reg.clone();
                let io_jobs = bin_io.clone();
                async move {
                    let (done, wait) = oneshot::channel();
                    let _ = io_jobs.send(Box::new(move || {
                        let _ = done.send(core::hid_get_feature_report(&registry, &key, vendor_id, product_id, report_id, length));
                    }));
                    match wait.await {
                        Ok(Ok(bytes)) => TypedArray::new(ctx.clone(), bytes),
                        Ok(Err(message)) => Err(Exception::throw_message(&ctx, &message)),
                        Err(_) => Err(Exception::throw_message(&ctx, "device call dropped")),
                    }
                }
            }),
        )?,
    )?;
    let bin_reg = registry.clone();
    let bin_io = io_jobs.clone();
    host.set(
        "hidGetInputReport",
        Function::new(
            ctx.clone(),
            Async(move |ctx: Ctx<'js>, key: String, vendor_id: u16, product_id: u16, report_id: u8, length: usize| {
                let registry = bin_reg.clone();
                let io_jobs = bin_io.clone();
                async move {
                    let (done, wait) = oneshot::channel();
                    let _ = io_jobs.send(Box::new(move || {
                        let _ = done.send(core::hid_get_input_report(&registry, &key, vendor_id, product_id, report_id, length));
                    }));
                    match wait.await {
                        Ok(Ok(bytes)) => TypedArray::new(ctx.clone(), bytes),
                        Ok(Err(message)) => Err(Exception::throw_message(&ctx, &message)),
                        Err(_) => Err(Exception::throw_message(&ctx, "device call dropped")),
                    }
                }
            }),
        )?,
    )?;
    host.set(
        "invoke",
        Function::new(
            ctx.clone(),
            Async(move |ctx: Ctx<'js>, command: String, args: String| {
                let (api, registry, sink) = (api.clone(), registry.clone(), sink.clone());
                let api_jobs = api_jobs.clone();
                let io_jobs = io_jobs.clone();
                async move {
                    // HID calls block (and some wait on the device), so they run
                    // off the runtime thread; the promise resolves when done.
                    let (done, wait) = oneshot::channel();
                    let pinned = matches!(command.as_str(), "hid_list_interfaces" | "hid_vendors_with_usage" | "hid_open");
                    let job = move || {
                        let _ = done.send(dispatch(&api, &registry, &sink, &command, &args));
                    };
                    if pinned {
                        let _ = api_jobs.send(Box::new(job));
                    } else {
                        let _ = io_jobs.send(Box::new(job));
                    }
                    match wait.await {
                        Ok(Ok(json)) => Ok(json),
                        Ok(Err(message)) => Err(Exception::throw_message(&ctx, &message)),
                        Err(_) => Err(Exception::throw_message(&ctx, "device call dropped")),
                    }
                }
            }),
        )?,
    )?;
    host.set(
        "storageLoad",
        Function::new(ctx.clone(), || -> String {
            let Some(path) = driver_storage_path() else {
                return "{}".to_string();
            };
            std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string())
        })?,
    )?;
    host.set(
        "storageSave",
        Function::new(ctx.clone(), |json: String| {
            let Some(path) = driver_storage_path() else {
                return;
            };
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&path, json);
        })?,
    )?;
    ctx.globals().set("__host", host)
}

/// Folder holding saved keyboard profiles.
fn profile_dir() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("keyboard-profiles"))
}

/// A saved profile's file name: letters, digits, spaces, dashes and underscores only.
fn profile_file_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 40
        && name.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
        && !name.starts_with(' ')
}

/// `list`, `save` and `load` for saved keyboard profiles. Answers JSON: `{"ok": ...}` or `{"error": "..."}`.
fn profile_files(action: &str, name: &str, text: &str) -> String {
    let fail = |message: &str| serde_json::json!({ "error": message }).to_string();
    let Some(dir) = profile_dir() else { return fail("No settings folder on this computer.") };
    match action {
        "list" => {
            let mut names: Vec<String> = std::fs::read_dir(&dir)
                .map(|entries| {
                    entries
                        .flatten()
                        .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".json").map(str::to_string))
                        .filter(|name| profile_file_name_ok(name))
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            serde_json::json!({ "ok": names }).to_string()
        }
        "save" | "load" if !profile_file_name_ok(name) => fail("Use letters, digits, spaces, - and _ in the name (up to 40)."),
        "save" => {
            if text.len() > 1_000_000 {
                return fail("That profile is too large.");
            }
            let temp = dir.join(format!("{name}.json.tmp"));
            let saved = std::fs::create_dir_all(&dir)
                .and_then(|_| std::fs::write(&temp, text))
                .and_then(|_| std::fs::rename(&temp, dir.join(format!("{name}.json"))));
            if let Err(error) = saved {
                let _ = std::fs::remove_file(&temp);
                return fail(&format!("Could not save the profile: {error}"));
            }
            serde_json::json!({ "ok": true }).to_string()
        }
        "load" => match std::fs::File::open(dir.join(format!("{name}.json"))).and_then(|file| {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::Read::take(file, 1_000_001), &mut text).map(|_| text)
        }) {
            Ok(text) if text.len() <= 1_000_000 => serde_json::json!({ "ok": text }).to_string(),
            Ok(_) => fail("That profile file is too large."),
            Err(error) => fail(&format!("Could not read the profile: {error}")),
        },
        _ => fail("Unknown profile file action."),
    }
}

fn driver_storage_path() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|dir| dir.join("openmouse").join("driver-storage.json"))
}

/// The Tauri `hid_*` command surface, by name, with Tauri's camelCase
/// argument keys - what `src/native-hid/tauri-hid-device.ts` sends.
fn dispatch(
    api: &core::HidApiHandle,
    registry: &core::HidRegistry,
    sink: &core::ReportSink,
    command: &str,
    args: &str,
) -> Result<String, String> {
    let args: Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
    let num = |key: &str| -> Result<u64, String> {
        args.get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("{command}: missing `{key}`"))
    };
    let opt = |key: &str| args.get(key).and_then(Value::as_u64).map(|v| v as u16);
    let bytes = || -> Result<Vec<u8>, String> {
        args.get("data")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).map(|b| b as u8).collect())
            .ok_or_else(|| format!("{command}: missing `data`"))
    };
    let ids = || -> Result<(u16, u16), String> { Ok((num("vendorId")? as u16, num("productId")? as u16)) };
    let group_key = || -> Result<String, String> {
        if let Some(key) = args.get("key").and_then(Value::as_str) {
            return Ok(key.to_string());
        }
        let (v, p) = ids()?;
        Ok(format!("{v:04x}:{p:04x}"))
    };
    let json = |v: &dyn erased::Ser| v.to_json();

    match command {
        "hid_list_interfaces" => {
            let vendor_ids: Vec<u16> = args
                .get("vendorIds")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_u64).map(|v| v as u16).collect())
                .unwrap_or_default();
            let listed = core::hid_list_interfaces(api, vendor_ids.clone())?;
            let present: Vec<String> = listed.iter().map(|i| i.key.clone()).collect();
            core::hid_prune_disconnected(registry, &vendor_ids, &present);
            json(&listed)
        }
        "hid_take_ended" => json(&core::hid_take_ended(registry)),
        "hid_vendors_with_usage" => {
            let number = |name: &str| args.get(name).and_then(Value::as_u64).unwrap_or(0) as u16;
            json(&core::hid_vendors_with_usage(api, number("usagePage"), number("usage"))?)
        }
        "hid_open" => {
            let (v, p) = ids()?;
            let key = group_key()?;
            core::hid_open(
                sink.clone(),
                api,
                registry,
                Some(key.as_str()),
                v,
                p,
                opt("preferredUsagePage"),
                opt("preferredUsage"),
            )?;
            Ok(String::new())
        }
        "hid_close" => {
            let (v, p) = ids()?;
            core::hid_close(registry, &group_key()?, v, p)?;
            Ok(String::new())
        }
        "hid_send_report" => {
            let (v, p) = ids()?;
            core::hid_send_report(registry, &group_key()?, v, p, num("reportId")? as u8, bytes()?)?;
            Ok(String::new())
        }
        "hid_send_feature_report" => {
            let (v, p) = ids()?;
            core::hid_send_feature_report(registry, &group_key()?, v, p, num("reportId")? as u8, bytes()?)?;
            Ok(String::new())
        }
        "hid_get_feature_report" => {
            let (v, p) = ids()?;
            json(&core::hid_get_feature_report(
                registry, &group_key()?, v, p, num("reportId")? as u8, num("length")? as usize,
            )?)
        }
        "hid_get_input_report" => {
            let (v, p) = ids()?;
            json(&core::hid_get_input_report(
                registry, &group_key()?, v, p, num("reportId")? as u8, num("length")? as usize,
            )?)
        }
        "via_definition" => {
            let (v, p) = ids()?;
            json(&via_definition(dirs::config_dir(), v, p, download_via_definition)?)
        }
        "via_definition_save" => {
            let (v, p) = ids()?;
            save_via_definition(dirs::config_dir(), v, p, args.get("text").and_then(Value::as_str))?;
            Ok(String::new())
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

const VIA_DEFINITION_LIMIT: u64 = 2_000_000;

fn via_definition_path(root: &std::path::Path, vendor_id: u16, product_id: u16) -> std::path::PathBuf {
    let id = vendor_id as u32 * 65536 + product_id as u32;
    root.join("openmouse").join("via-definitions").join(format!("{id}.json"))
}

pub fn has_saved_via_definition(key: &str) -> bool {
    let ids = key
        .split_once(':')
        .and_then(|(v, p)| {
            let pid = p.split(['#', '/']).next().unwrap_or(p);
            Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(pid, 16).ok()?))
        });
    match (ids, dirs::config_dir()) {
        (Some((v, p)), Some(root)) => via_definition_path(&root, v, p).is_file(),
        _ => false,
    }
}

pub fn read_via_definition_file(path: &std::path::Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| std::io::Read::read_to_end(&mut std::io::Read::take(file, VIA_DEFINITION_LIMIT + 1), &mut bytes))
        .map_err(|_| crate::i18n::t("Couldn't read that file.").to_string())?;
    if bytes.len() as u64 > VIA_DEFINITION_LIMIT {
        return Err(crate::i18n::t("That file is too large to be a VIA layout definition.").to_string());
    }
    let text = String::from_utf8(bytes).map_err(|_| crate::i18n::t("That file is not a VIA layout definition.").to_string())?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn save_via_definition(
    config: Option<std::path::PathBuf>,
    vendor_id: u16,
    product_id: u16,
    text: Option<&str>,
) -> Result<(), String> {
    let failed = || crate::i18n::t("Couldn't change the saved layout definition.").to_string();
    let path = config.map(|root| via_definition_path(&root, vendor_id, product_id)).ok_or_else(failed)?;
    let Some(text) = text else {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed()),
            _ => Ok(()),
        };
    };
    let id = served_via_definition(text)
        .and_then(|v| v.get("vendorProductId")?.as_u64())
        .ok_or_else(|| crate::i18n::t("That file is not a VIA layout definition.").to_string())?;
    let board = u64::from(vendor_id) * 65536 + u64::from(product_id);
    if id != board {
        let hex = |id: u64| format!("{:04X}:{:04X}", id >> 16, id & 0xffff);
        return Err(crate::i18n::t("This file is for {}, not this keyboard ({}).")
            .replacen("{}", &hex(id), 1)
            .replacen("{}", &hex(board), 1));
    }
    let temp = path.with_extension("json.tmp");
    let _ = path.parent().map(std::fs::create_dir_all);
    if std::fs::write(&temp, text).and_then(|_| std::fs::rename(&temp, &path)).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(failed());
    }
    Ok(())
}

fn served_via_definition(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(|v| v.get("matrix").is_some_and(Value::is_object) && v.get("layouts").is_some_and(Value::is_object))
}

fn via_definition(
    config: Option<std::path::PathBuf>,
    vendor_id: u16,
    product_id: u16,
    download: impl FnOnce(u16, u16) -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    match config.and_then(|root| std::fs::read_to_string(via_definition_path(&root, vendor_id, product_id)).ok()) {
        Some(text) => Ok(Some(text)),
        None => download(vendor_id, product_id),
    }
}

fn download_via_definition(vendor_id: u16, product_id: u16) -> Result<Option<String>, String> {
    let id = vendor_id as u32 * 65536 + product_id as u32;
    let cache = dirs::cache_dir().map(|d| via_definition_path(&d, vendor_id, product_id));
    // Check the disk cache first so already-known keyboards never block on
    // up to two 8-second network requests.
    if let Some(text) = cache.as_ref().and_then(|c| std::fs::read_to_string(c).ok()) {
        if served_via_definition(&text).is_some() {
            return Ok(Some(text));
        }
    }
    let mut reached = false;
    for version in ["v3", "v2"] {
        let output = crate::proc::quiet(
            std::process::Command::new("curl")
                .args(["-sSL", "--fail", "-m", "8"])
                .arg(format!("https://usevia.app/definitions/{version}/{id}.json"))
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null()),
        )
        .output();
        let Ok(output) = output else {
            continue;
        };
        if output.status.code() == Some(22) {
            reached = true;
        }
        if !output.status.success() {
            continue;
        }
        reached = true;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if served_via_definition(&text).is_some() {
            if let Some(cache) = &cache {
                let _ = cache.parent().map(std::fs::create_dir_all);
                let _ = std::fs::write(cache, &text);
            }
            return Ok(Some(text));
        }
    }
    if reached {
        Ok(None)
    } else {
        Err("Couldn't download this keyboard's layout from usevia.app.".to_string())
    }
}

mod erased {
    pub trait Ser {
        fn to_json(&self) -> Result<String, String>;
    }
    impl<T: serde::Serialize> Ser for T {
        fn to_json(&self) -> Result<String, String> {
            serde_json::to_string(self).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_input_listeners_filter_before_queueing() {
        let mut listeners = vec![("mouse".into(), "hidpp".into()), ("receiver".into(), "razer-dpi".into())];
        let report = |key: &str, report_id, data| core::HidInputReportPayload {
            key: key.into(), report_id, data,
        };
        assert!(!accepts_input(&[], &report("mouse", 0x10, vec![])));
        assert!(!accepts_input(&listeners, &report("other", 0x10, vec![])));
        assert!(!accepts_input(&listeners, &report("mouse", 1, vec![])));
        assert!(accepts_input(&listeners, &report("mouse", 0x10, vec![])));
        assert!(accepts_input(&listeners, &report("mouse", 0x11, vec![])));
        assert!(accepts_input(&listeners, &report("receiver", 5, vec![])));
        assert!(!accepts_input(&listeners, &report("receiver", 0, vec![5])));
        assert!(!accepts_input(&listeners, &report("receiver", 0, vec![1])));
        assert!(!accepts_input(&listeners, &report("receiver", 1, vec![5])));
        listeners.push(("receiver".into(), "all".into()));
        assert!(accepts_input(&listeners, &report("receiver", 0, vec![1])));
    }

    fn dpi_change(key: &str, dpi: u32) -> DpiChange {
        DpiChange { key: key.into(), stage: None, dpi: Some(dpi), dpi_y: None }
    }

    #[test]
    fn dpi_changes_wait_for_the_app_and_only_newer_ones_replace_them() {
        let changes = DpiChanges::default();
        for dpi in 1..=1000 {
            changes.push(dpi_change("a", dpi));
            changes.push(dpi_change("b", dpi + 1));
        }
        assert_eq!(futures::executor::block_on(changes.next()), [dpi_change("a", 1000), dpi_change("b", 1001)]);
        assert!(changes.next().now_or_never().is_none());

        let changes = Arc::new(changes);
        let reader = changes.clone();
        let (seen_tx, seen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let _ = seen_tx.send(futures::executor::block_on(reader.next()));
            }
        });
        for dpi in [400, 800] {
            std::thread::sleep(Duration::from_millis(50));
            changes.push(dpi_change("a", dpi));
            assert_eq!(seen.recv_timeout(Duration::from_secs(5)).unwrap(), [dpi_change("a", dpi)]);
        }
    }

    #[test]
    fn a_dpi_change_from_the_script_leaves_the_engine_idle_for_its_clean_up() {
        futures::executor::block_on(async {
            let rt = AsyncRuntime::new().unwrap();
            let ctx = AsyncContext::full(&rt).await.unwrap();
            let changes = Arc::new(DpiChanges::default());
            ctx.with(|ctx| {
                install_host(&ctx, Default::default(), Default::default(), Arc::new(|_| {}), Default::default(), changes.clone())?;
                ctx.eval::<(), _>(BUNDLE)?;
                ctx.eval::<(), _>(r#"__host.dpiChanged('{"key":"a","stage":1,"dpi":800,"dpiY":900}'); __host.dpiChanged('{}')"#)
            })
            .await
            .unwrap();
            let change = DpiChange { key: "a".into(), stage: Some(1), dpi: Some(800), dpi_y: Some(900) };
            assert_eq!(changes.next().await, [change]);
            futures::select! {
                () = rt.idle().fuse() => {}
                () = futures_timer::Delay::new(Duration::from_secs(10)).fuse() => panic!("the script engine never gets idle"),
            }
        });
    }

    #[test]
    fn a_scan_can_ask_which_connections_ended() {
        let sink: core::ReportSink = Arc::new(|_| {});
        assert_eq!(dispatch(&Default::default(), &Default::default(), &sink, "hid_take_ended", "{}"), Ok("[]".to_string()));
    }

    #[test]
    fn dpi_snaps_onto_a_segmented_grid() {
        let options: Vec<f64> = (1..1000).map(|n| f64::from(n) * 10.0).chain((0..400).map(|n| 10_000.0 + f64::from(n) * 50.0)).collect();
        let bounds = DpiBounds { min: 10.0, max: 29_950.0, step: 10.0, options };
        assert_eq!(bounds.snap(10_010.0, None), Some(10_000.0));
        assert_eq!(bounds.snap(10_030.0, None), Some(10_050.0));
        assert_eq!(bounds.snap(10_010.0, Some(10_000.0)), Some(10_050.0));
        assert_eq!(bounds.snap(10_040.0, Some(10_050.0)), Some(10_000.0));
        assert_eq!(bounds.snap(9_990.0, Some(9_980.0)), Some(9_990.0));
        assert_eq!(bounds.snap(29_960.0, Some(29_950.0)), Some(29_950.0));
        assert_eq!(DpiBounds { options: Vec::new(), ..bounds }.snap(800.0, None), None);
        let sparse = DpiBounds { min: 400.0, max: 1600.0, step: 400.0, options: vec![400.0, 800.0, 1200.0, 1600.0] };
        assert_eq!(sparse.snap(1050.0, Some(1100.0)), Some(800.0));
        assert_eq!(sparse.snap(950.0, Some(900.0)), Some(1200.0));
    }

    #[test]
    fn dpi_nudges_to_the_adjacent_option() {
        let sparse = DpiBounds { min: 400.0, max: 1600.0, step: 400.0, options: vec![400.0, 800.0, 1200.0, 1600.0] };
        assert_eq!(sparse.nudge(650.0, 400.0), 800.0);
        assert_eq!(sparse.nudge(650.0, -400.0), 400.0);
        assert_eq!(sparse.nudge(800.0, 400.0), 1200.0);
        assert_eq!(sparse.nudge(1600.0, 400.0), 1600.0);
        assert_eq!(sparse.nudge(400.0, -400.0), 400.0);
        assert_eq!(sparse.nudge(100.0, -50.0), 100.0);
        assert_eq!(sparse.nudge(2000.0, 400.0), 2000.0);
        assert_eq!(sparse.nudge(100.0, 50.0), 400.0);
        assert_eq!(sparse.nudge(2000.0, -400.0), 1600.0);
        assert_eq!(DpiBounds { options: Vec::new(), ..sparse }.nudge(650.0, 400.0), 1050.0);
        let dense = DpiBounds { min: 100.0, max: 30_000.0, step: 50.0, options: (100..=30_000).map(f64::from).collect() };
        assert_eq!(dense.nudge(800.0, 50.0), 850.0);
        assert_eq!(dense.nudge(800.0, -50.0), 750.0);
        assert_eq!(dense.nudge(29_990.0, 50.0), 30_000.0);
    }

    #[test]
    fn validates_downloaded_images_with_part_extension() {
        let dir = std::env::temp_dir().join(format!("openmouse-art-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("razer-viper-v4-pro.png.part");
        let bad = dir.join("not-an-image.png.part");
        // Write a tiny valid 1x1 PNG into a `.part` path.
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]))
            .save_with_format(&good, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&bad, b"<html>404 Not Found</html>").unwrap();
        assert!(is_valid_image(&good));
        assert!(!is_valid_image(&bad));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn via_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("openmouse-via-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn a_saved_via_definition_comes_before_the_download() {
        let root = via_root("order");
        let downloaded = |_, _| Ok(Some("downloaded".to_string()));
        assert_eq!(via_definition(Some(root.clone()), 0x320f, 0x5055, downloaded), Ok(Some("downloaded".to_string())));
        assert_eq!(via_definition(None, 0x320f, 0x5055, downloaded), Ok(Some("downloaded".to_string())));
        let path = via_definition_path(&root, 0x320f, 0x5055);
        assert!(path.ends_with(format!("via-definitions/{}.json", 0x320f_5055)));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "saved").unwrap();
        assert_eq!(via_definition(Some(root.clone()), 0x320f, 0x5055, |_, _| panic!("downloaded")), Ok(Some("saved".to_string())));
        assert_eq!(via_definition(Some(root.clone()), 0x320f, 0x5088, downloaded), Ok(Some("downloaded".to_string())));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_via_definition_is_saved_only_for_its_own_board() {
        let root = via_root("save");
        let wired = serde_json::json!({ "vendorProductId": 0x320f_5055, "matrix": { "rows": 8, "cols": 16 }, "layouts": { "keys": [] } }).to_string();
        let error = save_via_definition(Some(root.clone()), 0x320f, 0x5088, Some(&wired)).unwrap_err();
        assert!(error.contains("320F:5055") && error.contains("320F:5088"), "{error}");
        assert!(save_via_definition(Some(root.clone()), 0x320f, 0x5055, Some("{\"name\": \"Crush 80\"}")).is_err());
        assert!(save_via_definition(None, 0x320f, 0x5055, Some(&wired)).is_err());
        assert!(!root.exists());
        save_via_definition(Some(root.clone()), 0x320f, 0x5055, Some(&wired)).unwrap();
        assert_eq!(std::fs::read_to_string(via_definition_path(&root, 0x320f, 0x5055)).unwrap(), wired);
        save_via_definition(Some(root.clone()), 0x320f, 0x5055, None).unwrap();
        assert!(!via_definition_path(&root, 0x320f, 0x5055).exists());
        save_via_definition(Some(root.clone()), 0x320f, 0x5055, None).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_via_definition_file_over_the_limit_is_refused() {
        let root = via_root("read");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("definition.json");
        std::fs::write(&file, "\u{feff}{\"name\": \"Crush 80\"}").unwrap();
        assert_eq!(read_via_definition_file(&file).unwrap(), "{\"name\": \"Crush 80\"}");
        std::fs::write(&file, vec![b' '; VIA_DEFINITION_LIMIT as usize]).unwrap();
        assert!(read_via_definition_file(&file).is_ok());
        std::fs::write(&file, vec![b' '; VIA_DEFINITION_LIMIT as usize + 1]).unwrap();
        assert!(read_via_definition_file(&file).is_err());
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_via_definition_file(&file).is_err());
        assert!(read_via_definition_file(&root.join("missing.json")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
