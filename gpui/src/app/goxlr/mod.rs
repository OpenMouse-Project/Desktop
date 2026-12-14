//! The GoXLR plugin's page: the controls of goxlr-utility's UI, drawn natively.
//! The engine (`openmouse_goxlr`) drives the device; this view reads its
//! status snapshot and sends it commands.

use super::widgets::panel;
use gpui_kit::assets::IconName;
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar, ScrollbarMode};
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{h_flex, ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use openmouse_goxlr::ipc::{DaemonRequest, DaemonResponse, DaemonStatus, GoXLRCommand, MixerStatus};
use openmouse_goxlr::types::*;
pub(super) use openmouse_goxlr::types::Button as GxButton;
use openmouse_goxlr::IntoEnumIterator;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

mod effects;
mod labels;
mod lighting;
mod mic;
mod mixer;
mod picture;
mod sampler;
mod system;

pub(super) use labels::*;

const PICTURE_OVERHANG: f32 = 50.0;
const PICTURE_ROW: f32 = 240.0;
const TAB_CHROME: f32 = 84.0;
/// Room kept for the tab panel from the start, about the tallest tab
/// (Microphone, Configuration), so opening one does not move the cards.
const TAB_AREA: f32 = 428.0;
const TAB_BAR: f32 = 12.0;
const SAVED_SHOWN: Duration = Duration::from_millis(1800);
pub(super) const FILES_CHROME: f32 = 112.0;

pub(in crate::app) const DRIVER_URL: &str = "https://www.tc-helicon.com/downloads.html";

pub(super) fn tr(english: &str) -> &str {
    crate::i18n::lookup(english).unwrap_or(english)
}

pub(super) fn trf(template: &str, args: &[&str]) -> String {
    let mut out = String::new();
    for (index, part) in tr(template).split("{}").enumerate() {
        if index > 0 {
            out.push_str(args.get(index - 1).copied().unwrap_or_default());
        }
        out.push_str(part);
    }
    out
}

pub(super) enum Act {
    Cmd(GoXLRCommand),
    Req(DaemonRequest),
}

impl From<GoXLRCommand> for Act {
    fn from(command: GoXLRCommand) -> Self {
        Act::Cmd(command)
    }
}

impl From<DaemonRequest> for Act {
    fn from(request: DaemonRequest) -> Self {
        Act::Req(request)
    }
}

macro_rules! acts {
    ($($command:expr),* $(,)?) => { vec![$(Act::from($command)),*] };
}
pub(super) use acts;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Mic,
    Mixer,
    Configuration,
    Effects,
    Sampler,
    Lighting,
    Routing,
    System,
}

impl Tab {
    const ALL: [Tab; 8] = [Tab::Mic, Tab::Mixer, Tab::Configuration, Tab::Effects, Tab::Sampler, Tab::Lighting, Tab::Routing, Tab::System];

