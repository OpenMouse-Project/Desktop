use super::controls::{ALL_ZONES, LIGHT_SWATCHES};
use super::*;
use crate::lights::{Hsv, Rgb, Strip, hex, parse_hex, region};
use gpui_kit::component::input::{Input, InputEvent};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const FIELD: f32 = 150.0;
const BAR: f32 = 16.0;
const THUMB: f32 = 14.0;
const SAVED: usize = 14;
const UNLIT: Rgb = [36, 36, 40];

type Area = Rc<Cell<Option<Bounds<Pixels>>>>;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Slot {
    First,
    Second,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Field,
    Hue,
}

struct LightPicker {
    slot: Slot,
    hsv: Hsv,
    color: Rgb,
    grabbed: Option<Part>,
    field: Area,
    bar: Area,
    input: Entity<InputState>,
    _events: Subscription,
}

#[derive(Default)]
pub(super) struct LightPanel {
    owner: String,
    pickers: Vec<LightPicker>,
    strip: Option<(PathBuf, Option<Strip>)>,
    picture: Option<(Rgb, Arc<RenderImage>)>,
}

struct OpenLight {
    owner: String,
    spec: crate::hid::LightingSpec,
    edit: LightEdit,
    art: Option<PathBuf>,
}

fn paint([r, g, b]: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, r, g, b])).into()
}

