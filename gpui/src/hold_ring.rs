//! The held-button ring: a small always-on-top ring next to the pointer while
//! a mouse button with an assignment is held.
//!
//! Two sources feed it. Raw input reports carry Button-page usages decoded
//! from each interface's own descriptor (every brand, while a device is open),
//! and the Logitech takeover stream names diverted buttons while host-side
//! remaps and macros are active. Assignment labels come from the open device's
//! running onboard profile, so the ring names a button the way its page does.
//!
//! The ring is its own transparent, click-through window (like the game toast
//! in [`crate::overlay`]) and follows the pointer - see [`crate::cursor`] for
//! where the pointer position comes from, and [`crate::native_window`] for
//! moving the window there.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

/// Ring redraw interval while held: it follows the pointer.
const TICK: Duration = Duration::from_millis(16);
/// Wakeup when nothing is held, so a new hold is noticed without an event.
const IDLE_TICK: Duration = Duration::from_millis(200);
/// A menu only closes after its trigger has been up this long: enough to ride
/// out a single stray report, short enough to be gone the moment you let go.
const RELEASE_GRACE: Duration = Duration::from_millis(50);
/// Ring window size, in logical pixels: big enough for the radial menu.
const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 320.0;
const RING: f32 = 46.0;
/// The indicator ring's centre, which sits on the pointer (the window's
/// top-left is the ring's top-left).
const ANCHOR: f32 = RING / 2.0;
/// The radial menu's centre inside the window, and how far the slot pills sit
/// from it.
const MENU_ANCHOR: f32 = WIDTH / 2.0;
const MENU_RADIUS: f64 = 104.0;
/// Closer than this to the menu's centre selects nothing, so the button can be
/// released without firing by accident.
const MENU_DEAD_ZONE: f64 = 26.0;

/// A held control the ring can name: a HID button usage, or a takeover
/// control id (the HID++ control ids of diverted Logitech buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Token {
    Usage(u16),
    Takeover(u16),
}

/// One slot of the radial menu, already resolved to what it shows and runs.
#[derive(Clone, Default)]
pub struct MenuSlot {
    /// What releasing on it runs: empty, a device action, or `Macro:<id>`.
    pub action: String,
    /// What the ring draws (the macro's name, the action, "Off").
    pub label: String,
}

/// The radial menu shown while its trigger button is held, fixed where the
/// button was pressed.
#[derive(Clone, Default)]
pub struct Menu {
    pub device: String,
    pub trigger: u16,
    /// The press point, in cursor coordinates.
    pub center: (f64, f64),
    pub slots: Vec<MenuSlot>,
    pub hovered: Option<usize>,
}

#[derive(Default)]
struct Shared {
    /// Per device key ("vid:pid"): what is held right now, and a label that
    /// overrides the resolved assignment when the source knows better.
    held: BTreeMap<String, BTreeMap<Token, Option<String>>>,
    /// Per device key: the assignment shown for each HID button usage.
    labels: BTreeMap<String, BTreeMap<u16, String>>,
    /// The last button mask seen per device key, to turn reports into edges.
    masks: BTreeMap<String, u32>,
    /// The radial menu, while its trigger is held.
    menu: Option<Menu>,
    subscribers: Vec<mpsc::UnboundedSender<()>>,
}

fn shared() -> MutexGuard<'static, Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner)
}

fn notify(shared: &mut Shared) {
    shared.subscribers.retain(|tx| tx.unbounded_send(()).is_ok());
}

/// Subscribes to hold changes. The receiver gets a ping whenever what is held
/// (or its label) changes; read [`held_labels`] for the current state.
pub fn subscribe() -> mpsc::UnboundedReceiver<()> {
    let (tx, rx) = mpsc::unbounded();
    shared().subscribers.push(tx);
    rx
}