    fn label(self) -> &'static str {
        match self {
            Tab::Mic => "Microphone",
            Tab::Mixer => "Mixer",
            Tab::Configuration => "Configuration",
            Tab::Effects => "Effects",
            Tab::Sampler => "Sampler",
            Tab::Lighting => "Lighting",
            Tab::Routing => "Routing",
            Tab::System => "System",
        }
    }

    fn full_only(self) -> bool {
        matches!(self, Tab::Effects | Tab::Sampler)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LightTab {
    Global,
    Mixer,
    Mutes,
    Effects,
    Sampler,
    Cough,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FilesTab {
    Profiles,
    Samples,
    Presets,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Sheet {
    MicSetup,
    PresetRename,
    PresetLibrary,
    AddSample,
    NewProfile { mic: bool },
    Device,
    Firmware,
    Settings,
}

struct SliderEntry {
    state: Entity<SliderState>,
    range: (f32, f32, f32),
    synced: f32,
    live: Option<f32>,
    pending: Option<f32>,
    commit: Rc<dyn Fn(f32) -> Vec<Act>>,
    _sub: Subscription,
}

struct ColourEntry {
    state: Entity<ColorPickerState>,
    synced: String,
    commit: Rc<dyn Fn(String) -> Vec<Act>>,
    _subs: [Subscription; 2],
}

struct InputEntry {
    state: Entity<InputState>,
    synced: String,
}

struct Ask {
    title: String,
    detail: String,
    answer: &'static str,
    acts: Vec<Act>,
}

pub struct GoxlrPanel {
    snap: openmouse_goxlr::Snapshot,
    picked_serial: Option<String>,
    pub(super) tab: Tab,
    pub(super) fader: FaderName,
    pub(super) light: LightTab,
    pub(super) files: FilesTab,
    pub(super) sheet: Option<Sheet>,
    pub(super) sampler_button: SampleButtons,
    pub(super) sample_index: usize,
    pub(super) expanded: HashSet<&'static str>,
    pub(super) picks: HashMap<&'static str, String>,
    sliders: HashMap<String, SliderEntry>,
    colours: HashMap<String, ColourEntry>,
    inputs: HashMap<String, InputEntry>,
    pub(super) mic_level: Option<f64>,
    mic_target: Option<f64>,
    pub(super) tone_b: bool,
    ask: Option<Ask>,
    /// What the pictures show, and one picture per animation step (None: still).
    picture: Option<(PictureKey, HashMap<Option<u32>, Arc<RenderImage>>)>,
    dragging: Option<(usize, Option<u8>)>,
    level_tick: u8,
    hover: Option<picture::Area>,
    blink_off: bool,
    glow_frame: Option<u32>,
    picture_bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    page_h: Rc<std::cell::Cell<Option<f32>>>,
    tab_need: Rc<std::cell::Cell<f32>>,
    pub(super) row_h: f32,
    picture_drawn_h: f32,
    error: Option<(u64, String)>,
    error_seq: u64,
    pub(super) saved: Option<(String, u64)>,
    tab_scroll: ScrollHandle,
    _poll: Task<()>,
}

impl GoxlrPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let Ok(level_for) = this.update(cx, |panel, cx| {
                if openmouse_goxlr::revision() != panel.snap.revision {
                    panel.snap = openmouse_goxlr::snapshot();
                    cx.notify();
                }
                let blinking = panel.mixer().is_some_and(|m| picture::blinks(&m));
                let off = blinking && std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() / 500) % 2 == 1;
                if off != panel.blink_off {
                    panel.blink_off = off;
                    cx.notify();
                }
                let animating = panel.mixer().is_some_and(|m| {
                    m.lighting.animation.supported && !matches!(m.lighting.animation.mode, AnimationMode::None | AnimationMode::Ripple)
                });
                let frame = animating.then(|| {
                    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                    // Wraps daily (one hop in the colours), so the seconds
                    // stay small enough for an f32 to tell frames apart.
                    (ms * picture::GLOW_FPS as u128 / 1000 % (picture::GLOW_FPS as u128 * 86_400)) as u32
                });
                if frame != panel.glow_frame {
                    panel.glow_frame = frame;
                    cx.notify();
                }
                if let Some(target) = panel.mic_target {
                    let shown = panel.mic_level.unwrap_or(target);
                    let next = shown + (target - shown) * if target > shown { 0.5 } else { 0.12 };
                    if panel.mic_level.is_none() || (next - shown).abs() > 0.01 {
                        panel.mic_level = Some(next);
                        cx.notify();
                    }
                }
                panel.level_tick = (panel.level_tick + 1) % 4;
                (panel.level_tick == 0 && panel.wants_mic_level()).then(|| panel.serial()).flatten()
            }) else {
                break;
            };
            if let Some(serial) = level_for {
                if let Ok(DaemonResponse::MicLevel(level)) = openmouse_goxlr::request(DaemonRequest::GetMicLevel(serial.clone())).await {
                    let _ = this.update(cx, |panel, _| {
                        if panel.serial().as_ref() == Some(&serial) {
                            panel.mic_target = Some(level);
                        }
                    });
                }
            }
        });
        Self {
            snap: openmouse_goxlr::snapshot(),
            picked_serial: None,
            tab: Tab::Mixer,
            fader: FaderName::A,
            light: LightTab::Global,
            files: FilesTab::Profiles,
            sheet: None,
            sampler_button: SampleButtons::TopLeft,
            sample_index: 0,
            expanded: HashSet::new(),
            picks: HashMap::new(),
            sliders: HashMap::new(),
            colours: HashMap::new(),
            inputs: HashMap::new(),
            mic_level: None,
            mic_target: None,
            tone_b: false,
            ask: None,
            picture: None,
            hover: None,
            dragging: None,
            level_tick: 0,
            blink_off: false,
            glow_frame: None,
            picture_bounds: Rc::new(std::cell::Cell::new(None)),
            page_h: Rc::new(std::cell::Cell::new(None)),
            tab_need: Rc::new(std::cell::Cell::new(TAB_AREA)),
            row_h: PICTURE_ROW,
            picture_drawn_h: 0.0,
            error: None,
            error_seq: 0,
            saved: None,
            tab_scroll: ScrollHandle::new(),
            _poll: poll,
        }
    }

    fn wants_mic_level(&self) -> bool {
        self.tab == Tab::Mic || self.sheet == Some(Sheet::MicSetup)
    }

    fn serials(&self) -> Vec<String> {
        let mut serials: Vec<String> = self.snap.status.as_ref().map(|s| s.mixers.keys().cloned().collect()).unwrap_or_default();
        serials.sort();
        serials
    }

    pub(super) fn serial(&self) -> Option<String> {
        let serials = self.serials();
        match &self.picked_serial {
            Some(picked) if serials.contains(picked) => Some(picked.clone()),
            _ => serials.into_iter().next(),
        }
    }

    fn mixer(&self) -> Option<MixerStatus> {
        let serial = self.serial()?;
        self.snap.status.as_ref()?.mixers.get(&serial).cloned()
    }

    fn picture_point(&self, position: Point<Pixels>, mini: bool) -> Option<(f32, f32)> {
        let bounds = self.picture_bounds.get()?;
        let (w, h) = picture::areas(mini).size;
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let scale = (bw / w).min(bh / h);
        let left = f32::from(bounds.origin.x) + (bw - w * scale) / 2.0;
        let top = f32::from(bounds.origin.y) + (bh - h * scale) / 2.0;
        Some(((f32::from(position.x) - left) / scale, (f32::from(position.y) - top) / scale))
    }

    fn area_at(&self, position: Point<Pixels>) -> Option<picture::Area> {
        let mini = self.mixer().is_some_and(|m| is_mini(&m));
        let (x, y) = self.picture_point(position, mini)?;
        picture::areas(mini).at(x, y)
    }

    fn picture_click(&mut self, area: picture::Area, lighting: bool, cx: &mut Context<Self>) {
        use picture::Area;
        if let Area::Channel(n) = area {
            if let Some(fader) = FaderName::iter().nth(n - 1) {
                self.fader = fader;
            }
        }
        self.sheet = None;
        if lighting {
            self.light = match area {
                Area::Channel(_) => LightTab::Mixer,
                Area::Cough => LightTab::Cough,
                Area::Preset(_) | Area::Effects => LightTab::Effects,
                Area::Bank(_) | Area::Sampler => LightTab::Sampler,
            };
            self.tab = Tab::Lighting;
        } else {
            match area {
                Area::Channel(_) | Area::Cough => self.tab = Tab::Configuration,
                Area::Preset(n) => {
                    self.tab = Tab::Effects;
                    if let Some(preset) = EffectBankPresets::iter().nth(n - 1) {
                        self.send(acts![GoXLRCommand::SetActiveEffectPreset(preset)], cx);
                    }
                }
                Area::Effects => self.tab = Tab::Effects,
                Area::Bank(b) => {
                    self.tab = Tab::Sampler;
                    if let Some(bank) = SampleBank::iter().find(|bank| bank.to_string().starts_with(b)) {
                        self.send(acts![GoXLRCommand::SetActiveSamplerBank(bank)], cx);
                    }
                }
                Area::Sampler => self.tab = Tab::Sampler,
            }
        }
        cx.notify();
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((n, last)) = self.dragging else { return };
        let Some(mixer) = self.mixer() else { return };
        let mini = is_mini(&mixer);
        let Some((_, y)) = self.picture_point(position, mini) else { return };
        let Some(volume) = picture::areas(mini).volume_at(n, y) else { return };
        if last == Some(volume) {
            return;
        }
        self.dragging = Some((n, Some(volume)));
        let Some(fader) = FaderName::iter().nth(n - 1) else { return };
        let channel = mixer.fader_status[fader].channel;
        self.send(acts![GoXLRCommand::SetVolume(channel, volume)], cx);
    }

    fn picture_wheel(&mut self, area: picture::Area, up: bool, cx: &mut Context<Self>) {
        let (picture::Area::Channel(n), Some(mixer)) = (area, self.mixer()) else { return };
        let Some(fader) = FaderName::iter().nth(n - 1) else { return };
        let channel = mixer.fader_status[fader].channel;
        let now = mixer.levels.volumes[channel] as i32;
        let next = (now + if up { 10 } else { -10 }).clamp(0, 255) as u8;
        if next as i32 != now {
            self.send(acts![GoXLRCommand::SetVolume(channel, next)], cx);
        }
    }

    fn render_picture(&mut self, ctx: &Ctx, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let image = self.picture_for(ctx, window);
        let bounds = self.picture_bounds.clone();
        let (w, h) = picture::areas(ctx.mini).size;
        div()
            .id("goxlr-picture")
            .relative()
            .h(px(self.row_h + PICTURE_OVERHANG))
            .w(px((self.row_h + PICTURE_OVERHANG) * w / h))
            .flex_none()
            .when(self.hover.is_some(), |d| d.cursor_pointer())
            .children(image.map(|image| img(image).size_full().object_fit(ObjectFit::Contain)))
            // Pinned to the top left: an absolute box left in place sits after
            // the image, a picture height too low, and clicks missed.
            .child(canvas(|_, _, _| {}, move |b, _, _, _| bounds.set(Some(b))).absolute().top_0().left_0().size_full())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.dragging.is_some() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_to(event.position, cx);
                        return;
                    }
                    this.dragging = None;
                }
                let hover = this.area_at(event.position);
                if hover != this.hover {
                    this.hover = hover;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.hover.is_some() {
                    this.hover = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                match this.area_at(event.position) {
                    Some(picture::Area::Channel(n)) => {
                        if let Some(fader) = FaderName::iter().nth(n - 1) {
                            this.fader = fader;
                        }
                        this.dragging = Some((n, None));
                        this.drag_to(event.position, cx);
                        cx.notify();
                    }
                    Some(area) => this.picture_click(area, false, cx),
                    None => {}
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = None))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if let Some(area) = this.area_at(event.position) {
                    this.picture_click(area, true, cx);
                }
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                if let Some(area @ picture::Area::Channel(_)) = this.area_at(event.position) {
                    let dy = f32::from(event.delta.pixel_delta(window.line_height()).y);
                    if dy != 0.0 {
                        cx.stop_propagation();
                        this.picture_wheel(area, dy > 0.0, cx);
                    }
                }
            }))
            .into_any_element()
    }

    pub fn pick_serial(&mut self, serial: String, cx: &mut Context<Self>) {
        self.picked_serial = Some(serial);
        self.saved = None;
        self.mic_level = None;
        self.mic_target = None;
        self.sliders.clear();
        self.colours.clear();
        self.inputs.clear();
        cx.notify();
    }

    pub(super) fn send(&mut self, acts: Vec<Act>, cx: &mut Context<Self>) {
        self.send_then(acts, None, cx);
    }

    pub(super) fn save(&mut self, key: String, acts: Vec<Act>, cx: &mut Context<Self>) {
        self.send_then(acts, Some(key), cx);
    }

    fn send_then(&mut self, acts: Vec<Act>, saved: Option<String>, cx: &mut Context<Self>) {
        let Some(serial) = self.serial() else { return };
        let requests: Vec<DaemonRequest> = acts
            .into_iter()
            .map(|act| match act {
                Act::Cmd(command) => DaemonRequest::Command(serial.clone(), command),
                Act::Req(request) => request,
            })
            .collect();
        self.request_then(requests, saved, cx);
    }

    pub(super) fn request(&mut self, requests: Vec<DaemonRequest>, cx: &mut Context<Self>) {
        self.request_then(requests, None, cx);
    }

    fn request_then(&mut self, requests: Vec<DaemonRequest>, saved: Option<String>, cx: &mut Context<Self>) {
        let serial = self.serial();
        cx.spawn(async move |this, cx| {
            let mut failed = None;
            for request in requests {
                if let Err(error) = openmouse_goxlr::request(request).await {
                    failed = Some(error);
                    break;
                }
            }
            // The status that follows a command lands within a few ms; let it
            // arrive before sliders stop showing where they were released.
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |panel, cx| {
                panel.snap = openmouse_goxlr::snapshot();
                for entry in panel.sliders.values_mut() {
                    entry.pending = None;
                }
                if let Some(error) = failed {
                    panel.show_error(trf("The GoXLR did not accept the change: {}", &[&error.to_string()]), cx);
                } else if let Some(key) = saved.filter(|_| panel.serial() == serial) {
                    panel.show_saved(key, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_saved(&mut self, key: String, cx: &mut Context<Self>) {
        self.error_seq += 1;
        let id = self.error_seq;
        self.saved = Some((key, id));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVED_SHOWN).await;
            let _ = this.update(cx, |panel, cx| {
                if panel.saved.as_ref().is_some_and(|(_, shown)| *shown == id) {
                    panel.saved = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn show_error(&mut self, text: String, cx: &mut Context<Self>) {
        self.error_seq += 1;
        let id = self.error_seq;
        self.error = Some((id, tr(&text).to_string()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |panel, cx| {
                if panel.error.as_ref().is_some_and(|(shown, _)| *shown == id) {
                    panel.error = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn confirm(&mut self, title: String, detail: &str, answer: &'static str, acts: Vec<Act>, cx: &mut Context<Self>) {
        self.ask = Some(Ask { title, detail: tr(detail).to_string(), answer, acts });
        cx.notify();
    }

    fn answer(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some(ask) = self.ask.take() else { return };
        cx.notify();
        if yes {
            self.send(ask.acts, cx);
        }
    }

    fn render_ask(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        let ask = self.ask.as_ref()?;
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("goxlr-ask-cancel").ghost().label(crate::i18n::t("Cancel")).on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
            .child(Button::new("goxlr-ask-yes").primary().label(tr(ask.answer)).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx))));
        let card = div()
            .w(px(420.))
            .max_w_full()
            .mx_4()
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(Hsla { a: 1.0, ..cx.theme().sidebar })
            .shadow_lg()
            .text_color(cx.theme().foreground)
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(ask.title.clone()))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(ask.detail.clone()))
            .child(buttons);
        Some(overlay(card, 2, window))
    }

    pub(super) fn upload(&mut self, kind: openmouse_goxlr::files::Kind, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let added = cx.background_executor().spawn(async move { openmouse_goxlr::files::add(kind, &path) }).await;
            let _ = this.update(cx, |panel, cx| match added {
                Ok(_) => cx.notify(),
                Err(error) => panel.show_error(trf("Upload failed: {}", &[&error.to_string()]), cx),
            });
        })
        .detach();
    }

    pub(in crate::app) fn release_pictures(&mut self, window: &mut Window) {
        for (_, old) in self.picture.take().into_iter().flat_map(|(_, images)| images) {
            let _ = window.drop_image(old);
        }
    }

    fn picture_for(&mut self, ctx: &Ctx, window: &mut Window) -> Option<Arc<RenderImage>> {
        let mut highlights = Vec::new();
        let channel = picture::Highlight::Channel(fader_number(self.fader));
        match self.tab {
            Tab::Configuration => highlights.extend([picture::Highlight::Cough, channel]),
            Tab::Lighting if self.light == LightTab::Mixer => highlights.push(channel),
            Tab::Lighting if self.light == LightTab::Cough => highlights.push(picture::Highlight::Cough),
            _ => {}
        }
        let preset = ctx.mixer.effects.as_ref().map(|e| picture::Highlight::Preset(index_of(e.active_preset) + 1));
        let bank = ctx.mixer.sampler.as_ref().and_then(|s| s.active_bank.to_string().chars().next()).map(picture::Highlight::Bank);
        match (self.tab, self.light) {
            (Tab::Effects, _) | (Tab::Lighting, LightTab::Effects) => highlights.extend(preset),
            (Tab::Sampler, _) | (Tab::Lighting, LightTab::Sampler) => highlights.extend(bank),
            _ => {}
        }
        let hover = self.hover.and_then(|area| picture::highlight_of(area, ctx.mixer));
        let revision = self.snap.revision;
        let blink_off = self.blink_off;
        let glow = self.glow_frame.and_then(|frame| picture::glow_step(ctx.mixer, frame));
        let key = (revision, ctx.serial.clone(), highlights.clone(), hover, blink_off);
        let same_size = (self.picture_drawn_h - (self.row_h + PICTURE_OVERHANG)).abs() < 1.0;
        let fresh = self.dragging.is_none() && same_size && self.picture.as_ref().is_some_and(|(shown, _)| *shown == key);
        if !fresh {
            self.release_pictures(window);
        }
        if let Some(image) = self.picture.as_ref().and_then(|(_, images)| images.get(&glow)) {
            return Some(image.clone());
        }
        self.picture_drawn_h = self.row_h + PICTURE_OVERHANG;
        // Drawn at twice the size for sharpness, but smaller while an
        // animation redraws it every frame.
        let height = self.picture_drawn_h * window.scale_factor() * if glow.is_some() { 0.7 } else { 2.0 };
        let image = picture::render(ctx.mixer, ctx.mini, &highlights, hover, blink_off, glow, height)?;
        self.picture.get_or_insert_with(|| (key, HashMap::new())).1.insert(glow, image.clone());
        Some(image)
    }

    pub(super) fn is_open(&self, group: &'static str) -> bool {
        self.expanded.contains(group)
    }

    pub(super) fn toggle_open(&mut self, group: &'static str, cx: &mut Context<Self>) {
        if !self.expanded.remove(group) {
            self.expanded.insert(group);
        }
        cx.notify();
    }

    pub(super) fn pick(&self, key: &'static str) -> Option<&str> {
        self.picks.get(key).map(String::as_str)
    }

    pub(super) fn set_pick(&mut self, key: &'static str, value: impl Into<String>, cx: &mut Context<Self>) {
        self.picks.insert(key, value.into());
        cx.notify();
    }

    /// The utility's vertical slider card: label, rail, value bar. The write
    /// is sent on release, so a drag sends one command.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn vslider(
        &mut self,
        key: &str,
        label: &str,
        value: f32,
        range: (f32, f32, f32),
        format: &dyn Fn(f32) -> String,
        disabled: bool,
        commit: impl Fn(f32) -> Vec<Act> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (slider, shown) = self.slider_state(key, value, range, commit, window, cx);
        let tone = if disabled { cx.theme().muted_foreground } else if self.tone_b { cx.theme().warning } else { cx.theme().primary };
        div()
            .flex()
            .flex_col()
            .items_center()
            .flex_none()
            .w(px(92.))
            .pt(px(10.))
            .gap_2()
            .rounded_md()
            .overflow_hidden()
            .bg(surface(cx, 2))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .px_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_center()
                    .text_color(cx.theme().foreground)
                    .child(tr(label).to_string()),
            )
            .child(div().h(px(110.)).flex().justify_center().child(Slider::new(&slider).vertical().disabled(disabled).bg(tone).text_color(tone)))
            .child(value_bar(format(shown), tone, cx))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn hslider(
        &mut self,
        key: &str,
        value: f32,
        range: (f32, f32, f32),
        format: &dyn Fn(f32) -> String,
        disabled: bool,
        commit: impl Fn(f32) -> Vec<Act> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (slider, shown) = self.slider_state(key, value, range, commit, window, cx);
        let tone = if disabled { cx.theme().muted_foreground } else { cx.theme().primary };
        h_flex()
            .gap_2()
            .items_center()
            .w_full()
            .child(div().flex_1().min_w(px(80.)).child(Slider::new(&slider).disabled(disabled).bg(tone).text_color(tone)))
            .child(div().min_w(px(56.)).text_sm().font_weight(FontWeight::SEMIBOLD).text_right().text_color(tone).child(format(shown)))
            .into_any_element()
    }

    fn slider_state(
        &mut self,
        key: &str,
        value: f32,
        range: (f32, f32, f32),
        commit: impl Fn(f32) -> Vec<Act> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SliderState>, f32) {
        let value = value.clamp(range.0, range.1);
        if self.sliders.get(key).is_none_or(|entry| entry.range != range) {
            let state = cx.new(|_| slider_bounds(range).default_value(value));
            let owned = key.to_string();
            let sub = cx.subscribe(&state, move |this: &mut Self, _, event: &SliderEvent, cx| {
                let Some(entry) = this.sliders.get_mut(&owned) else { return };
                match event {
                    SliderEvent::Change(at) => {
                        entry.live = Some(at.end());
                        cx.notify();
                    }
                    SliderEvent::Release(at) => {
                        entry.live = None;
                        entry.synced = f32::NAN;
                        entry.pending = Some(at.end());
                        let acts = (entry.commit)(at.end());
                        this.send(acts, cx);
                    }
                }
            });
            self.sliders.insert(
                key.to_string(),
                SliderEntry { state, range, synced: value, live: None, pending: None, commit: Rc::new(|_| Vec::new()), _sub: sub },
            );
        }
        let entry = self.sliders.get_mut(key).expect("inserted above");
        entry.commit = Rc::new(commit);
        if entry.live.is_none() && entry.pending.is_none() && entry.synced != value {
            entry.state.update(cx, |state, cx| state.set_value(value, window, cx));
            entry.synced = value;
        }
        (entry.state.clone(), entry.live.or(entry.pending).unwrap_or(value))
    }

    pub(super) fn colour(
        &mut self,
        key: &str,
        title: &str,
        hex: &str,
        commit: impl Fn(String) -> Vec<Act> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hex = hex.trim_start_matches('#').to_ascii_uppercase();
        if !self.colours.contains_key(key) {
            let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(colour_of(&hex)));
            let owned = key.to_string();
            let sub = cx.subscribe(&state, move |this: &mut Self, _, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(picked)) = event else { return };
                let Some(entry) = this.colours.get_mut(&owned) else { return };
                let hex = hex_of(*picked);
                if hex == entry.synced {
                    return;
                }
                entry.synced = hex.clone();
                let acts = (entry.commit)(hex);
                this.send(acts, cx);
            });
            let live = cx.observe(&state, |_, _, cx| cx.notify());
            self.colours.insert(key.to_string(), ColourEntry { state, synced: hex.clone(), commit: Rc::new(|_| Vec::new()), _subs: [sub, live] });
        }
        let entry = self.colours.get_mut(key).expect("inserted above");
        entry.commit = Rc::new(commit);
        if entry.synced != hex {
            entry.state.update(cx, |state, cx| state.set_value(colour_of(&hex), window, cx));
            entry.synced = hex.clone();
        }
        let picker = entry.state.read(cx);
        let shown = if picker.is_open() { picker.displayed_color() } else { picker.value() }.unwrap_or_else(|| colour_of(&hex));
        widget(title, cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .child(div().w_full().h(px(40.)).rounded_md().border_1().border_color(cx.theme().border).bg(shown))
                    .child(ColorPicker::new(&entry.state).label(format!("#{hex}"))),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn text_action(
        &mut self,
        key: &str,
        placeholder: &str,
        initial: &str,
        button: &str,
        allow_empty: bool,
        submit: impl Fn(String) -> Vec<Act> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.inputs.contains_key(key) {
            let placeholder = tr(placeholder).to_string();
            let start = initial.to_string();
            let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(start));
            self.inputs.insert(key.to_string(), InputEntry { state, synced: initial.to_string() });
        }
        let entry = self.inputs.get_mut(key).expect("inserted above");
        if entry.synced != initial {
            let text = initial.to_string();
            entry.state.update(cx, |state, cx| state.set_value(text, window, cx));
            entry.synced = initial.to_string();
        }
        let state = entry.state.clone();
        let read = state.clone();
        h_flex()
            .gap_1p5()
            .items_center()
            .child(div().flex_1().min_w(px(120.)).child(Input::new(&state).small()))
            .child(gx_button(SharedString::from(format!("{key}-submit")), button, false, cx).on_click(cx.listener(move |this, _, _, cx| {
                let text = read.read(cx).value().trim().to_string();
                if text.is_empty() && !allow_empty {
                    return;
                }
                let acts = submit(text);
                this.send(acts, cx);
            })))
            .into_any_element()
    }

    pub(super) fn list<T: Copy + PartialEq + 'static>(
        &self,
        id: &str,
        options: Vec<(T, String, bool)>,
        current: Option<T>,
        pick: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let pick = Rc::new(pick);
        let mut list = div().flex().flex_col().gap_1p5().p_2();
        for (index, (value, label, disabled)) in options.into_iter().enumerate() {
            let on = current == Some(value);
            let pick = pick.clone();
            list = list.child(
                list_item(SharedString::from(format!("{id}-{index}")), label, on, disabled, cx)
                    .when(!disabled && !on, |row| row.on_click(cx.listener(move |this, _, _, cx| pick(this, value, cx)))),
            );
        }
        list
    }

    pub(super) fn radio<T: Copy + PartialEq + 'static>(
        &self,
        id: &str,
        title: &str,
        options: Vec<(T, String, bool)>,
        current: Option<T>,
        pick: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        widget(title, cx).child(self.list(id, options, current, pick, cx))
    }

    pub(super) fn check(
        &self,
        id: &str,
        label: &str,
        checked: bool,
        change: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let fg = if checked { cx.theme().primary_foreground } else { cx.theme().foreground };
        list_item(SharedString::from(id.to_string()), String::new(), checked, false, cx)
            .gap_2()
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .rounded_sm()
                    .border_1()
                    .border_color(fg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |b| b.child(Icon::new(IconName::Check).size(px(11.)).text_color(fg))),
            )
            .child(tr(label).to_string())
            .on_click(cx.listener(move |this, _, _, cx| change(this, !checked, cx)))
    }

    pub(super) fn action(&self, id: &str, label: &str, disabled: bool, acts: impl Fn() -> Vec<Act> + 'static, cx: &mut Context<Self>) -> Stateful<Div> {
        gx_button(SharedString::from(id.to_string()), label, disabled, cx).when(!disabled, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| {
                let next = acts();
                this.send(next, cx);
            }))
        })
    }

    pub(super) fn group(&self, title: &str, expando: Option<&'static str>, end: Option<AnyElement>, cx: &mut Context<Self>) -> Div {
        let mut head = h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .pt(px(14.))
            .pb(px(10.))
            .child(div().flex_1().text_sm().font_weight(FontWeight::SEMIBOLD).text_center().text_color(cx.theme().foreground).child(tr(title).to_string()));
        if let Some(end) = end {
            head = head.child(h_flex().gap_2().items_center().child(end));
        }
        let mut group = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap_1p5()
            .px_3()
            .pb_3()
            .rounded_md()
            .bg(surface(cx, 1))
            .child(head);
        if let Some(name) = expando {
            let open = self.is_open(name);
            group = group.pr(px(40.)).child(
                div()
                    .id(SharedString::from(format!("expand-{name}")))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(28.))
                    .rounded_r_md()
                    .bg(surface(cx, 3))
                    .hover(|strip| strip.bg(Hsla { a: 0.18, ..cx.theme().foreground }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(if open { IconName::ChevronLeft } else { IconName::ChevronRight }).size(px(16.)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(name, cx))),
            );
        }
        group
    }

    fn notice(&self, title: &str, body: &str, action: Option<AnyElement>, cx: &mut Context<Self>) -> Div {
        panel(cx)
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(tr(title).to_string()))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(tr(body).to_string()))
            .children(action)
    }

    fn render_unavailable(&self, status: Option<&Arc<DaemonStatus>>, cx: &mut Context<Self>) -> Div {
        if let Some(status) = status {
            let mut flashing: Vec<&String> = status.firmware.keys().collect();
            flashing.sort();
            if let Some(serial) = flashing.first() {
                return panel(cx)
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t("Firmware")))
                    .child(system::firmware_progress(self, serial, status, cx));
            }
        }
        match self.snap.reason {
            Some(openmouse_goxlr::REASON_UTILITY) => self.notice(
                "GoXLR Utility is running",
                "GoXLR Utility has the device open. Quit it from its tray icon and OpenMouse takes over within a few seconds.",
                None,
                cx,
            ),
            Some(openmouse_goxlr::REASON_OFFICIAL_APP) => self.notice(
                "The GoXLR App is running",
                "TC-Helicon's GoXLR App has the device open. Close it, including its tray icon, and OpenMouse takes over within a few seconds.",
                None,
                cx,
            ),
            Some(openmouse_goxlr::REASON_DRIVER_MISSING) => self.notice(
                "GoXLR driver missing",
                "Windows needs TC-Helicon's GoXLR driver to reach the device. Install it from TC-Helicon's downloads page, reconnect the GoXLR, and it is picked up within a few seconds.",
                Some(
                    gx_button("goxlr-driver", "Get the driver", false, cx)
                        .on_click(|_, _, cx| cx.open_url(DRIVER_URL))
                        .into_any_element(),
                ),
                cx,
            ),
            Some(openmouse_goxlr::REASON_ERROR) => self.notice(
                "GoXLR control could not start",
                "OpenMouse hit an error opening the GoXLR and tries again every few seconds. The app's log has the details.",
                None,
                cx,
            ),
            Some(openmouse_goxlr::REASON_STARTING) | None => {
                div().text_sm().text_color(cx.theme().muted_foreground).child(tr("Looking for a GoXLR…").to_string())
            }
            Some(_) => self.notice(
                "No GoXLR connected",
                "Connect a GoXLR or GoXLR Mini over USB and check that the TC-Helicon driver is installed.",
                None,
                cx,
            ),
        }
    }
}

