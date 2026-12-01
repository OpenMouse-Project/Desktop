//! goxlr-utility's live device picture: its SVG (MIT, see assets/goxlr) with
//! the lights, faders and labels painted from the mixer status, the same way
//! the utility's visualiser does it.

use super::*;
use openmouse_goxlr::xmltree::{Element, EmitterConfig, XMLNode};

const FULL_SVG: &str = include_str!("../../../assets/goxlr/goxlr.svg");
const MINI_SVG: &str = include_str!("../../../assets/goxlr/goxlr-mini.svg");

/// The plate colours the utility uses for the black and white models.
struct Plate {
    back: [&'static str; 5],
    base: [&'static str; 3],
    enc_base: [&'static str; 3],
    enc: [&'static str; 3],
    enc_top: [&'static str; 2],
    circle: &'static str,
    button: &'static str,
    overlay: &'static str,
}

const BLACK: Plate = Plate {
    back: ["#282828", "#222222", "#040404", "#040404", "#040404"],
    base: ["#1d1d1d", "#1d1d1d", "#212121"],
    enc_base: ["#373737", "#282828", "#1d1d1d"],
    enc: ["#393939", "#242424", "#181818"],
    enc_top: ["#2e2e2e", "#303030"],
    circle: "#000",
    button: "#000000",
    overlay: "rgba(255, 255, 255, .15)",
};
const WHITE: Plate = Plate {
    back: ["#9F9F9F", "#9D9D9D", "#707070", "#555555", "#555555"],
    base: ["#F1F1F1", "#DFDFDF", "#BABABA"],
    enc_base: ["transparent", "transparent", "transparent"],
    enc: ["#C9C9C9", "#EBEBEB", "#ECECEC"],
    enc_top: ["#ECECEC", "#ECECEC"],
    circle: "#ADADAD",
    button: "#F7F7F7",
    overlay: "rgba(0, 0, 0, .1)",
};
const WHITE_TEXT: &str = "#3D3D3D";
const LOGO_GREY: &str = "#7B7B7B";

/// What the page has selected, outlined on the picture as in the utility.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Highlight {
    Channel(usize),
    Cough,
    Preset(usize),
    Bank(char),
}

/// A part of the picture that answers clicks, as the utility's `.capture` layer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Area {
    Cough,
    Channel(usize),
    Preset(usize),
    Bank(char),
    /// The effects or sampler panel outside a preset or bank button.
    Effects,
    Sampler,
}

/// Where each area sits, in the picture's own units.
pub(super) struct Areas {
    pub size: (f32, f32),
    regions: Vec<(Area, [f32; 4])>,
    /// Each fader knob's centre at volume 0 (picture units, by fader 1 to 4).
    knob_base: [Option<f32>; 4],
}

/// How far a knob travels from volume 0 to 255, in picture units (the
/// utility's 110 pt).
const KNOB_TRAVEL: f32 = 110.0 * 4.0 / 3.0;

impl Areas {
    /// The volume a fader knob dragged to `y` (picture units) stands for.
    pub fn volume_at(&self, fader: usize, y: f32) -> Option<u8> {
        let base = self.knob_base.get(fader.checked_sub(1)?).copied().flatten()?;
        Some(((base - y) / KNOB_TRAVEL * 255.0).round().clamp(0.0, 255.0) as u8)
    }

    /// The area at `x, y` (picture units): buttons before the panels behind them.
    pub fn at(&self, x: f32, y: f32) -> Option<Area> {
        let inside = |r: &[f32; 4]| x >= r[0] && y >= r[1] && x <= r[0] + r[2] && y <= r[1] + r[3];
        let mut found = None;
        for (area, rect) in &self.regions {
            if inside(rect) {
                if !matches!(area, Area::Effects | Area::Sampler) {
                    return Some(*area);
                }
                found = Some(*area);
            }
        }
        found
    }
}

/// Measures the capture layer once per model (it never moves).
pub(super) fn areas(mini: bool) -> &'static Areas {
    static FULL: std::sync::OnceLock<Areas> = std::sync::OnceLock::new();
    static MINI: std::sync::OnceLock<Areas> = std::sync::OnceLock::new();
    (if mini { &MINI } else { &FULL }).get_or_init(|| measure(if mini { MINI_SVG } else { FULL_SVG }))
}

fn measure(source: &str) -> Areas {
    let empty = Areas { size: (1.0, 1.0), regions: Vec::new(), knob_base: [None; 4] };
    let Ok(mut root) = Element::parse(source.as_bytes()) else { return empty };
    // Give every capture shape a unique id and a visible fill, so usvg keeps it.
    let mut wanted: Vec<(String, Area)> = Vec::new();
    fn tag(element: &mut Element, group: &str, in_capture: bool, channel: Option<usize>, wanted: &mut Vec<(String, Area)>) {
        let class = element.attributes.get("class").cloned().unwrap_or_default();
        let own_id = element.attributes.get("id").cloned().unwrap_or_default();
        let channel = if !in_capture && group == "mixer" { own_id.strip_prefix("Channel").and_then(|n| n.parse().ok()).or(channel) } else { channel };
        if let (false, "Fader", Some(n)) = (in_capture, own_id.as_str(), channel) {
            element.attributes.insert("id".into(), format!("fader-knob-{n}"));
        }
        let in_capture = in_capture || class == "capture";
        let group = if matches!(class.as_str(), "mixer" | "effects" | "sampler") { class.clone() } else { group.to_string() };
        if in_capture && matches!(element.name.as_str(), "rect" | "path") {
            let id = element.attributes.get("id").cloned().unwrap_or_default();
            let area = match (group.as_str(), id.as_str()) {
                (_, "Cough") => Some(Area::Cough),
                ("mixer", id) => id.strip_prefix("Channel").and_then(|n| n.parse().ok()).map(Area::Channel),
                ("effects", "") => Some(Area::Effects),
                ("effects", id) => id.strip_prefix("Preset").and_then(|n| n.parse().ok()).map(Area::Preset),
                ("sampler", "") => Some(Area::Sampler),
                ("sampler", id) => id.strip_prefix("Bank").and_then(|b| b.chars().next()).map(Area::Bank),
                _ => None,
            };
            if let Some(area) = area {
                let unique = format!("capture-area-{}", wanted.len());
                element.attributes.insert("id".into(), unique.clone());
                element.attributes.insert("fill".into(), "#000".into());
                wanted.push((unique, area));
            }
        }
        for child in element.children.iter_mut() {
            if let XMLNode::Element(child) = child {
                tag(child, &group, in_capture, channel, wanted);
            }
        }
    }
    tag(&mut root, "", false, None, &mut wanted);
    let mut bytes = Vec::new();
    if root.write_with_config(&mut bytes, EmitterConfig::new().write_document_declaration(false)).is_err() {
        return empty;
    }
    let Ok(tree) = usvg::Tree::from_data(&bytes, &usvg::Options::default()) else { return empty };
    let regions = wanted
        .into_iter()
        .filter_map(|(id, area)| {
            let bounds = tree.node_by_id(&id)?.abs_bounding_box();
            Some((area, [bounds.x(), bounds.y(), bounds.width(), bounds.height()]))
        })
        .collect();
    let knob_base = [1, 2, 3, 4].map(|n| {
        let bounds = tree.node_by_id(&format!("fader-knob-{n}"))?.abs_bounding_box();
        Some(bounds.y() + bounds.height() / 2.0)
    });
    Areas { size: (tree.size().width(), tree.size().height()), regions, knob_base }
}

/// What a click or hover on `area` points at, as a highlight.
pub(super) fn highlight_of(area: Area, mixer: &MixerStatus) -> Option<Highlight> {
    match area {
        Area::Cough => Some(Highlight::Cough),
        Area::Channel(n) => Some(Highlight::Channel(n)),
        Area::Preset(n) => Some(Highlight::Preset(n)),
        Area::Bank(b) => Some(Highlight::Bank(b)),
        Area::Effects => mixer.effects.as_ref().map(|e| Highlight::Preset(index_of(e.active_preset) + 1)),
        Area::Sampler => mixer.sampler.as_ref().and_then(|s| s.active_bank.to_string().chars().next()).map(Highlight::Bank),
    }
}

/// Whether anything on this mixer blinks (muted to all, recording, clear held).
pub(super) fn blinks(mixer: &MixerStatus) -> bool {
    mixer.cough_button.state == MuteState::MutedToAll
        || FaderName::iter().any(|f| mixer.fader_status[f].mute_state == MuteState::MutedToAll)
        || mixer.sampler.as_ref().is_some_and(|s| {
            s.clear_active || s.banks.get(&s.active_bank).is_some_and(|b| b.values().any(|pad| pad.is_recording))
        })
}

/// Standard base64, for embedding scribble icons in the picture.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn icon_data(name: &str) -> Option<String> {
    let path = openmouse_goxlr::files::icon_path(name)?;
    let bytes = std::fs::read(&path).ok()?;
    let kind = match path.extension().and_then(|e| e.to_str()) {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        _ => "image/jpeg",
    };
    Some(format!("data:{kind};base64,{}", base64(&bytes)))
}

// ---- A small CSS selector matcher (descendant, child, tag, #id, .class,
// :nth-child, *), enough for the utility's own selectors. -------------------

#[derive(Clone, Default)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    class: Option<String>,
    nth: Option<usize>,
    not_nth: Option<usize>,
}