fn set(shared: &mut Shared, key: &str, token: Token, down: bool, label: Option<String>) {
    let holds = shared.held.entry(key.to_string()).or_default();
    if down {
        holds.insert(token, label);
    } else {
        holds.remove(&token);
    }
    if holds.is_empty() {
        shared.held.remove(key);
    }
}

/// One input report's held Button-page usages, as a bitmask (bit
/// `usage - 1`). Turns the mask into down/up edges.
pub fn note_buttons(key: &str, mask: u32) {
    let mut shared = shared();
    // Runs on every input report, up to 8 kHz: no allocation unless a
    // device's first report arrives.
    let changed = match shared.masks.get_mut(key) {
        Some(before) => {
            let changed = *before ^ mask;
            *before = mask;
            changed
        }
        None => {
            shared.masks.insert(key.to_string(), mask);
            mask
        }
    };
    if changed == 0 {
        return;
    }
    for usage in 1..=32u16 {
        let bit = 1 << (usage - 1);
        if changed & bit == 0 {
            continue;
        }
        set(&mut shared, key, Token::Usage(usage), mask & bit != 0, None);
    }
    notify(&mut shared);
}

/// A takeover event. `control` is a HID button usage for host-mode side
/// buttons, else a HID++ control id; `assigned` says the button has an
/// assignment (a macro or a host remap) - only those ring.
pub fn note_takeover(key: &str, control: u16, down: bool, usage: bool, assigned: bool) {
    if !assigned {
        return;
    }
    let mut shared = shared();
    let token = if usage { Token::Usage(control) } else { Token::Takeover(control) };
    let label = (!usage).then(|| "Macro".to_string());
    set(&mut shared, key, token, down, label);
    notify(&mut shared);
}

/// Publishes what each HID button usage is set to, for one device.
pub fn set_labels(key: &str, labels: BTreeMap<u16, String>) {
    let mut shared = shared();
    shared.labels.insert(key.to_string(), labels);
    notify(&mut shared);
}

/// The device went away (or was closed): forget its holds and mask so a
/// button held at that moment does not stay on the ring forever.
pub fn clear(key: &str) {
    let mut shared = shared();
    shared.masks.remove(key);
    if shared.held.remove(key).is_some() {
        notify(&mut shared);
    }
}

/// What a held token is assigned to, if anything. Left and right clicks with
/// their stock assignment have no entry, so a plain click does not ring.
fn label(shared: &Shared, key: &str, token: Token, explicit: &Option<String>) -> Option<String> {
    match token {
        Token::Usage(usage) => explicit
            .clone()
            .or_else(|| shared.labels.get(key).and_then(|labels| labels.get(&usage)).cloned()),
        Token::Takeover(_) => explicit.clone(),
    }
}

/// The assignment names of everything held right now, de-duplicated and in a
/// stable order.
pub fn held_labels() -> Vec<String> {
    let shared = shared();
    let mut labels: Vec<String> = Vec::new();
    for (key, holds) in &shared.held {
        for (token, explicit) in holds {
            let Some(name) = label(&shared, key, *token, explicit) else { continue };
            if !name.is_empty() && !labels.contains(&name) {
                labels.push(name);
            }
        }
    }
    labels
}

pub fn any_held() -> bool {
    shared().held.values().any(|holds| !holds.is_empty())
}

/// The device holding `usage`, if any.
pub fn held_device_with(usage: u16) -> Option<String> {
    let shared = shared();
    shared
        .held
        .iter()
        .find(|(_, holds)| holds.contains_key(&Token::Usage(usage)))
        .map(|(key, _)| key.clone())
}

pub fn is_held(device: &str, usage: u16) -> bool {
    shared().held.get(device).is_some_and(|holds| holds.contains_key(&Token::Usage(usage)))
}