impl Render for GoxlrPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.snap.status.clone();
        let serial = self.serial();
        let mixer = status.as_ref().zip(serial.as_ref()).and_then(|(s, serial)| s.mixers.get(serial).cloned());
        self.row_h = self.page_h.get().map_or(PICTURE_ROW, |h| (h - self.tab_need.get() - 8.0).max(PICTURE_ROW));
        let page_h = self.page_h.clone();
        let measure_page = canvas(|_, _, _| {}, move |bounds, _, window, _| {
            let height = bounds.size.height / px(1.);
            if page_h.get().is_none_or(|old| (old - height).abs() > 1.0) {
                page_h.set(Some(height));
                window.refresh();
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let mut root = div().relative().flex().flex_col().gap_2().w_full().flex_1().min_h_0().child(measure_page);
        if let Some((_, error)) = &self.error {
            root = root.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .text_sm()
                    .bg(Hsla { a: 0.14, ..cx.theme().danger })
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        let (Some(status), Some(serial), Some(mixer)) = (status, serial, mixer) else {
            let status = self.snap.status.clone();
            return root.child(self.render_unavailable(status.as_ref(), cx));
        };
        let mut mixer = mixer;
        if let Some((n, Some(volume))) = self.dragging {
            if let Some(fader) = FaderName::iter().nth(n - 1) {
                let channel = mixer.fader_status[fader].channel;
                mixer.levels.volumes[channel] = volume;
            }
        }
        let mini = is_mini(&mixer);
        let ctx = Ctx { serial, mixer: &mixer, status: &status, mini };

        let status_line = div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(trf(
                    "{} · Profile {} · Mic profile {}",
                    &[if mini { "GoXLR Mini" } else { "GoXLR" }, &mixer.profile_name, &mixer.mic_profile_name],
                ));
        let files = system::files_panel(self, &ctx, window, cx);
        let picture = self.render_picture(&ctx, window, cx);
        root = root.child(
            h_flex()
                .items_start()
                .gap(px(30.))
                .child(div().w(px(300.)).flex_none().flex().flex_col().gap_2().child(status_line).child(files))
                .child(div().flex_1().h(px(self.row_h)).flex().justify_center().items_end().child(picture)),
        );

        let tabs: Vec<(Tab, &str)> = Tab::ALL.into_iter().filter(|t| !(mini && t.full_only())).map(|t| (t, t.label())).collect();
        if !tabs.iter().any(|(t, _)| *t == self.tab) {
            self.tab = Tab::Mixer;
        }
        let strip = folder_tabs("goxlr-tab", &tabs, self.tab, false, |this, tab, cx| {
            this.tab = tab;
            this.sheet = None;
            cx.notify();
        }, cx);

        let content = folder_panel(cx).p_3();
        let sheet = self.sheet.map(|sheet| {
            let card = system::render_sheet(self, sheet, &ctx, window, cx);
            overlay(card, 1, window)
        });
        let body = match self.tab {
            Tab::Mixer => mixer::render_mixer(self, &ctx, window, cx),
            Tab::Configuration => mixer::render_configuration(self, &ctx, cx),
            Tab::Routing => mixer::render_routing(self, &ctx, cx),
            Tab::Mic => mic::render_mic(self, &ctx, window, cx),
            Tab::Effects => effects::render_effects(self, &ctx, window, cx),
            Tab::Sampler => sampler::render_sampler(self, &ctx, window, cx),
            Tab::Lighting => lighting::render_lighting(self, &ctx, window, cx),
            Tab::System => system::render_system(self, &ctx, cx),
        };
        let need = self.tab_need.clone();
        let measure_tab = canvas(|_, _, _| {}, move |bounds, _, window, _| {
            let height = bounds.size.height / px(1.) + TAB_CHROME;
            if height > need.get() + 1.0 {
                need.set(height);
                window.refresh();
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let body = div()
            .id("goxlr-tab-row")
            .w_full()
            // A flex row, so the row inside takes its full width and the
            // scroll handle sees how far it reaches past the card.
            .flex()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .child(div().relative().flex_none().min_w_full().child(body).child(measure_tab));
        let wide = self.tab_scroll.max_offset().x != px(0.);
        let ask = self.render_ask(window, cx);
        let content = content.flex_1().min_h_0().when(wide, |c| c.pb(px(TAB_BAR + 8.))).id("goxlr-tab-panel").overflow_y_scroll().child(body);
        let bar = div()
            .absolute()
            .left_3()
            .right_3()
            .bottom(px(3.))
            .h(px(TAB_BAR))
            .child(Scrollbar::horizontal(&self.tab_scroll).mode(ScrollbarMode::Always).viewport_from_layout());
        let card = div().relative().flex_1().min_h_0().flex().flex_col().child(content).child(bar);
        root.child(div().flex_1().min_h_0().flex().flex_col_reverse().child(card).child(strip)).children(sheet).children(ask)
    }
}

type PictureKey = (u64, String, Vec<picture::Highlight>, Option<picture::Highlight>, bool);

pub(super) struct Ctx<'a> {
    pub serial: String,
    pub mixer: &'a MixerStatus,
    pub status: &'a DaemonStatus,
    pub mini: bool,
}

pub(super) fn row() -> Div {
    h_flex().flex_none().gap(px(15.)).items_start()
}

pub(super) fn surface(cx: &App, level: u8) -> Hsla {
    let alpha = match level {
        1 => 0.04,
        2 => 0.07,
        3 => 0.11,
        _ => 0.16,
    };
    Hsla { a: alpha, ..cx.theme().foreground }
}

pub(super) fn widget(title: &str, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(184.))
        .rounded_md()
        .overflow_hidden()
        .bg(surface(cx, 2))
        .child(
            div()
                .px_2()
                .py(px(9.))
                .bg(surface(cx, 3))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_center()
                .text_color(cx.theme().foreground)
                .child(tr(title).to_string()),
        )
}

pub(super) fn list_item(id: SharedString, label: String, on: bool, disabled: bool, cx: &App) -> Stateful<Div> {
    let primary = cx.theme().primary;
    let hover = surface(cx, 4);
    div()
        .id(id)
        .flex()
        .items_center()
        .min_h(px(32.))
        .px(px(10.))
        .py(px(6.))
        .rounded_md()
        .text_sm()
        .when(on, |row| row.bg(primary).text_color(cx.theme().primary_foreground))
        .when(!on && !disabled, |row| row.bg(surface(cx, 3)).text_color(cx.theme().foreground).cursor_pointer().hover(move |row| row.bg(hover)))
        .when(disabled && !on, |row| row.bg(surface(cx, 1)).text_color(Hsla { a: 0.4, ..cx.theme().foreground }))
        .when(!label.is_empty(), |row| row.child(label))
}

fn overlay(card: impl IntoElement, priority: usize, window: &Window) -> AnyElement {
    let screen = window.viewport_size();
    deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .w(screen.width)
                .h(screen.height)
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.55 })
                .child(card),
        ),
    )
    .with_priority(priority)
    .into_any_element()
}

