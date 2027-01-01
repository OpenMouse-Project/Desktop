use super::controls::{ALL_ZONES, LIGHT_SWATCHES};
use super::*;
use crate::lights::{self, Hsv, Rgb, Strip, hex, parse_hex, region};
use gpui_kit::component::input::{Input, InputEvent};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const FIELD: f32 = 150.0;
const FIELD_WIDTH: f32 = 320.0;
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
    live_sent_at: Option<std::time::Instant>,
    live_last_color: Option<Rgb>,
    shade: Option<(Rgb, Arc<RenderImage>)>,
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
    rainbow: Option<Arc<RenderImage>>,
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

fn hex_digits(color: Rgb) -> String {
    hex(color)[1..].to_ascii_uppercase()
}

fn is_whole_hex(text: &str) -> bool {
    text.trim().trim_start_matches('#').len() == 6 && parse_hex(text).is_some()
}

fn drawable(mut picture: image::RgbaImage) -> Arc<RenderImage> {
    for px in picture.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))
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

impl LightPanel {
    pub(super) fn is_dragging_light(&self) -> bool {
        self.pickers.iter().any(|p| p.grabbed.is_some())
    }

    fn drop_pickers(&mut self, window: &mut Window) {
        for (_, old) in self.pickers.drain(..).filter_map(|picker| picker.shade) {
            let _ = window.drop_image(old);
        }
    }
}

impl LightPicker {
    fn shade(&mut self, window: &mut Window) {
        let pure = self.hsv.pure();
        if self.shade.as_ref().is_some_and(|(shown, _)| *shown == pure) {
            return;
        }
        let next = drawable(lights::field(pure, FIELD_WIDTH as u32, FIELD as u32));
        if let Some((_, old)) = self.shade.replace((pure, next)) {
            let _ = window.drop_image(old);
        }
    }

    fn show(&mut self, color: Rgb, window: &mut Window, cx: &mut Context<AppView>) {
        self.color = color;
        self.hsv = self.hsv.follow(color);
        self.write(window, cx);
    }

    fn write(&self, window: &mut Window, cx: &mut Context<AppView>) {
        let text = self.text();
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn text(&self) -> String {
        hex_digits(self.color)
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
        let tile_idx = if editing.is_some() { self.profile_target()? } else { self.devices.selected };
        let tile = self.devices.tiles.get(tile_idx)?;
        let TileStatus::Connected(r) = &tile.status else { return None };
        let spec = self.light_spec(r)?;
        let game = editing.as_ref().map(|(game, _)| game.as_str()).unwrap_or_default();
        let owner = format!("{}/{}/{game}", tile.key, spec.zone.as_deref().unwrap_or_default());
        let edit = self.light_edit(&spec);
        let whole = editing.is_some()
            || self.devices.light_zone.as_deref().is_none_or(|zone| zone == ALL_ZONES)
            || r.tabs.lighting.as_ref().is_some_and(|first| first.zone == spec.zone);
        let art = tile.art.as_ref().map(|art| &art.path).filter(|path| whole && tile.stock_art.as_ref() == Some(*path)).cloned();
        Some(OpenLight { owner, spec, edit, art })
    }

    fn picked_light(&self) -> Option<OpenLight> {
        self.open_light().filter(|open| open.owner == self.light.owner)
    }

    fn light_settled(&self) -> bool {
        self.editing_profile().is_some()
            || self.devices.writing.as_deref() != Some("lighting")
                && !self.devices.queued.iter().any(|q| matches!(q, Queued::Setting { action: "lighting", .. }))
    }

    pub(super) fn ensure_light_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_light() else {
            self.light.drop_pickers(window);
            let old = std::mem::take(&mut self.light);
            for image in old.picture.map(|(_, image)| image).into_iter().chain(old.rainbow) {
                let _ = window.drop_image(image);
            }
            return;
        };
        if self.light.owner != open.owner {
            self.light.owner = open.owner;
            self.light.drop_pickers(window);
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
        for picker in &mut self.light.pickers {
            picker.shade(window);
        }
        self.light.rainbow.get_or_insert_with(|| drawable(lights::rainbow(BAR as u32, FIELD as u32)));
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
        let next = wanted.zip(strip).and_then(|(color, strip)| Some((color, drawable(strip.lit(color)?))));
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
        let text = hex_digits(color);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let events = cx.subscribe_in(&input, window, move |this: &mut Self, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.take_typed_light(slot, window, cx),
            InputEvent::Blur if window.is_window_active() || is_whole_hex(&input.read(cx).value()) => this.take_typed_light(slot, window, cx),
            _ => {}
        });
        LightPicker {
            slot,
            hsv: Hsv::of(color),
            color,
            grabbed: None,
            live_sent_at: None,
            live_last_color: None,
            shade: None,
            field: Default::default(),
            bar: Default::default(),
            input,
            _events: events,
        }
    }

    fn take_typed_light(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.light.pickers.iter().find(|p| p.slot == slot && p.grabbed.is_none()) else { return };
        let text = picker.input.read(cx).value();
        match parse_hex(&text) {
            Some(color) if color != picker.color => self.pick_light(slot, color, window, cx),
            _ if text.as_str() != picker.text() => picker.write(window, cx),
            _ => {}
        }
    }