/// Which menu slot a pointer selects: the sector around the centre whose first
/// edge is at the top, going clockwise, one per slot. Nothing inside the dead
/// zone, so releasing near the centre fires nothing.
fn slot_at(center: (f64, f64), pointer: (f64, f64), slots: usize, dead_zone: f64) -> Option<usize> {
    if slots == 0 {
        return None;
    }
    let (dx, dy) = (pointer.0 - center.0, pointer.1 - center.1);
    if dx.hypot(dy) < dead_zone {
        return None;
    }
    // Screen space has y pointing down: 0 deg is right, +90 down. Measure from
    // the top (-90) clockwise, then centre each sector on its slot's angle.
    let from_top = (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0);
    let step = 360.0 / slots as f64;
    Some((((from_top + step / 2.0) % 360.0) / step).floor() as usize % slots)
}

/// Opens the radial menu for `device`'s trigger button, at `center`.
pub fn open_menu(device: &str, trigger: u16, center: (f64, f64), slots: Vec<MenuSlot>) {
    let mut shared = shared();
    shared.menu = Some(Menu { device: device.to_string(), trigger, center, slots, hovered: None });
    notify(&mut shared);
}

/// The open menu, for drawing.
pub fn menu() -> Option<Menu> {
    shared().menu.clone()
}

/// The open menu's device and trigger button.
pub fn menu_trigger() -> Option<(String, u16)> {
    shared().menu.as_ref().map(|menu| (menu.device.clone(), menu.trigger))
}

/// The open menu's centre, in cursor coordinates.
pub fn menu_center() -> Option<(f64, f64)> {
    shared().menu.as_ref().map(|menu| menu.center)
}

/// Moves the open menu's centre, after it was shifted to stay on screen.
pub fn set_menu_center(center: (f64, f64)) {
    let mut shared = shared();
    if let Some(menu) = shared.menu.as_mut() {
        menu.center = center;
    }
}

/// Points the menu at the pointer; returns the hovered slot.
pub fn hover(pointer: Option<(f64, f64)>) -> Option<usize> {
    let mut shared = shared();
    let Some(menu) = shared.menu.as_mut() else { return None };
    let slots = menu.slots.len();
    menu.hovered = pointer.and_then(|pointer| slot_at(menu.center, pointer, slots, MENU_DEAD_ZONE));
    menu.hovered
}

/// Closes the menu (the trigger was released) and returns the action to run,
/// if a slot was hovered.
pub fn close_menu() -> Option<String> {
    let mut shared = shared();
    let menu = shared.menu.take()?;
    notify(&mut shared);
    menu.hovered
        .and_then(|index| menu.slots.get(index))
        .map(|slot| slot.action.clone())
        .filter(|action| !action.is_empty())
}

/// A device action a ring slot can run. They need the app (device pages,
/// writes), so the ring sends them there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RingCommand {
    DpiUp,
    DpiDown,
    NextProfile,
    PreviousProfile,
}

static COMMANDS: OnceLock<Mutex<Option<mpsc::UnboundedSender<RingCommand>>>> = OnceLock::new();

pub fn set_command_sender(tx: mpsc::UnboundedSender<RingCommand>) {
    *COMMANDS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
}

fn send_command(command: RingCommand) {
    if let Some(tx) = COMMANDS.get().and_then(|slot| slot.lock().ok()?.clone()) {
        let _ = tx.unbounded_send(command);
    }
}

/// Runs a slot's action: a saved macro, or a device action sent to the app.
fn fire(action: &str) {
    if action.is_empty() {
        return;
    }
    if let Some(id) = action.strip_prefix("Macro:") {
        let library = crate::macro_runner::library::Library::load();
        if let Some(saved) = id.parse().ok().and_then(|id| library.get(id)) {
            crate::macro_runner::play_once(&saved.body);
        }
        return;
    }
    match action {
        "DPI up" => send_command(RingCommand::DpiUp),
        "DPI down" => send_command(RingCommand::DpiDown),
        "Next profile" => send_command(RingCommand::NextProfile),
        "Previous profile" => send_command(RingCommand::PreviousProfile),
        "Play/Pause" => press_media(0xcd),
        "Next track" => press_media(0xb5),
        "Previous track" => press_media(0xb6),
        "Volume up" => press_media(0xe9),
        "Volume down" => press_media(0xea),
        "Mute" => press_media(0xe2),
        _ => {}
    }
}