pub(super) fn gx_button(id: impl Into<ElementId>, label: &str, disabled: bool, cx: &App) -> Stateful<Div> {
    let hover = surface(cx, 4);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .min_h(px(32.))
        .px_3()
        .rounded_md()
        .bg(surface(cx, 3))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().foreground)
        .when(disabled, |b| b.opacity(0.5))
        .when(!disabled, |b| b.cursor_pointer().hover(move |b| b.bg(hover)))
        .child(tr(label).to_string())
}

pub(super) fn value_bar(text: String, tone: Hsla, cx: &App) -> Div {
    div()
        .w_full()
        .mt_1p5()
        .py(px(9.))
        .bg(surface(cx, 3))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_center()
        .text_color(tone)
        .child(text)
}

pub(super) fn folder_tabs<T: Copy + PartialEq + 'static>(
    id: &str,
    tabs: &[(T, &str)],
    active: T,
    small: bool,
    pick: impl Fn(&mut GoxlrPanel, T, &mut Context<GoxlrPanel>) + 'static,
    cx: &mut Context<GoxlrPanel>,
) -> Div {
    let accent = cx.theme().primary;
    let ground = cx.theme().background;
    let hover = surface(cx, 2);
    let pick = Rc::new(pick);
    // The panel's own top border is the line under the tabs; the strip goes
    // after the panel (flex_col_reverse) so the open tab paints over it.
    let mut strip = h_flex().items_end().when(!small, |s| s.px_2());
    for (index, (tab, label)) in tabs.iter().enumerate() {
        let (tab, on, pick) = (*tab, *tab == active, pick.clone());
        strip = strip.child(
            div()
                .id(SharedString::from(format!("{id}-{index}")))
                .when(!small, |t| t.flex_1().max_w(px(150.)))
                .min_h(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .px(px(if small { 12. } else { 16. }))
                .mb(px(-1.))
                .rounded_t_md()
                .border_1()
                .text_sm()
                .text_color(cx.theme().foreground)
                .when(on, |t| {
                    t.relative()
                        .border_color(accent)
                        .bg(ground)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().absolute().left(px(1.)).right(px(1.)).bottom_0().h(px(1.)).bg(ground))
                })
                .when(!on, |t| {
                    t.border_color(transparent_black())
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |t| t.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| pick(this, tab, cx)))
                })
                .child(tr(label).to_string()),
        );
    }
    strip
}

