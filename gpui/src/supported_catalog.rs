//! The Supported devices catalog: which mice, keyboards and other device types
//! OpenMouse works with, for the Supported devices page.
//!
//! Same shape as `credits.rs`: a bundled copy of `public/supported-devices.json`
//! so the page works offline, refreshed once per session from the landing
//! page's own data files on GitHub and cached when the download is valid.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const BUNDLED: &str = include_str!("../../public/supported-devices.json");
/// The tables behind openmouse.app/supported.
// shortcut: reads TypeScript source text, so a format change there falls back to the cached list; switch to a JSON export if one is published.
const MICE_TS: &str =
    "https://raw.githubusercontent.com/OpenMouse-Project/openmouse-landing-page/refs/heads/main/src/data/supported-mice.ts";
const KEYBOARDS_TS: &str =
    "https://raw.githubusercontent.com/OpenMouse-Project/openmouse-landing-page/refs/heads/main/src/data/supported-keyboards.ts";
const VIA_KEYBOARDS_TS: &str =
    "https://raw.githubusercontent.com/OpenMouse-Project/openmouse-landing-page/refs/heads/main/src/data/supported-via-keyboards.ts";
/// The format of the bundled and cached JSON; a copy with another version is ignored.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Catalog {
    #[serde(default)]
    pub version: u32,
    /// The switch on the page, in this order.
    #[serde(default)]
    pub types: Vec<Kind>,
    /// Grouped by brand (see [`parse`]); unknown fields such as `pids` are ignored.
    #[serde(default)]
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Kind {
    /// e.g. `mouse`, `keyboard`.
    pub id: String,
    /// e.g. `Mice`, `Keyboards`.
    pub label: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Device {
    #[serde(rename = "type")]
    pub kind: String,
    pub brand: String,
    pub model: String,
    /// `supported` (confirmed on hardware) or `likely` (driver not yet tried on hardware).
    pub status: String,
    /// Precomputed lowercase `"{brand} {model}"` for zero-allocation search filtering.
    #[serde(skip)]
    pub search_text: String,
}

impl Device {
    pub fn confirmed(&self) -> bool {
        self.status == "supported"
    }

    /// Has a brand and model and a status the page lists.
    fn showable(&self) -> bool {
        !self.brand.trim().is_empty() && !self.model.trim().is_empty() && matches!(self.status.as_str(), "supported" | "likely")
    }
}

/// Parses and checks a JSON catalog (see [`checked`]).
fn parse(text: &str) -> Option<Catalog> {
    checked(serde_json::from_str(text).ok()?)
}

/// A downloaded copy is untrusted, so rows the page cannot show are dropped,
/// and a copy left with nothing to show is refused.
fn checked(mut catalog: Catalog) -> Option<Catalog> {
    if catalog.version != VERSION {
        return None;
    }
    let known: Vec<String> = catalog.types.iter().map(|k| k.id.clone()).collect();
    catalog.devices.retain(|d| known.contains(&d.kind) && d.showable());
    let devices = &catalog.devices;
    catalog.types.retain(|k| !k.label.trim().is_empty() && devices.iter().any(|d| d.kind == k.id));
    if catalog.types.is_empty() {
        return None;
    }
    // The page groups consecutive rows by brand, so each brand of a type must
    // sit together; types keep their own first-seen brand order.
    let mut group_order: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    for d in &mut catalog.devices {
        d.search_text = format!("{} {}", d.brand, d.model).to_lowercase();
        let next = group_order.len();
        group_order.entry((d.kind.clone(), d.brand.clone())).or_insert(next);
    }
    catalog
        .devices
        .sort_by_cached_key(|d| group_order.get(&(d.kind.clone(), d.brand.clone())).copied().unwrap_or(usize::MAX));
    Some(catalog)
}

fn cache_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("openmouse").join("supported-devices.json"))
}

/// The best local copy: the cached download if it is still valid, else the bundled one.
pub fn load() -> Catalog {
    cache_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| parse(&text))
        .or_else(|| parse(BUNDLED))
        .unwrap_or_default()
}

/// Downloads the catalog (blocking: run it off the UI thread) and caches it.
/// `Some` only when a valid copy arrived.
pub fn fetch_remote() -> Option<Catalog> {
    // All files or none: a partial set would drop models from the page.
    let catalog = landing_catalog(&download(MICE_TS)?, &download(KEYBOARDS_TS)?, &download(VIA_KEYBOARDS_TS)?)?;
    if let (Some(path), Ok(text)) = (cache_path(), serde_json::to_string(&catalog)) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, text);
    }
    Some(catalog)
}