/// Taps a media key: a press and its release.
fn press_media(usage: u8) {
    use crate::macro_runner::inject::{self, KeyEvent};
    let usage = inject::MEDIA | u16::from(usage);
    inject::send(KeyEvent { usage, down: true });
    inject::send(KeyEvent { usage, down: false });
}

/// The one ring window, for placing it from a task: a view update alone has
/// no `Window`, and a click-through window receives no input to identify it
/// by. Set once, when the window opens.
static WINDOW: OnceLock<AnyWindowHandle> = OnceLock::new();

fn window_handle() -> Option<AnyWindowHandle> {
    WINDOW.get().copied()
}

/// Dev preview (`OPENMOUSE_RING_PREVIEW`): holds a sample button and opens the
/// radial menu with sample slots, so it can be looked at without hardware. The
/// app releases it after a few seconds; the sample slots run nothing.
pub fn preview() {
    let sample = |label: &str| MenuSlot { action: String::new(), label: label.to_string() };
    // OPENMOUSE_RING_AT="x,y" puts the preview somewhere exact, so a
    // particular display can be looked at without moving the pointer there.
    let at = std::env::var("OPENMOUSE_RING_AT").ok().and_then(|at| {
        let (x, y) = at.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    });
    let mut shared = shared();
    shared.labels.insert("preview".into(), BTreeMap::from([(4, "Back".to_string())]));
    shared.held.entry("preview".into()).or_default().insert(Token::Usage(4), None);
    shared.menu = Some(Menu {
        device: "preview".into(),
        trigger: 4,
        center: at.or_else(crate::cursor::position).unwrap_or((400.0, 300.0)),
        slots: vec![
            sample("Copy"),
            sample("Paste"),
            sample("Mute"),
            sample("DPI up"),
            sample("Profile"),
            sample("Off"),
        ],
        hovered: None,
    });
    notify(&mut shared);
}

/// The ring window, kept for the app's lifetime once opened: it renders
/// nothing while no button is held, so opening it per hold would only cost
/// window churn.
pub struct RingView {
    /// When the menu's trigger was last seen down, for the release grace.
    last_held: Option<Instant>,
}