pub(super) fn folder_panel(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .border_1()
        .rounded_lg()
        .border_color(cx.theme().primary)
        .bg(cx.theme().background)
}

pub(super) fn seg<T: Copy + PartialEq + 'static>(
    id: &str,
    items: &[(T, String)],
    active: T,
    width: f32,
    on_tone: Hsla,
    pick: impl Fn(&mut GoxlrPanel, T, &mut Context<GoxlrPanel>) + 'static,
    cx: &mut Context<GoxlrPanel>,
) -> Div {
    let pick = Rc::new(pick);
    let hover = surface(cx, 4);
    let mut row = h_flex().gap(px(2.));
    let last = items.len().saturating_sub(1);
    for (index, (value, label)) in items.iter().enumerate() {
        let (value, on, pick) = (*value, *value == active, pick.clone());
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{index}")))
                .min_w(px(width))
                .px_3()
                .py_1p5()
                .flex()
                .justify_center()
                .text_sm()
                .when(index == 0, |b| b.rounded_l_md())
                .when(index == last, |b| b.rounded_r_md())
                .when(on, |b| b.bg(on_tone).text_color(cx.theme().primary_foreground).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |b| {
                    b.bg(surface(cx, 2))
                        .text_color(cx.theme().foreground)
                        .cursor_pointer()
                        .hover(move |b| b.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| pick(this, value, cx)))
                })
                .child(tr(label).to_string()),
        );
    }
    row
}