fn picture_of(strip: &Strip, color: Rgb) -> Option<Arc<RenderImage>> {
    let mut picture = strip.lit(color)?;
    for px in picture.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

fn strip_color(spec: &crate::hid::LightingSpec, mode: Option<&str>, color: Rgb) -> Option<Rgb> {
    let mode = mode?;
    if mode == "Off" {
        return Some(UNLIT);
    }
    spec.color_modes.iter().any(|m| m == mode).then_some(color)
}

impl Slot {
    fn of(self, edit: &LightEdit, spec: &crate::hid::LightingSpec) -> Rgb {
        let (staged, stored, fallback) = match self {
            Slot::First => (&edit.color, &spec.color, [255, 0, 0]),
            Slot::Second => (&edit.color2, &spec.color2, [0, 0, 255]),
        };
        staged.as_deref().or(stored.as_deref()).and_then(parse_hex).unwrap_or(fallback)
    }

    fn id(self, name: &str) -> SharedString {
        SharedString::from(format!("light-{name}-{}", self as u8))
    }
}

impl LightPicker {
    fn show(&mut self, color: Rgb, window: &mut Window, cx: &mut Context<AppView>) {
        self.color = color;
        self.hsv = self.hsv.follow(color);
        self.write(window, cx);
    }

    fn write(&self, window: &mut Window, cx: &mut Context<AppView>) {
        let text = hex(self.color)[1..].to_ascii_uppercase();
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn follow(&mut self, position: Point<Pixels>) -> bool {
        let Some(part) = self.grabbed else { return false };
        let area = match part {
            Part::Field => self.field.get(),
            Part::Hue => self.bar.get(),
        };
        let Some(area) = area else { return false };
        let x = ((position.x - area.origin.x) / area.size.width).clamp(0.0, 1.0);
        let y = ((position.y - area.origin.y) / area.size.height).clamp(0.0, 1.0);
        match part {
            Part::Field => (self.hsv.saturation, self.hsv.value) = (x, 1.0 - y),
            Part::Hue => self.hsv.hue = 1.0 - y,
        }
        self.color = self.hsv.rgb();
        true
    }
}

impl AppView {
    fn open_light(&self) -> Option<OpenLight> {
        if self.devices.tab != DeviceTab::Lighting {
            return None;
        }
        let editing = self.editing_profile();
        if self.devices.open.is_none() && editing.is_none() {
            return None;
        }
        let tile = self.devices.tiles.get(self.devices.selected)?;
        let TileStatus::Connected(r) = &tile.status else { return None };
        let spec = self.light_spec(r)?;
        let game = editing.as_ref().map(|(game, _)| game.as_str()).unwrap_or_default();
        let owner = format!("{}/{}/{game}", tile.key, spec.zone.as_deref().unwrap_or_default());
        let edit = match &editing {
            Some((game, device)) => self.profile_light_edit(game, device, &spec),
            None => self.devices.staged.light.clone(),
        };
        let whole = editing.is_some()
            || self.devices.light_zone.as_deref().is_none_or(|zone| zone == ALL_ZONES)
            || r.tabs.lighting.as_ref().is_some_and(|first| first.zone == spec.zone);
        let art = tile.art.as_ref().map(|art| &art.path).filter(|path| whole && tile.stock_art.as_ref() == Some(*path)).cloned();
        Some(OpenLight { owner, spec, edit, art })
    }

    fn light_settled(&self) -> bool {
        self.editing_profile().is_some()
            || self.devices.writing.as_deref() != Some("lighting")
                && !self.devices.queued.iter().any(|q| matches!(q, Queued::Setting { action: "lighting", .. }))
    }

    pub(super) fn ensure_light_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_light() else {
            if let Some((_, old)) = std::mem::take(&mut self.light).picture {
                let _ = window.drop_image(old);
            }
            return;
        };
        if self.light.owner != open.owner {
            self.light.owner = open.owner;
            self.light.pickers.clear();
        }
        if self.light.pickers.is_empty() {
            for slot in [Slot::First, Slot::Second] {
                let picker = Self::light_picker(slot, slot.of(&open.edit, &open.spec), window, cx);
                self.light.pickers.push(picker);
            }
        }
        if self.light_settled() {
            for picker in &mut self.light.pickers {
                let color = picker.slot.of(&open.edit, &open.spec);
                if picker.grabbed.is_none() && picker.color != color {
                    picker.show(color, window, cx);
                }
            }
        }
        let mode = open.edit.mode.as_deref().or(open.spec.mode.as_deref());
        let color = strip_color(&open.spec, mode, self.light.pickers[0].color);
        self.light_the_picture(open.art, color, window, cx);
    }

    fn light_the_picture(&mut self, art: Option<PathBuf>, color: Option<Rgb>, window: &mut Window, cx: &mut Context<Self>) {
        let lit = art.and_then(|path| Some((region(super::button_map::art_name(&path)?)?, path)));
        if let Some((region, path)) = &lit {
            if self.light.strip.as_ref().is_none_or(|(shown, _)| shown != path) {
                self.light.strip = Some((path.clone(), None));
                let (region, path) = (*region, path.clone());
                cx.spawn(async move |view, cx| {
                    let file = path.clone();
                    let strip = cx.background_executor().spawn(async move { Strip::read(&std::fs::read(file).ok()?, region) }).await;
                    let _ = view.update(cx, |v: &mut Self, cx| {
                        if let Some((_, slot)) = v.light.strip.as_mut().filter(|(shown, _)| *shown == path) {
                            *slot = strip;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let wanted = color.filter(|_| lit.is_some());
        if self.light.picture.as_ref().map(|(shown, _)| *shown) == wanted {
            return;
        }
        let strip = self.light.strip.as_ref().and_then(|(_, strip)| strip.as_ref());
        let next = wanted.zip(strip).and_then(|(color, strip)| Some((color, picture_of(strip, color)?)));
        if let Some((_, old)) = std::mem::replace(&mut self.light.picture, next) {
            let _ = window.drop_image(old);
        }
    }

    pub(super) fn lit_picture(&self, tile: &Tile, art: &std::path::Path) -> Option<Arc<RenderImage>> {
        let (path, _) = self.light.strip.as_ref()?;
        let (_, picture) = self.light.picture.as_ref()?;
        let same = self.light.owner.strip_prefix(tile.key.as_str()).is_some_and(|rest| rest.starts_with('/'));
        (same && path == art).then(|| picture.clone())
    }

    fn light_picker(slot: Slot, color: Rgb, window: &mut Window, cx: &mut Context<Self>) -> LightPicker {
        let text = hex(color)[1..].to_ascii_uppercase();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let events = cx.subscribe_in(&input, window, move |this: &mut Self, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                return;
            }
            let typed = parse_hex(&input.read(cx).value());
            let Some(picker) = this.light.pickers.iter().find(|p| p.slot == slot && p.grabbed.is_none()) else { return };
            match typed.filter(|color| *color != picker.color) {
                Some(color) => this.pick_light(slot, color, window, cx),
                None => picker.write(window, cx),
            }
        });
        LightPicker {
            slot,
            hsv: Hsv::of(color),
            color,
            grabbed: None,
            field: Default::default(),
            bar: Default::default(),
            input,
            _events: events,
        }
    }

    fn pick_light(&mut self, slot: Slot, color: Rgb, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) {
            picker.show(color, window, cx);
        }
        self.write_light(slot, color, cx);
    }

    fn write_light(&mut self, slot: Slot, color: Rgb, cx: &mut Context<Self>) {
        let Some(open) = self.open_light() else { return };
        let color = Some(hex(color));
        self.edit_lighting(
            move |edit| match slot {
                Slot::First => edit.color = color,
                Slot::Second => edit.color2 = color,
            },
            &open.spec,
            cx,
        );
    }

    fn grab_light(&mut self, slot: Slot, part: Part, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) {
            picker.grabbed = Some(part);
        }
        self.drag_light(slot, position, window, cx);
    }

    fn drag_light(&mut self, slot: Slot, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) else { return };
        if picker.follow(position) {
            picker.write(window, cx);
            cx.notify();
        }
    }

    fn drop_light(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) else { return };
        if picker.grabbed.take().is_some() {
            let color = picker.color;
            self.write_light(slot, color, cx);
            cx.notify();
        }
    }

    fn drag_area(&self, picker: &LightPicker, part: Part, cx: &mut Context<Self>) -> impl IntoElement {
        let (slot, grabbed, view) = (picker.slot, picker.grabbed == Some(part), cx.entity().downgrade());
        let area = if part == Part::Field { picker.field.clone() } else { picker.bar.clone() };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                area.set(Some(bounds));
                if !grabbed {
                    return;
                }
                let moved = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = moved.update(cx, |this, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_light(slot, event.position, window, cx);
                        } else {
                            this.drop_light(slot, cx);
                        }
                    });
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = view.update(cx, |this, cx| this.drop_light(slot, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(super) fn render_light_color(&self, slot: Slot, cx: &mut Context<Self>) -> AnyElement {
        let Some(picker) = self.light.pickers.iter().find(|p| p.slot == slot) else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let round = px(8.);
        let ring = |color: Rgb| {
            div()
                .absolute()
                .size(px(THUMB))
                .rounded_full()
                .border_2()
                .border_color(gpui_kit::white())
                .bg(paint(color))
                .shadow_sm()
        };
        let white = gpui_kit::white();
        let black = gpui_kit::black();
        let shade = |angle: f32, from: Hsla, to: Hsla| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(round)
                .bg(linear_gradient(angle, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0)))
        };
        let field = div()
            .id(slot.id("field"))
            .relative()
            .flex_1()
            .min_w(px(160.))
            .max_w(px(320.))
            .h(px(FIELD))
            .rounded(round)
            .bg(paint(picker.hsv.pure()))
            .cursor(CursorStyle::Crosshair)
            .child(shade(90., white, Hsla { a: 0.0, ..white }))
            .child(shade(180., Hsla { a: 0.0, ..black }, black))
            .child(
                ring(picker.color)
                    .left(relative(picker.hsv.saturation))
                    .top(relative(1.0 - picker.hsv.value))
                    .ml(px(-THUMB / 2.0))
                    .mt(px(-THUMB / 2.0)),
            )
            .child(self.drag_area(picker, Part::Field, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.grab_light(slot, Part::Field, event.position, window, cx)),
            );
        let rainbow = |step: usize| paint(Hsv { hue: 1.0 - step as f32 / 6.0, saturation: 1.0, value: 1.0 }.rgb());
        let mut bar = div()
            .id(slot.id("hue"))
            .relative()
            .flex_none()
            .w(px(BAR))
            .h(px(FIELD))
            .rounded(round)
            .cursor_pointer();
        for step in 0..6 {
            bar = bar.child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(px(FIELD / 6.0 * step as f32))
                    .h(px(FIELD / 6.0))
                    .when(step == 0, |part| part.rounded_t(round))
                    .when(step == 5, |part| part.rounded_b(round))
                    .bg(linear_gradient(180., linear_color_stop(rainbow(step), 0.0), linear_color_stop(rainbow(step + 1), 1.0))),
            );
        }
        let bar = bar
            .child(
                ring(picker.hsv.pure())
                    .left(px((BAR - THUMB) / 2.0))
                    .top(relative(1.0 - picker.hsv.hue))
                    .mt(px(-THUMB / 2.0)),
            )
            .child(self.drag_area(picker, Part::Hue, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.grab_light(slot, Part::Hue, event.position, window, cx)),
            );
        let [r, g, b] = picker.color;
        let numbers = div()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(120.))
            .child(div().h(px(40.)).w_full().rounded(round).border_1().border_color(cx.theme().border).bg(paint(picker.color)))
            .child(Input::new(&picker.input).small().prefix(div().text_color(muted).child("#")))
            .child(h_flex().justify_between().text_xs().text_color(muted).children([("R", r), ("G", g), ("B", b)].map(|(name, value)| format!("{name} {value}"))));
        let saved = &self.settings.light_colors;
        let current = hex(picker.color);
        let mut presets = h_flex().flex_wrap().gap_1p5();
        for color in LIGHT_SWATCHES {
            presets = presets.child(self.light_swatch(slot, color, *color == *current, false, cx));
        }
        let mut own = h_flex().flex_wrap().gap_1p5().items_center();
        for color in saved {
            own = own.child(self.light_swatch(slot, color, *color == current, true, cx));
        }
        let known = saved.contains(&current);
        own = own.child(
            Button::new(slot.id("save"))
                .ghost()
                .compact()
                .icon(IconName::Plus)
                .disabled(known || saved.len() >= SAVED)
                .tooltip(crate::i18n::t("Save color"))
                .accessibility_label(crate::i18n::t("Save color"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.settings.light_colors.contains(&current) {
                        this.settings.light_colors.push(current.clone());
                        this.settings.save();
                        cx.notify();
                    }
                })),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(h_flex().flex_wrap().items_start().gap_4().child(field).child(bar).child(numbers))
            .child(presets)
            .child(div().text_xs().text_color(muted).child(crate::i18n::t("Your colors")))
            .child(own)
            .into_any_element()
    }

    fn light_swatch(&self, slot: Slot, color: &str, selected: bool, own: bool, cx: &mut Context<Self>) -> AnyElement {
        let fill = parse_hex(color).unwrap_or_default();
        let id = slot.id(&format!("{}-{color}", if own { "own" } else { "swatch" }));
        let removed = color.to_string();
        div()
            .id(id.clone())
            .group(id.clone())
            .relative()
            .cursor_pointer()
            .size(px(28.))
            .rounded_full()
            .border_2()
            .border_color(if selected { cx.theme().foreground } else { Hsla { a: 0.0, ..paint(fill) } })
            .bg(paint(fill))
            .on_click(cx.listener(move |this, _, window, cx| this.pick_light(slot, fill, window, cx)))
            .when(own, |swatch| {
                swatch.child(
                    div()
                        .id(slot.id(&format!("remove-{color}")))
                        .absolute()
                        .top(px(-6.))
                        .right(px(-6.))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().border)
                        .text_color(cx.theme().foreground)
                        .opacity(0.)
                        .group_hover(id, |style| style.opacity(1.))
                        .child(Icon::new(IconName::X).size(px(10.)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.settings.light_colors.retain(|c| *c != removed);
                            this.settings.save();
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::controls::LIGHT_SWATCHES;
    use super::super::device_state::LightEdit;
    use super::{Slot, UNLIT, strip_color};
    use crate::lights::{hex, parse_hex};

    fn spec() -> crate::hid::LightingSpec {
        serde_json::from_value(serde_json::json!({
            "zone": "Combined",
            "modes": ["Off", "Static", "Cycling", "Breathing single"],
            "color": "#00FF00",
            "colorModes": ["Static", "Breathing single"],
        }))
        .unwrap()
    }

    #[test]
    fn the_strip_shows_the_color_only_for_effects_that_use_it() {
        let pink = [255, 0, 216];
        assert_eq!(strip_color(&spec(), Some("Static"), pink), Some(pink));
        assert_eq!(strip_color(&spec(), Some("Breathing single"), pink), Some(pink));
        assert_eq!(strip_color(&spec(), Some("Off"), pink), Some(UNLIT));
        assert_eq!(strip_color(&spec(), Some("Cycling"), pink), None);
        assert_eq!(strip_color(&spec(), None, pink), None);
    }

    #[test]
    fn an_edit_wins_over_the_stored_color() {
        let mut edit = LightEdit::default();
        assert_eq!(Slot::First.of(&edit, &spec()), [0, 255, 0]);
        assert_eq!(Slot::Second.of(&edit, &spec()), [0, 0, 255]);
        edit.color = Some("#ff00d8".into());
        assert_eq!(Slot::First.of(&edit, &spec()), [255, 0, 216]);
    }

    #[test]
    fn every_preset_is_a_color() {
        for color in LIGHT_SWATCHES {
            assert_eq!(hex(parse_hex(color).unwrap()), color);
        }
    }
}