impl RingView {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            // An open menu keeps ticking through a release grace, so hovering
            // stays live while the button is up for a moment.
            let wait = if any_held() || menu_trigger().is_some() { TICK } else { IDLE_TICK };
            cx.background_executor().timer(wait).await;
            let alive = this.update(cx, |view, cx| {
                // The radial menu is fixed where its trigger was pressed; on
                // release the hovered slot runs.
                if let Some((device, trigger)) = menu_trigger() {
                    if is_held(&device, trigger) {
                        view.last_held = Some(Instant::now());
                    } else if view.last_held.map_or(false, |at| at.elapsed() < RELEASE_GRACE) {
                        // A brief release (chatter, or a quick re-press):
                        // keep the menu where it is.
                        return;
                    } else {
                        view.last_held = None;
                        if let Some(action) = close_menu() {
                            fire(&action);
                        }
                        cx.notify();
                        return;
                    }
                    hover(crate::cursor::position());
                    if let (Some(center), Some(handle)) = (menu_center(), window_handle()) {
                        // The placer keeps the ring on screen and says where it
                        // really landed; aim from there, not the press point.
                        let mut placed = None;
                        let _ = handle.update(cx, |_, window, _| {
                            placed = Some(crate::native_window::place_ring_at(
                                window,
                                f64::from(WIDTH),
                                f64::from(HEIGHT),
                                center.0,
                                center.1,
                                f64::from(MENU_ANCHOR),
                            ));
                        });
                        if let Some(center) = placed {
                            set_menu_center(center);
                        }
                    }
                    cx.notify();
                    return;
                }
                if any_held() {
                    if let Some(handle) = window_handle() {
                        let _ = handle.update(cx, |_, window, _| {
                            crate::native_window::place_ring(window, f64::from(WIDTH), f64::from(HEIGHT), f64::from(ANCHOR));
                        });
                    }
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        Self { last_held: None }
    }
}

fn translated(text: &str) -> String {
    crate::i18n::lookup(text).map(str::to_string).unwrap_or_else(|| text.to_string())
}

/// The radial menu: one pill per slot around the press point, the hovered one
/// filled, and what releasing will run in the middle.
fn render_menu(menu: &Menu, cx: &mut Context<RingView>) -> AnyElement {
    let theme = cx.theme();
    let accent = theme.primary;
    let count = menu.slots.len().max(1);
    let step = std::f64::consts::TAU / count as f64;
    let mut pills: Vec<AnyElement> = Vec::new();
    for (index, slot) in menu.slots.iter().enumerate() {
        let angle = -std::f64::consts::FRAC_PI_2 + index as f64 * step;
        let x = f64::from(MENU_ANCHOR) + MENU_RADIUS * angle.cos();
        let y = f64::from(MENU_ANCHOR) + MENU_RADIUS * angle.sin();
        let hovered = menu.hovered == Some(index);
        let empty = slot.action.is_empty();
        let label = if slot.label.is_empty() { translated("Off") } else { translated(&slot.label) };
        pills.push(
            div()
                .absolute()
                .left(px((x - 56.0) as f32))
                .top(px((y - 14.0) as f32))
                .w(px(112.))
                .h(px(28.))
                .rounded_full()
                .border_1()
                .border_color(if hovered { accent } else { theme.border })
                .bg(if hovered {
                    accent
                } else if empty {
                    Hsla { a: 0.5, ..theme.sidebar }
                } else {
                    theme.sidebar
                })
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(if hovered {
                    theme.primary_foreground
                } else if empty {
                    theme.muted_foreground
                } else {
                    theme.foreground
                })
                .child(div().px_2().truncate().child(label))
                .into_any_element(),
        );
    }
    let hovered = menu
        .hovered
        .and_then(|index| menu.slots.get(index))
        .map(|slot| if slot.label.is_empty() { translated("Off") } else { translated(&slot.label) })
        .unwrap_or_else(|| translated("Release to run"));
    div()
        .size_full()
        .children(pills)
        .child(
            div()
                .absolute()
                .left(px(MENU_ANCHOR - 34.))
                .top(px(MENU_ANCHOR - 34.))
                .size(px(68.))
                .rounded_full()
                .border_1()
                .border_color(Hsla { a: 0.5, ..accent })
                .bg(Hsla { a: 0.35, ..theme.sidebar })
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .text_xs()
                .text_color(theme.foreground)
                .child(div().w(px(58.)).child(hovered)),
        )
        .into_any_element()
}

impl Render for RingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(menu) = menu() {
            return render_menu(&menu, cx);
        }
        let theme = cx.theme();
        let accent = theme.primary;
        let labels = held_labels();
        // Gone the moment nothing is held: no fade to linger over.
        if labels.is_empty() {
            return div().into_any_element();
        }
        let text = labels.iter().map(|label| translated(label)).collect::<Vec<_>>().join(" · ");
        let ring = div()
            .size(px(RING))
            .rounded_full()
            .border_2()
            .border_color(accent)
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(26.)).rounded_full().border_1().border_color(Hsla { a: 0.45, ..accent }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(ring)
            .children((!text.is_empty()).then(|| {
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .px_2p5()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(text)
            }))
            .into_any_element()
    }
}