pub(super) fn big_button(id: &'static str, icon: IconName, title: &str, cx: &App) -> Stateful<Div> {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    div()
        .id(id)
        .group(id)
        .flex()
        .flex_col()
        .w(px(140.))
        .rounded_md()
        .overflow_hidden()
        .bg(surface(cx, 1))
        .cursor_pointer()
        .child(
            div()
                .h(px(120.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .group_hover(id, |d| d.bg(surface(cx, 3)).text_color(fg))
                .child(Icon::new(icon).size(px(44.))),
        )
        .child(
            div()
                .p(px(10.))
                .bg(surface(cx, 3))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_center()
                .text_color(fg)
                .group_hover(id, |d| d.bg(surface(cx, 4)))
                .child(tr(title).to_string()),
        )
}

pub(super) fn colour_of(hex: &str) -> Hsla {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    rgb(value).into()
}

pub(super) fn hex_of(colour: Hsla) -> String {
    let rgb = Rgba::from(colour);
    let part = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("{:02X}{:02X}{:02X}", part(rgb.r), part(rgb.g), part(rgb.b))
}

/// The Overview card's picture: the device painted as its page shows it, drawn
/// once per mixer (GPUI's own SVG loader misses the picture's styles).
pub(in crate::app) fn card_picture(serial: &str) -> Option<Arc<RenderImage>> {
    thread_local! {
        static CARDS: std::cell::RefCell<HashMap<String, Arc<RenderImage>>> = Default::default();
    }
    if let Some(found) = CARDS.with(|cards| cards.borrow().get(serial).cloned()) {
        return Some(found);
    }
    let status = openmouse_goxlr::snapshot().status?;
    let mixer = status.mixers.get(serial)?;
    let image = picture::render(mixer, is_mini(mixer), &[], None, false, None, 600.0)?;
    CARDS.with(|cards| cards.borrow_mut().insert(serial.to_string(), image.clone()));
    Some(image)
}

/// A model's picture without a connected device, painted from a sample status.
pub(in crate::app) fn model_picture(mini: bool) -> Option<Arc<RenderImage>> {
    thread_local! {
        static MODELS: std::cell::RefCell<[Option<Arc<RenderImage>>; 2]> = Default::default();
    }
    if let Some(found) = MODELS.with(|m| m.borrow()[mini as usize].clone()) {
        return Some(found);
    }
    let sample = if mini {
        include_str!("../../../tests/fixtures/goxlr/goxlr-mini.json")
    } else {
        include_str!("../../../tests/fixtures/goxlr/goxlr-full.json")
    };
    let mixer: MixerStatus = serde_json::from_str(sample).ok()?;
    let image = picture::render(&mixer, mini, &[], None, false, None, 300.0)?;
    MODELS.with(|m| m.borrow_mut()[mini as usize] = Some(image.clone()));
    Some(image)
}

pub(in crate::app) fn art(mini: bool) -> Arc<Image> {
    static FULL: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
    static MINI: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
    let (cell, bytes): (_, &'static [u8]) = if mini {
        (&MINI, include_bytes!("../../../assets/goxlr/goxlr-mini.svg"))
    } else {
        (&FULL, include_bytes!("../../../assets/goxlr/goxlr.svg"))
    };
    cell.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))).clone()
}