struct Selector {
    /// Right to left: each compound and whether it must be the direct parent.
    parts: Vec<(Compound, bool)>,
}

fn parse(selector: &str) -> Selector {
    let mut parts = Vec::new();
    let mut child = false;
    for token in selector.replace('>', " > ").split_whitespace() {
        if token == ">" {
            child = true;
            continue;
        }
        let mut compound = Compound::default();
        let mut rest = token;
        if let Some(inner) = rest.strip_prefix(":not(:nth-child(").and_then(|r| r.strip_suffix("))")) {
            compound.not_nth = inner.parse().ok();
            rest = "";
        }
        if let Some(at) = rest.find(":nth-child(") {
            compound.nth = rest[at + 11..].trim_end_matches(')').parse().ok();
            rest = &rest[..at];
        }
        let chars = rest.char_indices();
        let mut start = 0;
        let mut kind = ' ';
        let push = |kind: char, text: &str, c: &mut Compound| match kind {
            '#' => c.id = Some(text.to_string()),
            '.' => c.class = Some(text.to_string()),
            _ if !text.is_empty() && text != "*" => c.tag = Some(text.to_string()),
            _ => {}
        };
        for (i, ch) in chars {
            if ch == '#' || ch == '.' {
                push(kind, &rest[start..i], &mut compound);
                kind = ch;
                start = i + 1;
            }
        }
        push(kind, &rest[start..], &mut compound);
        parts.push((compound, child));
        child = false;
    }
    // Stored right to left; the flag says the part to its left is its parent.
    let mut out: Vec<(Compound, bool)> = Vec::new();
    for i in (0..parts.len()).rev() {
        let parent_is_direct = parts.get(i).map(|p| p.1).unwrap_or(false);
        out.push((parts[i].0.clone(), parent_is_direct));
    }
    Selector { parts: out }
}