/// Opens the ring window (hidden until it is styled and placed), if this
/// session can follow the pointer. Returns its handle.
pub fn show(cx: &mut App) -> Option<AnyWindowHandle> {
    if !crate::cursor::follows() {
        return None;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(WIDTH), px(HEIGHT)),
        })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        inactive_frame_interval: None,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("app.openmouse.desktop.ring".to_string()),
        ..Default::default()
    };
    let handle = cx
        .open_window(options, |window, cx| {
            window.set_window_title("OpenMouse Button Ring");
            cx.new(RingView::new)
        })
        .ok()?;
    let any: AnyWindowHandle = handle.into();
    let _ = WINDOW.set(any);
    let _ = any.update(cx, |_, window, _| {
        crate::native_window::configure_ring(window, f64::from(WIDTH), f64::from(HEIGHT), f64::from(ANCHOR));
    });
    Some(any)
}

#[cfg(test)]
mod tests {
    use super::{any_held, clear, held_labels, note_buttons, note_takeover, set_labels, shared, slot_at};
    use std::collections::BTreeMap;

    /// The state is process-global, so tests take turns.
    fn reset() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let mut shared = shared();
        shared.held.clear();
        shared.labels.clear();
        shared.masks.clear();
        drop(shared);
        guard
    }

    #[test]
    fn reports_become_down_and_up_edges() {
        let _guard = reset();
        set_labels("046d:c547".into(), BTreeMap::from([(4, "Back".to_string())]));
        note_buttons("046d:c547", 0b1000);
        assert_eq!(held_labels(), vec!["Back".to_string()]);
        // A repeated report with the same mask is not a new press.
        note_buttons("046d:c547", 0b1000);
        assert_eq!(held_labels().len(), 1);
        note_buttons("046d:c547", 0);
        assert!(held_labels().is_empty());
        assert!(!any_held());
    }

    #[test]
    fn buttons_without_an_assignment_do_not_ring() {
        let _guard = reset();
        note_buttons("1234:0001", 0b10);
        assert!(held_labels().is_empty());
        note_buttons("1234:0001", 0);
    }

    #[test]
    fn takeover_holds_ring_only_when_assigned() {
        let _guard = reset();
        note_takeover("046d:c547", 0x50, true, false, false);
        assert!(!any_held());
        note_takeover("046d:c547", 0x50, true, false, true);
        assert_eq!(held_labels(), vec!["Macro".to_string()]);
        note_takeover("046d:c547", 0x50, false, false, true);
        assert!(!any_held());
    }

    #[test]
    fn closing_a_device_releases_its_hold() {
        let _guard = reset();
        note_buttons("1234:0001", 0b1);
        assert!(any_held());
        clear("1234:0001");
        assert!(!any_held());
        // The next report starts from zero instead of a stale mask.
        note_buttons("1234:0001", 0b1);
        assert!(any_held());
        note_buttons("1234:0001", 0);
    }

    #[test]
    fn slots_are_sectors_from_the_top_going_clockwise() {
        let center = (100.0, 100.0);
        assert_eq!(slot_at(center, (100.0, 10.0), 4, 20.0), Some(0));
        assert_eq!(slot_at(center, (190.0, 100.0), 4, 20.0), Some(1));
        assert_eq!(slot_at(center, (100.0, 190.0), 4, 20.0), Some(2));
        assert_eq!(slot_at(center, (10.0, 100.0), 4, 20.0), Some(3));
        // Between two slots, the nearer one wins.
        assert_eq!(slot_at(center, (120.0, 40.0), 4, 20.0), Some(0));
        assert_eq!(slot_at(center, (180.0, 80.0), 4, 20.0), Some(1));
        // Inside the dead zone nothing is selected.
        assert_eq!(slot_at(center, (105.0, 105.0), 4, 20.0), None);
    }

    #[test]
    fn the_same_label_is_listed_once() {
        let _guard = reset();
        set_labels("a:1".into(), BTreeMap::from([(3, "Middle".to_string())]));
        set_labels("b:2".into(), BTreeMap::from([(3, "Middle".to_string())]));
        note_buttons("a:1", 0b100);
        note_buttons("b:2", 0b100);
        assert_eq!(held_labels(), vec!["Middle".to_string()]);
        note_buttons("a:1", 0);
        note_buttons("b:2", 0);
    }
}
