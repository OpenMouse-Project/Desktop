use super::*;

const HEIGHT: f32 = 380.0;
const LABEL_WIDTH: f32 = 120.0;
const DOT: f32 = 24.0;
const INSET: f32 = 0.14;

type Points = &'static [(usize, f32, f32)];
pub(super) type MacroOffer = Option<(crate::hid::MacroPanel, i64, String)>;

pub(super) struct ButtonMap {
    aspect: f32,
    inset: bool,
    points: Points,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Left,
    Right,
    Top,
}

pub(super) struct MapButton {
    pub(super) n: usize,
    pub(super) label: String,
    pub(super) shown: String,
    pub(super) offer: MacroOffer,
}

pub(super) fn map_for(path: &std::path::Path) -> Option<ButtonMap> {
    let name = path.file_stem()?.to_str()?.split('@').next()?;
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
        "logitech-g502-x" => (1.0, true, &[(0, 0.419, 0.357), (1, 0.635, 0.357), (2, 0.53, 0.351)]),
        "logitech-g502-x-plus" => (1.0, true, &[(0, 0.419, 0.284), (1, 0.657, 0.284), (2, 0.538, 0.284)]),
        "logitech-g903" => (1.0, true, &[(0, 0.378, 0.216), (1, 0.622, 0.216), (2, 0.497, 0.23)]),
        _ => return None,
    };
    Some(ButtonMap { aspect, inset, points })
}

impl ButtonMap {
    pub(super) fn marks(&self, n: usize) -> bool {
        self.points.iter().any(|(at, _, _)| *at == n)
    }

    fn art_top(&self) -> f32 {
        if self.inset { INSET * HEIGHT } else { 0.0 }
    }

    fn art_height(&self) -> f32 {
        HEIGHT - self.art_top()
    }

    fn place(&self, n: usize) -> Option<(f32, f32, Side)> {
        let (_, x, y) = self.points.iter().find(|(at, _, _)| *at == n)?;
        let side = match n {
            1 | 5 => Side::Right,
            2 => Side::Top,
            _ => Side::Left,
        };
        Some(((x - 0.5) * self.art_height() * self.aspect, self.art_top() + y * self.art_height(), side))
    }
}

impl AppView {
    pub(super) fn open_button_map(&self) -> Option<(std::path::PathBuf, ButtonMap)> {
        let key = match self.editing_profile() {
            Some((_, device)) => device,
            None => self.devices.open.clone()?,
        };
        let path = self.devices.tiles.iter().find(|t| t.key == key)?.stock_art.clone()?;
        let map = map_for(&path)?;
        Some((path, map))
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

    pub(super) fn render_button_map(&self, path: std::path::PathBuf, map: &ButtonMap, buttons: Vec<MapButton>, cx: &mut Context<Self>) -> AnyElement {
        let (fg, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
        let (surface, edge) = (cx.theme().background, cx.theme().border);
        let hover = Hsla { a: 0.06, ..fg };
        let (art_w, art_h) = (map.art_height() * map.aspect, map.art_height());
        let mut canvas = div().relative().w_full().h(px(HEIGHT)).overflow_hidden().child(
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
            let Some((x, y, side)) = map.place(button.n) else { continue };
            let n = button.n;
            let line = div().absolute().bg(edge);
            canvas = canvas.child(match side {
                Side::Left => line.left(px(LABEL_WIDTH)).right(relative(0.5)).mr(px(-x)).top(px(y)).h(px(1.)),
                Side::Right => line.left(relative(0.5)).ml(px(x)).right(px(LABEL_WIDTH)).top(px(y)).h(px(1.)),
                Side::Top => line.left(relative(0.5)).ml(px(x)).top(px(44.)).h(px((y - 44.0).max(0.0))).w(px(1.)),
            });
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
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(div().max_w_full().truncate().text_sm().text_color(fg).child(crate::i18n::lookup(&button.label).map(str::to_string).unwrap_or(button.label)))
                .child(div().max_w_full().truncate().text_xs().text_color(muted).child(crate::i18n::lookup(&button.shown).map(str::to_string).unwrap_or(button.shown)))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_button(n, false, label_offer.clone(), cx)));
            canvas = canvas.child(match side {
                Side::Left => label.left_0().top(px(y - 22.0)).items_end(),
                Side::Right => label.right_0().top(px(y - 22.0)).items_start(),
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
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.8))
                    .child(format!("{}", n + 1))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_button(n, false, offer.clone(), cx))),
            );
        }
        canvas.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Side, map_for};
    use std::path::Path;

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
        assert_eq!(back.2, Side::Left);
        assert!(!map_for(Path::new("logitech-g502.png")).unwrap().marks(5));
    }
}