#[derive(Clone)]
struct Info {
    tag: String,
    id: Option<String>,
    classes: Vec<String>,
    index: usize,
}

fn compound_matches(c: &Compound, info: &Info) -> bool {
    c.tag.as_ref().is_none_or(|t| *t == info.tag)
        && c.id.as_ref().is_none_or(|id| info.id.as_ref() == Some(id))
        && c.class.as_ref().is_none_or(|class| info.classes.iter().any(|k| k == class))
        && c.nth.is_none_or(|n| n == info.index)
        && c.not_nth.is_none_or(|n| n != info.index)
}

/// Whether `parts[from..]` matches the element `path[at]` and its ancestors.
fn matches_at(parts: &[(Compound, bool)], path: &[Info], at: usize) -> bool {
    let Some(((compound, direct), rest)) = parts.split_first() else { return true };
    if !compound_matches(compound, &path[at]) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    if *direct {
        at > 0 && matches_at(rest, path, at - 1)
    } else {
        (0..at).rev().any(|up| matches_at(rest, path, up))
    }
}

enum Op {
    Color(String),
    Fill(String),
    Stroke(String),
    StopColor(String),
    Opacity(f32),
    Transform(String),
    /// Rotate about the element's first circle.
    Rotate(f32),
    Text(String),
    Href(String),
}

struct Painter {
    rules: Vec<(Selector, Op)>,
}

impl Painter {
    fn set(&mut self, selector: &str, op: Op) {
        // A comma list is several selectors.
        for one in selector.split(',') {
            let op = match &op {
                Op::Color(v) => Op::Color(v.clone()),
                Op::Fill(v) => Op::Fill(v.clone()),
                Op::Stroke(v) => Op::Stroke(v.clone()),
                Op::StopColor(v) => Op::StopColor(v.clone()),
                Op::Opacity(v) => Op::Opacity(*v),
                Op::Transform(v) => Op::Transform(v.clone()),
                Op::Rotate(v) => Op::Rotate(*v),
                Op::Text(v) => Op::Text(v.clone()),
                Op::Href(v) => Op::Href(v.clone()),
            };
            self.rules.push((parse(one.trim()), op));
        }
    }

    fn apply(&self, element: &mut Element, path: &mut Vec<Info>) {
        let at = path.len() - 1;
        for (selector, op) in &self.rules {
            if !matches_at(&selector.parts, path, at) {
                continue;
            }
            let attrs = &mut element.attributes;
            match op {
                Op::Color(v) => {
                    attrs.insert("color".into(), v.clone());
                }
                Op::Fill(v) => {
                    attrs.insert("fill".into(), v.clone());
                }
                Op::Stroke(v) => {
                    attrs.insert("stroke".into(), v.clone());
                }
                Op::StopColor(v) => {
                    attrs.insert("stop-color".into(), v.clone());
                }
                Op::Opacity(v) => {
                    attrs.insert("opacity".into(), v.to_string());
                }
                Op::Transform(v) => {
                    attrs.insert("transform".into(), v.clone());
                }
                Op::Rotate(degrees) => {
                    let centre = centre_of(element);
                    let (x, y) = centre.unwrap_or((0.0, 0.0));
                    let attrs = &mut element.attributes;
                    attrs.remove("transform-origin");
                    attrs.insert("transform".into(), format!("rotate({degrees} {x} {y})"));
                }
                Op::Text(v) => {
                    element.children = vec![XMLNode::Text(v.clone())];
                }
                Op::Href(v) => {
                    attrs.insert("href".into(), v.clone());
                }
            }
        }
        let mut index = 0;
        for child in element.children.iter_mut() {
            if let XMLNode::Element(child) = child {
                index += 1;
                path.push(info(child, index));
                self.apply(child, path);
                path.pop();
            }
        }
    }
}