fn download(url: &str) -> Option<String> {
    let output = crate::proc::quiet(
        std::process::Command::new("curl")
            .args(["-sSfL", "-m", "10", "--max-filesize", "4000000"])
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()),
    )
    .output()
    .ok()?;
    output.status.success().then_some(())?;
    String::from_utf8(output.stdout).ok()
}

/// A catalog from the landing page's `supported-mice.ts`, `supported-keyboards.ts`
/// (its curated list) and `supported-via-keyboards.ts`.
fn landing_catalog(mice: &str, keyboards: &str, via_keyboards: &str) -> Option<Catalog> {
    let kind = |id: &str, label: &str| Kind { id: id.into(), label: label.into() };
    let devices = |kind: &str, rows: Vec<(String, String, String)>| {
        rows.into_iter().map(|(brand, model, status)| Device { kind: kind.into(), brand, model, status, search_text: String::new() }).collect::<Vec<_>>()
    };
    let sources =
        [devices("mouse", ts_rows(mice)), devices("keyboard", ts_rows(keyboards)), devices("keyboard", via_rows(via_keyboards))];
    // Each file must give at least one listable device on its own: one that changed
    // format, was not the file, or lost every row to validation (renamed statuses,
    // say) would otherwise cache a list missing that file's models.
    if !sources.iter().all(|rows| rows.iter().any(Device::showable)) {
        return None;
    }
    checked(Catalog {
        version: VERSION,
        types: vec![kind("mouse", "Mice"), kind("keyboard", "Keyboards")],
        devices: sources.concat(),
    })
}

/// The `["brand", "model", pid…]` rows of `supported-via-keyboards.ts`, which
/// the landing page marks supported (they work with VIA-enabled firmware).
fn via_rows(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|line| {
            let (brand, after) = ts_string(line.trim_start().strip_prefix('[')?)?;
            let (model, _) = ts_string(after.trim_start().strip_prefix(',')?)?;
            Some((brand, model, "supported".to_string()))
        })
        .collect()
}

/// The `{ brand: "…", model: "…", status: "…"` rows of a landing-page data file.
/// Anything else that mentions `brand:` (a type declaration, say) is skipped.
fn ts_rows(text: &str) -> Vec<(String, String, String)> {
    let mut rows = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("brand:") {
        rest = &rest[at..];
        let row = (|| {
            let (brand, after) = ts_field(rest, "brand:")?;
            let (model, after) = ts_field(after.trim_start().strip_prefix(',')?, "model:")?;
            let (status, _) = ts_field(after.trim_start().strip_prefix(',')?, "status:")?;
            Some((brand, model, status))
        })();
        rows.extend(row);
        rest = &rest["brand:".len()..];
    }
    rows
}

/// `key` followed by a double-quoted string: the string and the text after it.
fn ts_field<'a>(text: &'a str, key: &str) -> Option<(String, &'a str)> {
    ts_string(text.trim_start().strip_prefix(key)?)
}