pub(in crate::app) fn connected() -> Vec<(String, &'static str, bool)> {
    let Some(status) = openmouse_goxlr::snapshot().status else { return Vec::new() };
    let mut mixers: Vec<(String, &'static str, bool)> = status
        .mixers
        .iter()
        .map(|(serial, mixer)| {
            let mini = is_mini(mixer);
            (serial.clone(), if mini { "GoXLR Mini" } else { "GoXLR" }, mini)
        })
        .collect();
    mixers.sort();
    mixers
}

fn slider_bounds((min, max, step): (f32, f32, f32)) -> SliderState {
    let state = SliderState::new();
    let state = if min > 0.0 { state.max(max).min(min) } else { state.min(min).max(max) };
    state.step(step)
}

pub(super) fn is_mini(mixer: &MixerStatus) -> bool {
    mixer.hardware.device_type == DeviceType::Mini
}

fn version_at_least(version: &VersionNumber, minimum: [u32; 4]) -> bool {
    let parts = [version.0, version.1, version.2.unwrap_or(0), version.3.unwrap_or(0)];
    parts >= minimum
}

pub(super) fn supports_mix2(mixer: &MixerStatus) -> bool {
    version_at_least(&mixer.hardware.versions.firmware, if is_mini(mixer) { [1, 3, 0, 0] } else { [1, 5, 0, 0] })
}

pub(super) fn routing_outputs(mixer: &MixerStatus) -> Vec<OutputDevice> {
    let mini = is_mini(mixer);
    let mix2 = supports_mix2(mixer);
    let no_music = mixer.settings.vod_mode == VodMode::StreamNoMusic;
    OutputDevice::iter()
        .filter(|output| match output {
            OutputDevice::StreamMix2 => mix2 && !no_music,
            OutputDevice::Sampler => !(mini && (mix2 || no_music)),
            _ => true,
        })
        .collect()
}

pub(super) fn mute_functions(mixer: &MixerStatus, source: Option<ChannelName>) -> Vec<(MuteFunction, bool)> {
    let mix2 = supports_mix2(mixer);
    MuteFunction::iter()
        .filter(|value| mix2 || !matches!(value, MuteFunction::ToStream2 | MuteFunction::ToStreams))
        .map(|value| {
            let disabled = value != MuteFunction::All
                && (matches!(source, Some(ChannelName::Headphones | ChannelName::LineOut))
                    || (source == Some(ChannelName::Chat) && value == MuteFunction::ToVoiceChat));
            (value, disabled)
        })
        .collect()
}

pub(super) fn can_route(input: InputDevice, output: OutputDevice) -> bool {
    !(input == InputDevice::Chat && output == OutputDevice::ChatMic)
}

pub(super) fn index_of<T: IntoEnumIterator + PartialEq>(value: T) -> usize {
    T::iter().position(|v| v == value).unwrap_or(0)
}

pub(super) fn nth<T: IntoEnumIterator>(index: f32) -> Option<T> {
    T::iter().nth(index.max(0.0).round() as usize)
}

#[cfg(test)]
mod tests {
    use super::{can_route, colour_of, hex_of, slider_bounds, version_at_least};
    use openmouse_goxlr::types::{InputDevice, OutputDevice, VersionNumber};

    #[test]
    fn sliders_accept_ranges_outside_the_default_bounds() {
        for range in [(310.0, 1000.0, 1.0), (125.0, 400.0, 1.0), (-59.0, 0.0, 1.0), (-20.0, -1.0, 1.0), (0.0, 100.0, 1.0)] {
            slider_bounds(range).default_value(range.0);
        }
    }

    #[test]
    fn colours_round_trip_as_the_daemon_stores_them() {
        for hex in ["FF0000", "00FFC8", "000000", "FFFFFF", "1E90FF"] {
            assert_eq!(hex_of(colour_of(hex)), hex);
        }
    }

    #[test]
    fn firmware_versions_compare_part_by_part() {
        let v = |a, b, c, d| VersionNumber(a, b, Some(c), Some(d));
        assert!(version_at_least(&v(1, 5, 0, 0), [1, 5, 0, 0]));
        assert!(version_at_least(&v(1, 10, 0, 0), [1, 5, 0, 0]));
        assert!(!version_at_least(&v(1, 4, 9, 9), [1, 5, 0, 0]));
        assert!(version_at_least(&VersionNumber(1, 3, None, None), [1, 3, 0, 0]));
    }

    #[test]
    fn chat_cannot_route_to_the_chat_mic() {
        assert!(!can_route(InputDevice::Chat, OutputDevice::ChatMic));
        assert!(can_route(InputDevice::Microphone, OutputDevice::ChatMic));
    }
}