    fn save_light(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let Some(color) = self.light.pickers.iter().find(|p| p.slot == slot).map(|p| hex(p.color)) else { return };
        let saved = &mut self.settings.light_colors;
        if saved.len() < SAVED && !saved.contains(&color) {
            saved.push(color);
            self.settings.save();
            cx.notify();
        }
    }

    fn pick_light(&mut self, slot: Slot, color: Rgb, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) {
            picker.show(color, window, cx);
        }
        if self.editing_profile().is_none()
            && self.devices.tiles.get(self.devices.selected).is_some_and(Tile::is_tartarus)
        {
            self.send_live_light_preview(slot, color, cx);
        } else {
            self.write_light(slot, color, cx);
        }
    }

    fn write_light(&mut self, slot: Slot, color: Rgb, cx: &mut Context<Self>) {
        let Some(open) = self.picked_light() else { return };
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
            picker.live_sent_at = None;
            picker.live_last_color = None;
        }
        self.drag_light(slot, position, window, cx);
    }

    fn drag_light(&mut self, slot: Slot, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut live_color: Option<Rgb> = None;
        let can_live = self.editing_profile().is_none()
            && self.devices.writing.is_none()
            && (self.settings.instant_apply
                || self.devices.tiles.get(self.devices.selected).is_some_and(Tile::is_tartarus));
        {
            let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) else { return };
            if !picker.follow(position) {
                return;
            }
            picker.write(window, cx);
            if can_live {
                let now = std::time::Instant::now();
                let due = picker.live_sent_at.is_none_or(|at| now.duration_since(at) >= Duration::from_millis(65));
                if due && picker.live_last_color != Some(picker.color) {
                    picker.live_sent_at = Some(now);
                    picker.live_last_color = Some(picker.color);
                    live_color = Some(picker.color);
                }
            }
        }
        if let Some(color) = live_color {
            self.send_live_light_preview(slot, color, cx);
        }
        cx.notify();
    }

    fn send_live_light_preview(&mut self, slot: Slot, color: Rgb, cx: &mut Context<Self>) {
        let Some(open) = self.picked_light() else { return };
        let hex_val = Some(hex(color));
        match slot {
            Slot::First => self.devices.staged.light.color = hex_val,
            Slot::Second => self.devices.staged.light.color2 = hex_val,
        }
        let value = self.effective_lighting(&open.spec);
        self.devices.staged.light = LightEdit::default();
        self.write_setting("lighting", value, cx);
    }

    fn drop_light(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let Some(picker) = self.light.pickers.iter_mut().find(|p| p.slot == slot) else { return };
        if picker.grabbed.take().is_some() {
            let color = picker.color;
            let already_sent = picker.live_last_color == Some(color);
            picker.live_sent_at = None;
            picker.live_last_color = None;
            let auto_save_live = self.editing_profile().is_none()
                && (self.settings.instant_apply
                    || self.devices.tiles.get(self.devices.selected).is_some_and(Tile::is_tartarus));
            if auto_save_live {
                if !already_sent {
                    self.send_live_light_preview(slot, color, cx);
                } else {
                    self.devices.staged.light = LightEdit::default();
                }
            } else {
                self.write_light(slot, color, cx);
            }
            cx.notify();
        }
    }

    fn drag_area(&self, picker: &LightPicker, part: Part, cx: &mut Context<Self>) -> impl IntoElement {
        let (slot, grabbed, view) = (picker.slot, picker.grabbed == Some(part), cx.entity().downgrade());
        let moved = view.clone();
        let area = if part == Part::Field { picker.field.clone() } else { picker.bar.clone() };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                area.set(Some(bounds));
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = view.update(cx, |this, cx| {
                            this.drag_light(slot, event.position, window, cx);
                            this.drop_light(slot, cx);
                        });
                    }
                });
                if !grabbed {
                    return;
                }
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
        let backdrop = |image: &Arc<RenderImage>| img(image.clone()).absolute().top_0().left_0().size_full().rounded(round).object_fit(ObjectFit::Fill);
        let field = div()
            .id(slot.id("field"))
            .relative()
            .flex_1()
            .min_w(px(160.))
            .max_w(px(FIELD_WIDTH))
            .h(px(FIELD))
            .cursor(CursorStyle::Crosshair)
            .children(picker.shade.as_ref().map(|(_, image)| backdrop(image)))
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
        let bar = div()
            .id(slot.id("hue"))
            .relative()
            .flex_none()
            .w(px(BAR))
            .h(px(FIELD))
            .cursor_pointer()
            .children(self.light.rainbow.as_ref().map(backdrop))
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
            .child(
                div()
                    .child(Input::new(&picker.input).small().prefix(div().text_color(muted).child("#")))
                    .on_mouse_down_out(cx.listener(move |this, _, window, cx| this.take_typed_light(slot, window, cx))),
            )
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
                .on_click(cx.listener(move |this, _, _, cx| this.save_light(slot, cx))),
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
        let swatch = div()
            .id(id.clone())
            .cursor_pointer()
            .size(px(28.))
            .rounded_full()
            .border_2()
            .border_color(if selected { cx.theme().foreground } else { Hsla { a: 0.0, ..paint(fill) } })
            .bg(paint(fill))
            .on_click(cx.listener(move |this, _, window, cx| this.pick_light(slot, fill, window, cx)));
        if !own {
            return swatch.into_any_element();
        }
        let removed = color.to_string();
        let remove = div()
            .id(slot.id(&format!("badge-{color}")))
            .absolute()
            .top(px(-7.))
            .right(px(-7.))
            .rounded_full()
            .bg(Hsla { a: 1.0, ..cx.theme().background })
            .opacity(0.)
            .group_hover(id.clone(), |style| style.opacity(1.))
            .hover(|style| style.opacity(1.))
            .child(
                Button::new(slot.id(&format!("remove-{color}")))
                    .ghost()
                    .size(px(18.))
                    .p_0()
                    .rounded(px(9.))
                    .child(Icon::new(IconName::X).size(px(11.)))
                    .tooltip(crate::i18n::t("Remove color"))
                    .accessibility_label(crate::i18n::t("Remove color"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.settings.light_colors.retain(|c| *c != removed);
                        this.settings.save();
                        cx.notify();
                    })),
            );
        div().relative().group(id).child(swatch).child(remove).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::controls::LIGHT_SWATCHES;
    use super::super::device_state::LightEdit;
    use super::{Slot, UNLIT, is_whole_hex, strip_color};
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
    fn a_half_typed_color_waits_when_the_window_loses_focus() {
        assert!(["00AAFF", "#00aaff", " 00AAFF "].iter().all(|text| is_whole_hex(text)));
        assert!(["", "00A", "00AAF", "00AAFG", "00AAFF0"].iter().all(|text| !is_whole_hex(text)));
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
    fn a_game_profile_shows_its_own_effect_over_an_unsaved_one() {
        let mouse = "046d:c095";
        let mut view = super::AppView::new();
        view.devices.tiles = vec![super::Tile::test_mouse(mouse, Some(spec()))];
        view.devices.staged.light.mode = Some("Cycling".into());
        view.devices.staged.light.speed = Some(1000.0);
        let saved = crate::profiles::GameProfile {
            lighting: Some(serde_json::json!({ "mode": "Static", "color": "#ff00d8", "speed": 5000.0 })),
            ..Default::default()
        };
        view.profiles.set("steam-1", mouse, saved, false);
        assert_eq!(view.light_edit(&spec()).mode.as_deref(), Some("Cycling"));
        view.page = super::Page::Games;
        view.profile_editor = Some("steam-1".into());
        let shown = view.light_edit(&spec());
        assert_eq!((shown.mode.as_deref(), shown.color.as_deref(), shown.speed), (Some("Static"), Some("#ff00d8"), Some(5000.0)));
        view.profile_editor = Some("steam-2".into());
        assert_eq!(view.light_edit(&spec()).mode, spec().mode);
    }

    #[test]
    fn a_game_profile_leaves_the_lighting_tab_only_for_a_mouse_without_lighting() {
        use super::{DeviceTab, TileStatus};
        let mut view = super::AppView::new();
        view.devices.tiles = vec![super::Tile::test_mouse("a", Some(spec())), super::Tile::test_mouse("b", None)];
        let shown = |view: &mut super::AppView, selected: usize| {
            (view.devices.selected, view.devices.tab) = (selected, DeviceTab::Lighting);
            view.leave_missing_tab();
            view.devices.tab
        };
        assert!(shown(&mut view, 0) == DeviceTab::Lighting);
        assert!(shown(&mut view, 1) == DeviceTab::Performance);
        view.devices.tiles[1].status = TileStatus::Connecting;
        assert!(shown(&mut view, 1) == DeviceTab::Lighting);
    }

    #[test]
    fn every_preset_is_a_color() {
        for color in LIGHT_SWATCHES {
            assert_eq!(hex(parse_hex(color).unwrap()), color);
        }
    }

    #[test]
    fn a_color_picked_for_one_mouse_is_not_saved_for_another() {
        use super::{DeviceTab, Page, Tile};
        let mut view = super::AppView::new();
        view.devices.tiles = vec![Tile::test_mouse("a", Some(spec())), Tile::test_mouse("b", Some(spec()))];
        view.page = Page::Games;
        view.profile_editor = Some("one".into());
        view.profile_device = Some("a".into());
        view.devices.tab = DeviceTab::Lighting;
        view.follow_profile_target();
        view.light.owner = view.open_light().unwrap().owner;
        assert!(view.picked_light().is_some());
        view.profile_device = Some("b".into());
        view.follow_profile_target();
        assert!(view.open_light().is_some() && view.picked_light().is_none());
        view.profile_device = Some("a".into());
        view.follow_profile_target();
        view.profile_editor = Some("two".into());
        assert!(view.open_light().is_some() && view.picked_light().is_none());
    }
}