/// A double-quoted string at the start of `text`: the string and the text after it.
fn ts_string(text: &str) -> Option<(String, &str)> {
    let body = text.trim_start().strip_prefix('"')?;
    let mut value = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((value, &body[i + 1..])),
            '\\' => value.push(chars.next()?.1),
            '\n' => return None,
            c => value.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_parses_with_mice_and_keyboards() {
        let catalog = parse(BUNDLED).expect("valid public/supported-devices.json");
        let ids: Vec<&str> = catalog.types.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(ids, ["mouse", "keyboard"]);
        assert!(catalog.devices.iter().any(|d| d.kind == "mouse"));
        assert!(catalog.devices.iter().any(|d| d.kind == "keyboard"));
    }

    #[test]
    fn bundled_catalog_lists_the_atk_a9_plus_2_0_as_supported() {
        // Mirrors the landing page row (openmouse-landing-page #89): the
        // BITMOUSE driver in @openmouse/protocol covers 373b:1263/373b:1216.
        let catalog = parse(BUNDLED).expect("valid public/supported-devices.json");
        let row = catalog
            .devices
            .iter()
            .find(|d| d.brand == "ATK" && d.model == "A9 Plus 2.0+")
            .expect("A9 Plus 2.0+ row present");
        assert_eq!(row.kind, "mouse");
        assert!(row.confirmed(), "A9 Plus 2.0+ is supported, not likely");
    }

    #[test]
    fn each_brand_sits_together() {
        let text = r#"{"version":1,"types":[{"id":"mouse","label":"Mice"}],"devices":[
            {"type":"mouse","brand":"A","model":"1","status":"supported"},
            {"type":"mouse","brand":"B","model":"2","status":"supported"},
            {"type":"mouse","brand":"A","model":"3","status":"likely"}]}"#;
        let brands: Vec<String> = parse(text).unwrap().devices.into_iter().map(|d| d.brand).collect();
        assert_eq!(brands, ["A", "A", "B"]);
    }

    #[test]
    fn untrusted_rows_are_dropped_and_empty_copies_refused() {
        let text = r#"{"version":1,"types":[{"id":"mouse","label":"Mice"},{"id":"pad","label":"Pads"}],"devices":[
            {"type":"mouse","brand":"A","model":"ok","status":"supported"},
            {"type":"mouse","brand":" ","model":"no brand","status":"supported"},
            {"type":"mouse","brand":"A","model":"pending","status":"pending"},
            {"type":"tablet","brand":"A","model":"unknown type","status":"supported"}]}"#;
        let catalog = parse(text).unwrap();
        assert_eq!(catalog.devices.len(), 1);
        assert_eq!(catalog.types.len(), 1, "a type with no devices is hidden");
        assert!(parse(r#"{"version":1,"types":[],"devices":[]}"#).is_none());
        assert!(parse(r#"{"version":2,"types":[{"id":"mouse","label":"Mice"}],"devices":[]}"#).is_none());
        assert!(parse("<!doctype html>").is_none(), "the site's HTML fallback is not a catalog");
    }

    #[test]
    fn landing_page_rows_are_read_from_the_typescript() {
        let mice = r#"
export interface Mouse {
  brand: string;
  model: string;
}
export const MICE: Mouse[] = [
  { brand: "Logitech", model: "G502 (all variants)",    status: "supported", req: 77,
    pids: [0xc07d], note: "Wired" },
  { brand: "Razer", model: "Viper \"V3\"", status: "likely", req: 0, note: "" },
  { brand: "Zowie", model: "EC1-CW", status: "pending", req: 3, note: "" },
  { brand: "Broken", model: "no status", req: 1 },
];"#;
        let keyboards = r#"const CURATED: Keyboard[] = [
  { brand: "Wooting", model: "80HE", status: "supported", req: 0,
    note: "x" },
];"#;
        let rows = ts_rows(mice);
        assert_eq!(rows.len(), 3, "the interface and the row without a status are skipped");
        assert_eq!(rows[1], ("Razer".into(), "Viper \"V3\"".into(), "likely".into()));

        let via = r#"const ROWS: ReadonlyArray<readonly [string, string, ...number[]]> = [
  ["1upkeyboards", "pi60", 0x5604],
  ["Wooting", "60HE (VIA)"],
];
export const VIA_KEYBOARDS: Keyboard[] = ROWS.map(([brand, model, ...pids]) => ({"#;
        assert_eq!(via_rows(via).len(), 2, "the type annotation line is not a row");

        let catalog = landing_catalog(mice, keyboards, via).unwrap();
        let shown: Vec<(&str, &str)> = catalog.devices.iter().map(|d| (d.kind.as_str(), d.model.as_str())).collect();
        assert_eq!(
            shown,
            [
                ("mouse", "G502 (all variants)"),
                ("mouse", "Viper \"V3\""),
                ("keyboard", "80HE"),
                ("keyboard", "60HE (VIA)"), // grouped with the curated Wooting
                ("keyboard", "pi60"),
            ]
        );
        assert!(landing_catalog("<!doctype html>", "404: Not Found", "").is_none());
        // One unreadable file refuses the whole refresh, even though the others parse.
        assert!(landing_catalog(mice, keyboards, "<!doctype html>").is_none());
        assert!(landing_catalog(mice, "", via).is_none());
        assert!(landing_catalog("", keyboards, via).is_none());
        let renamed = r#"{ brand: "Logitech", model: "G502", status: "verified", req: 1 },"#;
        assert!(landing_catalog(renamed, keyboards, via).is_none(), "mice that all fail validation empty the Mice tab");
        let renamed_keyboards = r#"{ brand: "Wooting", model: "80HE", status: "verified", req: 0 },"#;
        assert!(
            landing_catalog(mice, renamed_keyboards, via).is_none(),
            "VIA rows alone must not hide that every curated keyboard was dropped"
        );
    }
}