fn info(element: &Element, index: usize) -> Info {
    Info {
        tag: element.name.clone(),
        id: element.attributes.get("id").cloned(),
        classes: element.attributes.get("class").map(|c| c.split_whitespace().map(str::to_string).collect()).unwrap_or_default(),
        index,
    }
}

/// The centre of the box around an element's lines and circles: the point a
/// knob turns about (the utility's `transform-box: fill-box`).
fn centre_of(element: &Element) -> Option<(f32, f32)> {
    fn grow(element: &Element, bounds: &mut Option<[f32; 4]>) {
        let get = |k: &str| element.attributes.get(k).and_then(|v| v.parse::<f32>().ok());
        let mut add = |x: f32, y: f32| {
            let b = bounds.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        };
        match element.name.as_str() {
            "line" => {
                if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (get("x1"), get("y1"), get("x2"), get("y2")) {
                    add(x1, y1);
                    add(x2, y2);
                }
            }
            "circle" => {
                if let (Some(x), Some(y), Some(r)) = (get("cx"), get("cy"), get("r")) {
                    add(x - r, y - r);
                    add(x + r, y + r);
                }
            }
            _ => {}
        }
        for child in &element.children {
            if let XMLNode::Element(child) = child {
                grow(child, bounds);
            }
        }
    }
    let mut bounds = None;
    grow(element, &mut bounds);
    bounds.map(|[x0, y0, x1, y1]| ((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

// ---- Painting, as the utility's visualiser -----------------------------------

fn rgb(hex: Option<&str>) -> [u8; 3] {
    let hex = hex.unwrap_or("000000");
    let part = |at: usize| hex.get(at..at + 2).and_then(|p| u8::from_str_radix(p, 16).ok()).unwrap_or(0);
    [part(0), part(2), part(4)]
}

fn rgba([r, g, b]: [u8; 3], a: f32) -> String {
    format!("rgba({r}, {g}, {b}, {a})")
}

fn lit(colours: Option<(&str, &str)>, off: Option<ButtonColourOffStyle>, on: bool) -> String {
    let one = rgb(colours.map(|c| c.0));
    let two = rgb(colours.map(|c| c.1));
    if on {
        return rgba(one, 1.0);
    }
    match off {
        Some(ButtonColourOffStyle::Dimmed) => rgba(one, 0.4),
        Some(ButtonColourOffStyle::Colour2) => rgba(two, 1.0),
        Some(ButtonColourOffStyle::DimmedColour2) => rgba(two, 0.4),
        None => rgba(one, 1.0),
    }
}

fn button(mixer: &MixerStatus, button: GxButton, on: bool) -> String {
    let light = mixer.lighting.buttons.get(&button);
    lit(light.map(|l| (l.colours.colour_one.as_str(), l.colours.colour_two.as_str())), light.map(|l| l.off_style), on)
}

/// Frames per second of the imitated lighting animation.
pub(super) const GLOW_FPS: u32 = 30;

/// The lighting animation, imitated: the GoXLR runs it itself and reports
/// only its settings, so this is a likeness, not a copy.
struct Glow {
    mode: AnimationMode,
    /// Seconds since an arbitrary start.
    t: f32,
    /// Hue turns per second, from gradient modifier 1.
    speed: f32,
    /// How much of the rainbow one fader shows, from gradient modifier 2.
    spread: f32,
    /// 1 up, -1 down, 0 off.
    dir: f32,
}

impl Glow {
    fn of(mixer: &MixerStatus, frame: Option<u32>) -> Option<Self> {
        let animation = &mixer.lighting.animation;
        let frame = frame?;
        if !animation.supported || matches!(animation.mode, AnimationMode::None | AnimationMode::Ripple) {
            return None;
        }
        Some(Glow {
            mode: animation.mode,
            t: frame as f32 / GLOW_FPS as f32,
            speed: 0.5 + animation.mod1 as f32 / 100.0 * 1.0,
            spread: 0.15 + animation.mod2 as f32 / 100.0 * 0.85,
            dir: match animation.waterfall_direction {
                WaterfallDirection::Up => 1.0,
                WaterfallDirection::Down => -1.0,
                WaterfallDirection::Off => 0.0,
            },
        })
    }

    fn lightness(&self) -> f32 {
        if self.mode == AnimationMode::RainbowDark { 0.3 } else { 0.5 }
    }

    /// The colour every button and the logo take, or None to keep their own.
    fn whole(&self) -> Option<[u8; 3]> {
        (self.mode != AnimationMode::Simple).then(|| hsl((self.t * self.speed).rem_euclid(1.0), self.lightness()))
    }

    /// Light `level` (1 at the bottom, 15 at the top) of fader `n` (1 to 4).
    fn level(&self, n: usize, level: usize, bottom: [u8; 3], top: [u8; 3]) -> [u8; 3] {
        let row = level as f32 / 15.0;
        let turn = self.t * self.speed;
        match self.mode {
            AnimationMode::RetroRainbow => hsl(turn.rem_euclid(1.0), 0.5),
            AnimationMode::Simple => {
                // The fader's own two colours, sliding along it.
                let at = (row - self.dir * turn).rem_euclid(1.0);
                let t = 1.0 - (2.0 * at - 1.0).abs();
                let mix = |i: usize| (bottom[i] as f32 + (top[i] as f32 - bottom[i] as f32) * t).round() as u8;
                [mix(0), mix(1), mix(2)]
            }
            // Rainbow: up the fader while the waterfall runs, across the
            // faders while it is off.
            _ => {
                let along = if self.dir == 0.0 { (n - 1) as f32 / 4.0 } else { -self.dir * row };
                hsl((turn + along * self.spread).rem_euclid(1.0), self.lightness())
            }
        }
    }
}

/// A fully saturated colour of hue `h` (0 to 1) and lightness `l`.
fn hsl(h: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) as f32;
    let x = c * (1.0 - ((h * 6.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h * 6.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to(r), to(g), to(b)]
}

/// The painted SVG for this mixer: `highlights` outlined, `hover` half
/// outlined, and blinking lights in their second colour while `blink_off`.
/// Drawn here, not handed to GPUI as an SVG: GPUI loads those in the
/// background and shows nothing meanwhile, so a moving fader made it flash.
pub(super) fn render(
    mixer: &MixerStatus,
    mini: bool,
    highlights: &[Highlight],
    hover: Option<Highlight>,
    blink_off: bool,
    glow_frame: Option<u32>,
    height_px: f32,
) -> Option<Arc<RenderImage>> {
    static OPTIONS: std::sync::OnceLock<usvg::Options<'static>> = std::sync::OnceLock::new();
    let options = OPTIONS.get_or_init(|| {
        let mut options = usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        options
    });
    let tree = usvg::Tree::from_data(&svg(mixer, mini, highlights, hover, blink_off, Glow::of(mixer, glow_frame).as_ref()), options).ok()?;
    let scale = (height_px / tree.size().height()).max(0.1);
    let (w, h) = ((tree.size().width() * scale).ceil() as u32, (tree.size().height() * scale).ceil() as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut pixels = pixmap.take();
    // tiny-skia gives premultiplied RGBA; GPUI wants straight BGRA.
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        if px[3] > 0 {
            let a = px[3] as f32 / 255.0;
            for c in &mut px[..3] {
                *c = (*c as f32 / a).round().min(255.0) as u8;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(w, h, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

fn svg(mixer: &MixerStatus, mini: bool, highlights: &[Highlight], hover: Option<Highlight>, blink_off: bool, glow: Option<&Glow>) -> Vec<u8> {
    // While a rainbow runs, every button shows its colour, dimmed when off.
    let whole = glow.and_then(Glow::whole);
    let button = |mixer: &MixerStatus, b: GxButton, on: bool| match whole {
        Some(colour) => rgba(colour, if on { 1.0 } else { 0.4 }),
        None => button(mixer, b, on),
    };
    let source = if mini { MINI_SVG } else { FULL_SVG };
    let Ok(mut root) = Element::parse(source.as_bytes()) else {
        return source.as_bytes().to_vec();
    };
    let white = mixer.hardware.colour_way == openmouse_goxlr::ipc::ColourWay::White;
    let plate = if white { &WHITE } else { &BLACK };
    let mut p = Painter { rules: Vec::new() };

    // Plate.
    for (i, colour) in plate.back.iter().enumerate() {
        p.set(&format!(".backplate > :nth-child({})", i + 1), Op::Fill(colour.to_string()));
    }
    for n in 6..=9 {
        p.set(&format!(".backplate > :nth-child({n})"), Op::Fill(plate.back[4].to_string()));
    }
    for (id, values) in [
        ("BaseplateGradient", &plate.base[..]),
        ("GenderEncoderBaseGradient", &plate.enc_base[..]),
        ("GenderEncoderGradient", &plate.enc[..]),
        ("GenderEncoderTopGradient", &plate.enc_top[..]),
    ] {
        for (i, colour) in values.iter().enumerate() {
            p.set(&format!("#{id} > :nth-child({})", i + 1), Op::StopColor(colour.to_string()));
        }
    }
    p.set(".area .encoders .base > circle:nth-child(3)", Op::Fill(plate.circle.into()));
    for n in [1, 2, 4, 5, 6] {
        p.set(&format!("#Logo > :nth-child({n})"), Op::Fill(LOGO_GREY.into()));
    }
    p.set(".faceplate #Logo g > *", Op::Fill(LOGO_GREY.into()));
    p.set(
        ".area .mixer * > #Mute > rect, .area .effects .buttons * rect, .area .effects .presets * rect, .area .sampler path, .area .sampler g rect, .area .cough #Bleep rect, .area .cough #Mute > :nth-child(1)",
        Op::Fill(plate.button.into()),
    );
    p.set(".selection rect, .selection path", Op::Fill(plate.overlay.into()));
    p.set(".selection rect, .selection path", Op::Stroke("rgba(255, 255, 255, 0.7)".into()));

    // Selection outlines: only what the page has picked.
    p.set(".selection #Cough, .selection .channels rect, .selection .channels path", Op::Opacity(0.0));
    p.set(".selection .presets .tab, .selection .presets .body, .selection .sampler .tab, .selection .sampler .body", Op::Opacity(0.0));
    let shown: Vec<(Highlight, f32)> = highlights
        .iter()
        .map(|h| (*h, 1.0))
        .chain(hover.filter(|h| !highlights.contains(h)).map(|h| (h, 0.5)))
        .collect();
    for (highlight, opacity) in shown {
        let opacity = Op::Opacity(opacity);
        match highlight {
            Highlight::Channel(n) => p.set(&format!(".selection .channels #Channel{n}"), opacity),
            Highlight::Cough => p.set(".selection #Cough", opacity),
            Highlight::Preset(n) => p.set(&format!(".selection .presets #Preset{n} .tab, .selection .presets #Preset{n} .body"), opacity),
            Highlight::Bank(b) => p.set(&format!(".selection .sampler #Bank{b} .tab, .selection .sampler #Bank{b} .body"), opacity),
        }
    }

    let accent = match whole {
        Some(colour) => rgba(colour, 1.0),
        None => format!("#{}", mixer.lighting.simple.get(&SimpleColourTargets::Accent).map_or("000000", |c| c.colour_one.as_str())),
    };
    p.set("#Logo", Op::Color(accent));
    if white {
        p.set(".area text, .area #Mute > path", Op::Color(WHITE_TEXT.into()));
    }

    // Cough and bleep.
    // Muted to all blinks between the active and the inactive colour.
    let second = |b: GxButton| format!("#{}", mixer.lighting.buttons.get(&b).map_or("000000", |l| l.colours.colour_two.as_str()));
    let cough_on = mixer.cough_button.state != MuteState::Unmuted;
    let cough = if blink_off && mixer.cough_button.state == MuteState::MutedToAll { second(GxButton::Cough) } else { button(mixer, GxButton::Cough, cough_on) };
    p.set(".area .cough #Mute", Op::Color(cough));
    p.set(".area .cough #Bleep", Op::Color(button(mixer, GxButton::Bleep, mixer.button_down[GxButton::Bleep])));

    // Faders: knob, level lights, mute, labels and scribbles.
    for (index, fader) in FaderName::iter().enumerate() {
        let n = index + 1;
        let status = &mixer.fader_status[fader];
        let volume = mixer.levels.volumes[status.channel] as f32;
        let channel = format!(".area .mixer #Channel{n}");
        let lift = ((110.0 / 255.0) * volume).ceil() * 4.0 / 3.0;
        p.set(&format!("{channel} .rail #Fader"), Op::Transform(format!("translate(0 -{lift})")));
        let light = mixer.lighting.faders.get(&fader);
        let top = rgb(light.map(|l| l.colours.colour_one.as_str()));
        let bottom = rgb(light.map(|l| l.colours.colour_two.as_str()));
        let gradient = matches!(light.map(|l| l.style), Some(FaderDisplayStyle::Gradient | FaderDisplayStyle::GradientMeter));
        let lit15 = ((15.0 / 255.0) * volume + 0.25).ceil() as usize;
        for level in 1..=15usize {
            // The animation fills only the lights below the fader, as on the device.
            let value = if let Some(glow) = glow.filter(|_| level < lit15) {
                rgba(glow.level(n, level, bottom, top), 1.0)
            } else if gradient {
                if level >= lit15 {
                    "rgb(0,0,0)".to_string()
                } else {
                    let t = level as f32 / 15.0;
                    let mix = |i: usize| (bottom[i] as f32 + (top[i] as f32 - bottom[i] as f32) * t).round() as u8;
                    rgba([mix(0), mix(1), mix(2)], 1.0)
                }
            } else {
                rgba(if level >= lit15 { top } else { bottom }, 1.0)
            };
            p.set(&format!("{channel} .level #Level{level}"), Op::Color(value));
        }
        let mute = match n {
            1 => GxButton::Fader1Mute,
            2 => GxButton::Fader2Mute,
            3 => GxButton::Fader3Mute,
            _ => GxButton::Fader4Mute,
        };
        let mute_colour = if blink_off && status.mute_state == MuteState::MutedToAll {
            second(mute)
        } else {
            button(mixer, mute, status.mute_state != MuteState::Unmuted)
        };
        p.set(&format!("{channel} #Mute"), Op::Color(mute_colour));
        if mini {
            p.set(&format!("{channel} text tspan"), Op::Text(channel_label(status.channel).to_string()));
        } else {
            let target = [SimpleColourTargets::Scribble1, SimpleColourTargets::Scribble2, SimpleColourTargets::Scribble3, SimpleColourTargets::Scribble4][index];
            let backlight = mixer.lighting.simple.get(&target).map_or("000000", |c| c.colour_one.as_str());
            p.set(&format!("{channel} .display #Backlight"), Op::Color(format!("#{backlight}")));
            if let Some(data) = status.scribble.as_ref().and_then(|s| s.file_name.as_deref()).and_then(icon_data) {
                p.set(&format!("{channel} .display #Image"), Op::Href(data));
            }
        }
    }

    // Effects (full-size only).
    if let Some(effects) = &mixer.effects {
        for (id, b, on) in [
            ("Megaphone", GxButton::EffectMegaphone, effects.current.megaphone.is_enabled),
            ("Robot", GxButton::EffectRobot, effects.current.robot.is_enabled),
            ("HardTune", GxButton::EffectHardTune, effects.current.hard_tune.is_enabled),
            ("FX", GxButton::EffectFx, effects.is_enabled),
        ] {
            p.set(&format!(".area .effects .buttons #{id}"), Op::Color(button(mixer, b, on)));
        }
        let selects = [GxButton::EffectSelect1, GxButton::EffectSelect2, GxButton::EffectSelect3, GxButton::EffectSelect4, GxButton::EffectSelect5, GxButton::EffectSelect6];
        for (index, preset) in EffectBankPresets::iter().enumerate() {
            p.set(&format!(".area .effects .presets #Preset{}", index + 1), Op::Color(button(mixer, selects[index], effects.active_preset == preset)));
        }
        let fx = &effects.current;
        let encoders = [
            ("reverb", EncoderColourTargets::Reverb, fx.reverb.amount as f32, fx.reverb.raw_encoder as f32, false),
            ("echo", EncoderColourTargets::Echo, fx.echo.amount as f32, fx.echo.raw_encoder as f32, false),
            ("pitch", EncoderColourTargets::Pitch, fx.pitch.amount as f32, fx.pitch.raw_encoder as f32, true),
            ("gender", EncoderColourTargets::Gender, fx.gender.amount as f32, fx.gender.raw_encoder as f32, true),
        ];
        for (name, target, amount, raw, centre) in encoders {
            let colours = mixer.lighting.encoders.get(&target);
            let rotation = if !centre {
                ((270.0 / 100.0) * amount).ceil()
            } else if !fx.hard_tune.is_enabled {
                ((270.0 / 60.0) * amount).ceil()
            } else {
                amount.signum() * ((270.0 / 4.0) * amount.abs()).ceil()
            };
            p.set(&format!(".area .effects .encoders .{name} #Encoder"), Op::Rotate(rotation));
            p.set(&format!(".area .effects .encoders .{name} #Encoder"), Op::Color(format!("#{}", colours.map_or("000000", |c| c.colour_three.as_str()))));
            let mut range = if centre { 48.0 } else { 24.0 };
            if name == "pitch" && fx.hard_tune.is_enabled {
                range = if fx.pitch.style == PitchStyle::Narrow { 2.0 } else { 4.0 };
            }
            let position = (12.0 / range) * raw + if centre { 0.0 } else { 1.0 };
            let at = if position > 0.0 { position.ceil() } else { position.floor() } as i32;
            let one = format!("#{}", colours.map_or("000000", |c| c.colour_one.as_str()));
            let two = format!("#{}", colours.map_or("000000", |c| c.colour_two.as_str()));
            for light in 1..=13i32 {
                let level = if centre { light - 7 } else { light };
                let value = if centre {
                    if at >= 0 && level >= 0 && at > level {
                        one.clone()
                    } else if at <= 0 && level <= 0 && at < level {
                        two.clone()
                    } else if at == level {
                        "#fff".into()
                    } else {
                        "#000".into()
                    }
                } else if at < level {
                    one.clone()
                } else if at > level {
                    two.clone()
                } else {
                    "#fff".into()
                };
                p.set(&format!(".area .effects .encoders .{name} .level #Level{light}"), Op::Color(value));
            }
        }
    }

    // Sampler (full-size only).
    if let Some(sampler) = &mixer.sampler {
        let targets = [(SampleBank::A, SamplerColourTargets::SamplerSelectA), (SampleBank::B, SamplerColourTargets::SamplerSelectB), (SampleBank::C, SamplerColourTargets::SamplerSelectC)];
        for (bank, target) in targets {
            let light = mixer.lighting.sampler.get(&target);
            let value = lit(light.map(|l| (l.colours.colour_one.as_str(), l.colours.colour_two.as_str())), light.map(|l| l.off_style), sampler.active_bank == bank);
            p.set(&format!(".area .sampler #Bank{bank}"), Op::Color(value));
        }
        let active = targets.iter().find(|(b, _)| *b == sampler.active_bank).map(|(_, t)| *t).unwrap_or(SamplerColourTargets::SamplerSelectA);
        let colours = mixer.lighting.sampler.get(&active).map(|l| &l.colours);
        let one = rgb(colours.map(|c| c.colour_one.as_str()));
        let three = rgb(colours.map(|c| c.colour_three.as_str()));
        let empty = if three[0] < 125 && three[0] == three[1] && three[1] == three[2] { rgba([125, 125, 125], 0.4) } else { rgba(three, 0.4) };
        for pad in SampleButtons::iter() {
            let state = sampler.banks.get(&sampler.active_bank).and_then(|b| b.get(&pad));
            let value = match state {
                Some(s) if s.is_recording => if blink_off { empty.clone() } else { rgba(one, 1.0) },
                Some(s) if !s.samples.is_empty() => rgba(one, if s.is_playing { 1.0 } else { 0.4 }),
                _ => empty.clone(),
            };
            p.set(&format!(".area .sampler #{pad}"), Op::Color(value));
        }
        p.set(".area .sampler #Clear", Op::Color(rgba(one, if sampler.clear_active && !blink_off { 1.0 } else { 0.4 })));
    }

    let mut path = vec![info(&root, 1)];
    p.apply(&mut root, &mut path);
    let mut out = Vec::new();
    let config = EmitterConfig::new().write_document_declaration(false);
    if root.write_with_config(&mut out, config).is_err() {
        out = source.as_bytes().to_vec();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{areas, base64, matches_at, parse, svg, Area, Highlight, Info};
    use openmouse_goxlr::ipc::MixerStatus;

    fn fixture(mini: bool) -> MixerStatus {
        let name = if mini { "goxlr-mini.json" } else { "goxlr-full.json" };
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/goxlr").join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn dragging_a_knob_maps_to_its_volume() {
        for mini in [false, true] {
            let areas = areas(mini);
            let base = areas.knob_base[0].expect("fader 1 knob measured");
            assert_eq!(areas.volume_at(1, base), Some(0));
            assert_eq!(areas.volume_at(1, base - super::KNOB_TRAVEL), Some(255));
            assert_eq!(areas.volume_at(1, base - super::KNOB_TRAVEL / 2.0), Some(128));
            assert_eq!(areas.volume_at(1, base + 50.0), Some(0));
        }
    }

    #[test]
    fn rainbow_hues_are_the_primaries() {
        assert_eq!(super::hsl(0.0, 0.5), [255, 0, 0]);
        assert_eq!(super::hsl(1.0 / 3.0, 0.5), [0, 255, 0]);
        assert_eq!(super::hsl(2.0 / 3.0, 0.5), [0, 0, 255]);
        assert_eq!(super::hsl(0.5, 0.3), [0, 153, 153]);
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn clicks_find_the_utility_areas() {
        for mini in [false, true] {
            let areas = areas(mini);
            assert!(areas.size.0 > 100.0, "measured the picture");
            for n in 1..=4 {
                let (_, r) = areas.regions.iter().find(|(a, _)| *a == Area::Channel(n)).expect("each fader");
                assert_eq!(areas.at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(Area::Channel(n)));
            }
            assert!(areas.regions.iter().any(|(a, _)| *a == Area::Cough));
            if !mini {
                let (_, r) = areas.regions.iter().find(|(a, _)| *a == Area::Preset(3)).expect("presets");
                assert_eq!(areas.at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), Some(Area::Preset(3)));
                assert!(areas.regions.iter().any(|(a, _)| *a == Area::Bank('B')));
            }
        }
    }

    /// Writes PNGs of both pictures to `GOXLR_PREVIEW_DIR`, to look at them.
    #[test]
    fn painted_pictures_render() {
        for mini in [false, true] {
            let mixer = fixture(mini);
            let bytes = svg(&mixer, mini, &[Highlight::Channel(2)], Some(Highlight::Cough), false, None);
            let mut options = usvg::Options::default();
            options.fontdb_mut().load_system_fonts();
            let tree = usvg::Tree::from_data(&bytes, &options).expect("the painted SVG parses");
            let size = tree.size().to_int_size();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
            resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
            assert!(pixmap.data().chunks(4).any(|px| px[3] > 0), "something was drawn");
            if let Ok(dir) = std::env::var("GOXLR_PREVIEW_DIR") {
                pixmap.save_png(std::path::Path::new(&dir).join(if mini { "mini.png" } else { "full.png" })).unwrap();
            }
        }
    }


    fn node(tag: &str, id: Option<&str>, class: Option<&str>, index: usize) -> Info {
        Info { tag: tag.into(), id: id.map(Into::into), classes: class.map(|c| vec![c.to_string()]).unwrap_or_default(), index }
    }

    #[test]
    fn selectors_match_like_css() {
        let path = vec![
            node("svg", None, None, 1),
            node("g", None, Some("area"), 4),
            node("g", None, Some("mixer"), 2),
            node("g", Some("Channel1"), None, 4),
            node("g", Some("Mute"), None, 3),
            node("rect", None, None, 1),
        ];
        let at = path.len() - 1;
        assert!(matches_at(&parse(".area .mixer #Channel1 #Mute > rect").parts, &path, at));
        assert!(matches_at(&parse(".area .mixer * > #Mute > rect").parts, &path, at));
        assert!(matches_at(&parse("#Mute > :nth-child(1)").parts, &path, at));
        assert!(!matches_at(&parse("#Mute > :nth-child(2)").parts, &path, at));
        assert!(!matches_at(&parse(".mixer > #Mute").parts, &path, at - 1));
        assert!(matches_at(&parse(".area .mixer #Channel1").parts, &path, 3));
        assert!(!matches_at(&parse(".cough #Mute").parts, &path, 4));
    }
}
