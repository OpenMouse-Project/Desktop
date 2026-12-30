use super::controls::{BUTTON_DEFAULTS, BUTTON_NAMES};
use super::*;

const HEIGHT: f32 = 380.0;
const SIDE_HEIGHT: f32 = 340.0;
const LABEL_WIDTH: f32 = 120.0;
const DOT: f32 = 24.0;
const INSET: f32 = 0.14;
const BEND: f32 = 0.26;

type Points = &'static [(usize, f32, f32)];
type Labels = &'static [(usize, Side, f32)];
pub(super) type MacroOffer = Option<(crate::hid::MacroPanel, i64, String)>;

pub(super) struct ButtonMap {
    height: f32,
    aspect: f32,
    inset: bool,
    points: Points,
    labels: Labels,
}

const G502_X: [(&str, &str, usize); 11] = [
    ("Left button", "Left click", 1),
    ("Right button", "Right click", 2),
    ("Middle button", "Middle click", 3),
    ("Back", "Back", 4),
    ("DPI Shift", "DPI Shift", 6),
    ("Forward", "Forward", 5),
    ("Scroll left", "Tilt left", 10),
    ("Scroll right", "Tilt right", 11),
    ("Cycle profile", "Cycle profiles", 9),
    ("DPI up", "Next DPI", 8),
    ("DPI down", "Previous DPI", 7),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum StoredButtons {
    Standard,
    G502X,
}

impl StoredButtons {
    fn of(model: &str) -> Self {
        let name: String = model.chars().filter(|c| !c.is_whitespace()).collect();
        if name.to_ascii_uppercase().contains("G502X") { Self::G502X } else { Self::Standard }
    }

    pub(super) fn name(self, n: usize) -> String {
        let known = match self {
            Self::Standard => BUTTON_NAMES.get(n).copied(),
            Self::G502X => G502_X.get(n).map(|b| b.0),
        };
        known.map(|name| crate::i18n::t(name).to_string()).unwrap_or_else(|| crate::i18n::tf("Button {n}", &[("n", &self.printed(n).to_string())]))
    }

    pub(super) fn default(self, n: usize) -> Option<&'static str> {
        match self {
            Self::Standard => BUTTON_DEFAULTS.get(n).copied(),
            Self::G502X => G502_X.get(n).map(|b| b.1),
        }
    }

    pub(super) fn printed(self, n: usize) -> usize {
        match self {
            Self::Standard => n + 1,
            Self::G502X => G502_X.get(n).map_or(n + 1, |b| b.2),
        }
    }

    pub(super) fn macro_row(self, row: usize) -> usize {
        match (self, row) {
            (Self::G502X, 4) => 5,
            (Self::G502X, 5) => 4,
            _ => row,
        }
    }

    pub(super) fn control(self, row: usize) -> Option<u16> {
        1u16.checked_shl(self.macro_row(row) as u32)
    }

    pub(super) fn stored_row(self, control: u16) -> Option<usize> {
        crate::macro_runner::stored_row(control).map(|row| self.macro_row(row))
    }

    pub(super) fn needs_key(self, control: u16) -> bool {
        crate::macro_runner::needs_key(control) || self == Self::G502X && self.stored_row(control).is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Left,
    Right,
    Top,
}

pub(super) struct MapButton {
    pub(super) n: usize,
    pub(super) printed: usize,
    pub(super) label: String,
    pub(super) shown: String,
    pub(super) offer: MacroOffer,
}

pub(super) fn art_name(path: &std::path::Path) -> Option<&str> {
    path.file_stem()?.to_str()?.split('@').next()
}

pub(super) fn side_view(stock_art: &std::path::Path) -> Option<crate::hid::DeviceArt> {
    let name = art_name(stock_art).filter(|name| matches!(*name, "logitech-g502-x" | "logitech-g502-x-plus"))?;
    let filename = format!("{name}-side.png");
    Some(crate::hid::DeviceArt { url: format!("/devices/{filename}"), filename, art: None, fallbacks: Vec::new() })
}

pub(super) fn map_for(path: &std::path::Path) -> Option<ButtonMap> {
    let name = art_name(path)?;
    let (aspect, inset, points): (f32, bool, Points) = match name {
        "logitech-pro-x3-superstrike" => (2500.0 / 2160.0, false, &[(0, 0.43, 0.3), (1, 0.575, 0.3), (2, 0.5, 0.272), (3, 0.351, 0.544), (4, 0.3475, 0.399)]),
        "logitech-pro-x2-superstrike" => (4886.0 / 2748.0, false, &[(0, 0.445, 0.302), (1, 0.55, 0.302), (2, 0.5015, 0.293), (3, 0.404, 0.533), (4, 0.4015, 0.4)]),
        "logitech-g203" => (1.0, true, &[(0, 0.39, 0.33), (1, 0.62, 0.33), (2, 0.503, 0.316), (3, 0.281, 0.608), (4, 0.281, 0.48), (5, 0.503, 0.457)]),
        "logitech-g-pro" => (1.0, true, &[(0, 0.392, 0.31), (1, 0.62, 0.31), (2, 0.503, 0.292), (3, 0.276, 0.595), (4, 0.276, 0.465), (5, 0.5, 0.44)]),
        "logitech-g303" => (1.0, true, &[(0, 0.39, 0.338), (1, 0.62, 0.338), (2, 0.505, 0.351), (3, 0.268, 0.62), (4, 0.278, 0.486), (5, 0.5, 0.508)]),
        "logitech-g305" => (1.0, true, &[(0, 0.378, 0.23), (1, 0.635, 0.23), (2, 0.503, 0.216), (3, 0.249, 0.54), (4, 0.249, 0.405), (5, 0.503, 0.368)]),
        "logitech-g309" => (1.0, true, &[(0, 0.378, 0.216), (1, 0.622, 0.216), (2, 0.5, 0.222), (3, 0.27, 0.54), (4, 0.27, 0.405), (5, 0.5, 0.384)]),
        "logitech-g403" => (1.0, true, &[(0, 0.392, 0.33), (1, 0.622, 0.33), (2, 0.508, 0.338), (3, 0.319, 0.64), (4, 0.319, 0.486), (5, 0.508, 0.476)]),
        "logitech-g703" => (1.0, true, &[(0, 0.392, 0.243), (1, 0.622, 0.243), (2, 0.508, 0.251), (3, 0.314, 0.589), (4, 0.3, 0.432), (5, 0.511, 0.405)]),
        "logitech-g-pro-2" => (1.0, true, &[(0, 0.392, 0.222), (1, 0.608, 0.222), (2, 0.5, 0.222), (3, 0.286, 0.532), (4, 0.281, 0.384)]),
        "logitech-pro-x-superlight-2c" => (0.631, true, &[(0, 0.33, 0.249), (1, 0.67, 0.249), (2, 0.5, 0.268), (3, 0.182, 0.538), (4, 0.17, 0.403)]),
        "logitech-g402" => (1.0, true, &[(0, 0.405, 0.303), (1, 0.63, 0.303), (2, 0.519, 0.324)]),
        "logitech-g502" => (1.0, true, &[(0, 0.446, 0.384), (1, 0.635, 0.384), (2, 0.535, 0.405)]),
        "logitech-g502-x" => (
            1.0,
            true,
            &[(0, 0.437, 0.2), (1, 0.62, 0.215), (2, 0.537, 0.351), (6, 0.461, 0.351), (7, 0.613, 0.351), (8, 0.536, 0.52), (9, 0.371, 0.271), (10, 0.35, 0.436)],
        ),
        "logitech-g502-x-plus" => (
            1.0,
            true,
            &[(0, 0.42, 0.15), (1, 0.655, 0.15), (2, 0.538, 0.283), (6, 0.462, 0.283), (7, 0.614, 0.283), (8, 0.541, 0.47), (9, 0.35, 0.225), (10, 0.335, 0.39)],
        ),
        "logitech-g502-x-side" | "logitech-g502-x-plus-side" => (1.0, false, &[(3, 0.55, 0.625), (4, 0.42, 0.385), (5, 0.52, 0.475)]),
        "logitech-g903" => (1.0, true, &[(0, 0.378, 0.216), (1, 0.622, 0.216), (2, 0.497, 0.23)]),
        _ => return None,
    };
    let labels: Labels = match name {
        "logitech-g502-x" => &[
            (0, Side::Left, 94.0),
            (9, Side::Left, 142.0),
            (6, Side::Left, 190.0),
            (10, Side::Left, 238.0),
            (1, Side::Right, 100.0),
            (7, Side::Right, 168.0),
            (8, Side::Right, 236.0),
        ],
        "logitech-g502-x-plus" => &[
            (0, Side::Left, 76.0),
            (9, Side::Left, 124.0),
            (6, Side::Left, 172.0),
            (10, Side::Left, 220.0),
            (1, Side::Right, 78.0),
            (7, Side::Right, 146.0),
            (8, Side::Right, 214.0),
        ],
        "logitech-g502-x-side" | "logitech-g502-x-plus-side" => &[(4, Side::Left, 112.0), (5, Side::Left, 0.475 * SIDE_HEIGHT)],
        _ => &[],
    };
    let height = if name.ends_with("-side") { SIDE_HEIGHT } else { HEIGHT };
    Some(ButtonMap { height, aspect, inset, points, labels })
}

pub(super) fn with_offers(maps: Vec<(std::path::PathBuf, ButtonMap)>, buttons: &[MapButton]) -> Vec<(std::path::PathBuf, ButtonMap)> {
    let useful = maps.iter().any(|(_, map)| buttons.iter().any(|button| button.offer.is_some() && map.marks(button.n)));
    if useful { maps } else { Vec::new() }
}

impl ButtonMap {
    pub(super) fn marks(&self, n: usize) -> bool {
        self.points.iter().any(|(at, _, _)| *at == n)
    }

    fn art_top(&self) -> f32 {
        if self.inset { INSET * self.height } else { 0.0 }
    }

    fn art_height(&self) -> f32 {
        self.height - self.art_top()
    }

    fn place(&self, n: usize) -> Option<(f32, f32, Side, f32)> {
        let (_, x, y) = self.points.iter().find(|(at, _, _)| *at == n)?;
        let (x, y) = ((x - 0.5) * self.art_height() * self.aspect, self.art_top() + y * self.art_height());
        let (side, label) = self.labels.iter().find(|(at, _, _)| *at == n).map_or_else(
            || {
                let side = match n {
                    1 | 5 => Side::Right,
                    2 => Side::Top,
                    _ => Side::Left,
                };
                (side, y)
            },
            |(_, side, label)| (*side, *label),
        );
        Some((x, y, side, label))
    }

    fn bend(&self, side: Side) -> f32 {
        let out = BEND * self.art_height() * self.aspect;
        if side == Side::Right { out } else { -out }
    }
}

impl AppView {
    pub(super) fn stored_buttons(&self, key: &str) -> StoredButtons {
        let shown = self.devices.tiles.iter().find(|t| t.key == key).map(|t| t.default_name.as_str());
        let known = self.settings.known_devices.get(key).map(|d| d.name.as_str());
        StoredButtons::of(shown.filter(|name| !name.is_empty()).or(known).unwrap_or_default())
    }

    pub(super) fn open_button_maps(&self) -> Vec<(std::path::PathBuf, ButtonMap)> {
        let key = self.editing_profile().map(|(_, device)| device).or_else(|| self.devices.open.clone());
        let tile = key.and_then(|key| self.devices.tiles.iter().find(|t| t.key == key));
        let art = tile.map(|t| [&t.stock_art, &t.side_art]);
        art.into_iter().flatten().flatten().filter_map(|path| Some((path.clone(), map_for(path)?))).collect()
    }

    pub(super) fn host_buttons(&self, spec: &crate::hid::MacroPanel) -> Vec<MapButton> {
        let key = self.editing_profile().map(|(_, device)| device).or_else(|| self.devices.open.clone());
        let buttons = self.stored_buttons(key.as_deref().unwrap_or_default());
        (0..BUTTON_NAMES.len())
            .map(|row| {
                let n = buttons.macro_row(row);
                let label = buttons.name(n);
                let offer = super::macro_panel::row_target(spec, row).map(|target| (spec.clone(), target, label.clone()));
                let shown = match &offer {
                    Some((spec, target, _)) if self.has_takeover_macro(*target) => self.macro_label(spec, *target),
                    _ => crate::i18n::t(BUTTON_DEFAULTS[row]).to_string(),
                };
                MapButton { n, printed: buttons.printed(n), label, shown, offer }
            })
            .collect()
    }

    fn press_button(&mut self, n: usize, host: bool, offer: MacroOffer, cx: &mut Context<Self>) {
        match offer {
            Some((spec, target, name)) if host => self.open_macro(spec, target, name, cx),
            offer => self.pick_button(n, false, offer, cx),
        }
    }

    pub(super) fn pick_button(&mut self, n: usize, gshift: bool, offer: MacroOffer, cx: &mut Context<Self>) {
        self.macros.offer = offer;
        self.macros.tab = false;
        self.devices.expanded = Some(format!("{}{n}", if gshift { super::controls::GSHIFT_ID } else { super::controls::BUTTON_ID }));
        self.devices.button_heard = None;
        self.devices.button_mods = Default::default();
        if self.devices.button_listen.is_none() {
            self.devices.button_listen = Some(cx.focus_handle());
        }
        cx.notify();
    }

    pub(super) fn render_button_map(&self, path: std::path::PathBuf, map: &ButtonMap, buttons: Vec<MapButton>, host: bool, cx: &mut Context<Self>) -> AnyElement {
        let (fg, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
        let (surface, edge) = (cx.theme().background, cx.theme().border);
        let hover = Hsla { a: 0.06, ..fg };
        let (art_w, art_h) = (map.art_height() * map.aspect, map.art_height());
        let mut canvas = div().relative().w_full().h(px(map.height)).overflow_hidden().child(
            img(path)
                .absolute()
                .top(px(map.art_top()))
                .left(relative(0.5))
                .ml(px(-art_w / 2.0))
                .w(px(art_w))
                .h(px(art_h))
                .object_fit(ObjectFit::Contain),
        );
        for button in buttons {
            let Some((x, y, side, at)) = map.place(button.n) else { continue };
            let n = button.n;
            let fixed = host && button.offer.is_none();
            let ink = if fixed { muted } else { fg };
            let line = div().absolute().bg(edge);
            canvas = match side {
                Side::Left | Side::Right if at != y => canvas.child(bent_line(map.bend(side), at + 0.5, (x, y), edge)),
                Side::Left => canvas.child(line.left(px(LABEL_WIDTH)).right(relative(0.5)).mr(px(-x)).top(px(at)).h(px(1.))),
                Side::Right => canvas.child(line.left(relative(0.5)).ml(px(x)).right(px(LABEL_WIDTH)).top(px(at)).h(px(1.))),
                Side::Top => canvas.child(line.left(relative(0.5)).ml(px(x)).top(px(44.)).h(px((y - 44.0).max(0.0))).w(px(1.))),
            };
            let label_offer = button.offer.clone();
            let label = div()
                .id(SharedString::from(format!("map-label-{n}")))
                .absolute()
                .w(px(LABEL_WIDTH))
                .h(px(44.))
                .px_1p5()
                .flex()
                .flex_col()
                .justify_center()
                .rounded_lg()
                .child(div().max_w_full().truncate().text_sm().text_color(ink).child(crate::i18n::lookup(&button.label).map(str::to_string).unwrap_or(button.label)))
                .child(div().max_w_full().truncate().text_xs().text_color(muted).child(crate::i18n::lookup(&button.shown).map(str::to_string).unwrap_or(button.shown)))
                .when(!fixed, |label| {
                    label
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| this.press_button(n, host, label_offer.clone(), cx)))
                });
            canvas = canvas.child(match side {
                Side::Left => label.left_0().top(px(at - 22.0)).items_end(),
                Side::Right => label.right_0().top(px(at - 22.0)).items_start(),
                Side::Top => label.left(relative(0.5)).ml(px(x - LABEL_WIDTH / 2.0)).top_0().items_center(),
            });
            let offer = button.offer;
            canvas = canvas.child(
                div()
                    .id(SharedString::from(format!("map-dot-{n}")))
                    .absolute()
                    .left(relative(0.5))
                    .ml(px(x - DOT / 2.0))
                    .top(px(y - DOT / 2.0))
                    .size(px(DOT))
                    .rounded_full()
                    .border_1()
                    .border_color(edge)
                    .bg(surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(format!("{}", button.printed))
                    .when(!fixed, |dot| {
                        dot.cursor_pointer()
                            .hover(|style| style.opacity(0.8))
                            .on_click(cx.listener(move |this, _, _, cx| this.press_button(n, host, offer.clone(), cx)))
                    }),
            );
        }
        canvas.into_any_element()
    }
}

fn knee(bend: f32, width: f32) -> (f32, f32) {
    let label = (width / 2.0 - LABEL_WIDTH).max(0.0);
    (label * bend.signum(), bend.abs().min(label) * bend.signum())
}

fn bent_line(bend: f32, height: f32, to: (f32, f32), color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |(x, y): (f32, f32)| point(bounds.origin.x + bounds.size.width / 2.0 + px(x), bounds.origin.y + px(y));
            let (start, turn) = knee(bend, f32::from(bounds.size.width));
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(at((start, height)));
            if turn != start {
                path.line_to(at((turn, height)));
            }
            path.line_to(at(to));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{DOT, Side, StoredButtons, knee, map_for, side_view};
    use std::path::Path;

    #[test]
    fn the_g502_x_marks_every_button_seen_from_above_without_overlaps() {
        for art in ["logitech-g502-x.png", "logitech-g502-x-plus@768p.png"] {
            let map = map_for(Path::new(art)).unwrap();
            let marked: Vec<usize> = (0..16).filter(|n| map.marks(*n)).collect();
            assert_eq!(marked, [0, 1, 2, 6, 7, 8, 9, 10], "{art}");
            let places: Vec<_> = marked.iter().map(|n| (*n, map.place(*n).unwrap())).collect();
            for (n, a) in &places {
                for (m, b) in places.iter().filter(|(m, _)| m > n) {
                    assert!((a.0 - b.0).hypot(a.1 - b.1) >= DOT, "{art}: dots {n} and {m}");
                    assert!(a.2 != b.2 || (a.3 - b.3).abs() >= 44.0, "{art}: labels {n} and {m}");
                }
            }
            assert_eq!(places.iter().filter(|(_, p)| p.2 == Side::Right).map(|(n, _)| *n).collect::<Vec<_>>(), [1, 7, 8]);
        }
    }

    #[test]
    fn the_side_view_of_the_g502_x_marks_the_buttons_hidden_from_above() {
        for art in ["logitech-g502-x.png", "logitech-g502-x-plus@768p.png"] {
            let side = side_view(Path::new(art)).unwrap();
            assert_eq!(side.url, format!("/devices/{}", side.filename));
            let picture = image::load_from_memory(crate::hid::bundled_device_art(&side.filename).unwrap()).unwrap();
            assert_eq!(picture.width(), picture.height());
            let (top, map) = (map_for(Path::new(art)).unwrap(), map_for(Path::new(&side.filename)).unwrap());
            let marked: Vec<usize> = (0..16).filter(|n| map.marks(*n)).collect();
            assert_eq!(marked, [3, 4, 5], "{art}");
            assert!((0..11).all(|n| top.marks(n) != map.marks(n)));
            let [back, shift, forward] = [3, 4, 5].map(|n| map.place(n).unwrap());
            assert!([back, shift, forward].iter().all(|place| place.2 == Side::Left));
            assert!(shift.3 + 44.0 <= forward.3 && forward.3 + 44.0 <= back.3);
            assert!(shift.1 + DOT / 2.0 < forward.3 && (shift.0 - forward.0).hypot(shift.1 - forward.1) >= DOT);
        }
        assert!(side_view(Path::new("logitech-g502.png")).is_none());
        assert!(side_view(Path::new("logitech-g502-x-side.png")).is_none());
    }

    #[test]
    fn a_bent_line_starts_beside_its_label_in_a_narrow_window() {
        assert_eq!(knee(-88.0, 700.0), (-230.0, -88.0));
        assert_eq!(knee(88.0, 700.0), (230.0, 88.0));
        assert_eq!(knee(-88.0, 358.0), (-59.0, -59.0));
        assert_eq!(knee(88.0, 200.0), (0.0, 0.0));
    }

    #[test]
    fn the_g502_x_stores_its_buttons_in_its_own_order() {
        for name in ["G502 X PLUS", "G502 X LIGHTSPEED", "g502 x  plus wireless", "Logitech G502 X"] {
            assert_eq!(StoredButtons::of(name), StoredButtons::G502X, "{name}");
        }
        for name in ["G502 HERO", "G502", "PRO X 3 SUPERSTRIKE", ""] {
            assert_eq!(StoredButtons::of(name), StoredButtons::Standard, "{name}");
        }
        let (g502x, other) = (StoredButtons::G502X, StoredButtons::Standard);
        assert_eq!((0..11).map(|n| g502x.printed(n)).collect::<Vec<_>>(), [1, 2, 3, 4, 6, 5, 10, 11, 9, 8, 7]);
        assert_eq!([4, 5, 9].map(|n| g502x.default(n)), [Some("DPI Shift"), Some("Forward"), Some("Next DPI")]);
        assert_eq!([4, 5].map(|n| other.default(n)), [Some("Forward"), None]);
        assert_eq!([0x08, 0x10, 0x20, 0x40].map(|c| g502x.stored_row(c)), [Some(3), Some(5), Some(4), Some(6)]);
        assert_eq!([0x08, 0x10, 0x20, 0xc3].map(|c| other.stored_row(c)), [Some(3), Some(4), Some(5), None]);
        assert_eq!([0x04, 0x08, 0x10, 0x20, 0xc3].map(|c| g502x.needs_key(c)), [true, true, true, true, false]);
        assert_eq!([0x04, 0x08, 0x10, 0x20, 0xc3].map(|c| other.needs_key(c)), [true, false, false, true, false]);
        for buttons in [g502x, other] {
            assert!((2..16).all(|row| buttons.control(row).and_then(|c| buttons.stored_row(c)) == Some(row)));
            assert_eq!(buttons.control(16), None);
        }
    }

    #[test]
    fn the_shrunk_copy_of_a_picture_finds_the_same_map() {
        assert!(map_for(Path::new("/cache/logitech-pro-x3-superstrike@768p.png")).is_some());
        assert!(map_for(Path::new("/cache/logitech-g309.png")).is_some());
        assert!(map_for(Path::new("/cache/unknown-device.png")).is_none());
        assert!(map_for(Path::new("/cache/razer-viper.png")).is_none());
    }

    #[test]
    fn forward_sits_above_back_and_unknown_buttons_stay_in_the_list() {
        let map = map_for(Path::new("logitech-g309.png")).unwrap();
        let (back, forward) = (map.place(3).unwrap(), map.place(4).unwrap());
        assert!(forward.1 + 40.0 <= back.1);
        assert_eq!(back.1, back.3);
        assert_eq!(back.2, Side::Left);
        assert!(!map_for(Path::new("logitech-g502.png")).unwrap().marks(5));
    }
}
