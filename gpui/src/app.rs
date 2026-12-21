use crate::games::{self, Game};
use crate::settings::{Settings, MAX_BLUR, MAX_VIBRANCY, MIN_OPACITY};
use crate::theme::ThemeChoice;
use gpui_kit::assets::IconName;
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::Icon;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, ActiveTheme as _, Disableable as _, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

mod about_page;
mod app_picker;
mod appearance;
pub(crate) mod ascii;
mod battery;
mod button_map;
mod chrome;
mod controls;
mod crash;
mod curve_panel;
mod custom_games;
mod device_custom;
mod device_io;
mod device_overview;
mod device_page;
mod device_state;
mod games_page;
mod goxlr;
mod host_reapply;
mod keyboard_panel;
mod logitech_stages;
mod macro_panel;
mod magnetic_panel;
mod overview;
mod plugin_ui;
mod plugins_page;
mod profile_ui;
mod receiver_panel;
mod reconnect;
mod safety;
mod settings_page;
mod stage_panel;
mod status_icons;
mod supported_page;
mod text_controls;
mod theme_studio;
mod mouse_twins;
mod travel_panel;
mod updates;
mod usb_map_page;
pub(crate) mod widgets;

use app_picker::AppPicker;
use appearance::*;
use chrome::*;
use curve_panel::CurveEditor;
use custom_games::NameEditor;
use device_custom::DeviceNameEditor;
use device_page::*;
use device_state::*;
use profile_ui::*;
use receiver_panel::ReceiverPanel;
use safety::*;
use travel_panel::{LiveTravel, Travel};
use updates::*;
use widgets::*;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Mirrors `Page` in `src/layouts/FullDesktopView.tsx`: the four top-level
/// screens behind the app sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    UsbMap,
    Games,
    Plugins,
    Supported,
    Settings,
    /// Version and release notes; opened from the sidebar footer, not the nav list.
    Updates,
    /// Credits, sponsors and open-source attributions; opened from the sidebar footer.
    About,
}

impl Page {
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            Page::Overview => "Overview",
            Page::UsbMap => "USB Routing",
            Page::Games => "Games",
            Page::Plugins => "Marketplace",
            Page::Supported => "Supported devices",
            Page::Settings => "Settings",
            Page::Updates => "Updates",
            Page::About => "About",
        })
    }

    fn icon(self) -> IconName {
        match self {
            Page::Overview => IconName::LayoutDashboard,
            Page::UsbMap => IconName::Cpu,
            Page::Games => IconName::Gamepad2,
            Page::Plugins => IconName::Blocks,
            Page::Supported => IconName::BookOpen,
            Page::Settings => IconName::Settings,
            Page::Updates => IconName::CircleArrowUp,
            Page::About => IconName::Sparkles,
        }
    }
}

/// Installing the Linux udev rule that grants non-root hidraw access.
#[derive(Default)]
enum UdevFix {
    #[default]
    Idle,
    Running,
    Failed {
        error: String,
        command: Option<String>,
    },
}

/// A short-lived message at the bottom of the window.
struct Toast {
    id: u64,
    text: String,
    error: bool,
}

const PAGE_PAD: f32 = 16.0;
const SIDEBAR_W: f32 = 264.0;
const SIDEBAR_COLLAPSED_W: f32 = 72.0;

/// Root view: custom titlebar + icon sidebar + page content.
/// Mirrors `FullDesktopView` (`TitleBar` + `AppSidebar` + page switch).
pub struct AppView {
    page: Page,
    settings_tab: usize,
    settings_search: Option<(Entity<InputState>, Subscription)>,
    sidebar_collapsed: bool,
    settings: Settings,
    games: Vec<Game>,
    /// True while the Games page's manual rescan runs off the UI thread.
    games_scanning: bool,
    /// Sequence number of the newest applied [`InstallScan`]; older scans are dropped.
    last_install_scan_seq: u64,
    /// Bounded retry state for discovered game artwork downloads.
    art_retries: ArtRetryTracker,
    devices: Devices,
    presence_open: (Option<String>, Option<&'static str>),
    /// Linux `/dev/hidraw*` mouse nodes blocked by permissions (always empty off Linux).
    hid_blocked: Vec<String>,
    udev_fix: UdevFix,
    hid: Option<crate::hid::HidService>,
    plugins: crate::plugins::PluginManager,
    profiles: crate::profiles::Profiles,
    /// Game whose profile is being edited on the Games page.
    profile_editor: Option<String>,
    /// One per (game, device) whose profile is currently in control.
    profile_overrides: Vec<ProfileOverride>,
    lent_to_game: std::collections::BTreeMap<String, String>,
    focused_game: Option<String>,
    /// Bumped on every focus change; a debounced focus settle only applies
    /// while its generation is still current (see `set_focused_game`).
    focus_gen: u64,
    /// (game, device) pairs with a write in flight, so none is applied twice.
    profile_inflight: Vec<(String, String)>,
    host_tries: std::collections::HashMap<String, host_reapply::HostTry>,
    /// The device being edited on the profile screen (None: the first connected).
    profile_device: Option<String>,
    toast: Option<Toast>,
    toast_seq: u64,
    rescue_hotkey_gen: u64,
    /// A risky change waiting for the user's answer.
    confirm: Option<Confirm>,
    /// The name box on a custom game's profile page.
    name_editor: Option<NameEditor>,
    device_name_editor: Option<DeviceNameEditor>,
    device_image_imports: std::collections::HashMap<String, u64>,
    /// The boxes of the sensitivity curve on the open device page.
    curve_editor: Option<CurveEditor>,
    receiver: ReceiverPanel,
    travel: LiveTravel,
    twins: mouse_twins::MouseTwins,
    keyboard: keyboard_panel::KeyboardPanel,
    macros: macro_panel::MacroEditor,
    text_controls: text_controls::TextControls,
    battery: battery::BatteryLog,
    /// Original polling rate (Hz) saved per device key before Battery Autopilot
    /// stepped it down, so it can be restored when charging or entering a game.
    autopilot_saved_polling: std::collections::HashMap<String, u32>,
    usb_map: usb_map_page::UsbMapState,
    conflicting_apps: Vec<crate::conflict_apps::ConflictingApp>,
    conflict_alert_dismissed: bool,
    /// The plugin id whose detail page is open on the Marketplace page; the tiles otherwise.
    plugin_open: Option<String>,
    /// Virtual device page currently open from Overview (`(plugin_id, device_id)`).
    plugin_device_open: Option<(String, String)>,
    /// Active tab id per declarative plugin UI page (`"plugin_id::device_id"` -> `tab_id`).
    plugin_ui_tabs: std::collections::HashMap<String, String>,
    /// Last seen combined revision from enabled sidecar plugins.
    plugin_ui_rev: u64,
    /// Active tab on the Marketplace page (Plugins / Themes).
    marketplace_tab: plugins_page::MarketplaceTab,
    /// Active filter pill on the Marketplace Themes tab.
    marketplace_theme_filter: plugins_page::ThemeFilter,
    /// Search box on the Marketplace Themes tab.
    marketplace_search: Option<(Entity<InputState>, Subscription)>,
    /// Language the marketplace search placeholder was last set in.
    marketplace_search_language: crate::i18n::Language,
    /// Installed `.css` themes from `<config_dir>/openmouse/themes/`.
    installed_themes: Vec<crate::marketplace::InstalledTheme>,
    /// Marketplace catalog (bundled starter themes/plugins merged with remote index).
    marketplace_catalog: crate::marketplace::MarketplaceCatalog,
    marketplace_loading: bool,
    /// Temporary live preview of a Marketplace theme (not persisted).
    marketplace_preview: Option<crate::marketplace::CssTheme>,
    /// Theme or plugin id currently being downloaded/installed/uploaded.
    marketplace_busy_id: Option<String>,
    /// True while waiting for the browser Discord OAuth2 sign-in callback.
    marketplace_signing_in: bool,
    /// Shows the Discord sign-in disclaimer modal before publishing.
    marketplace_auth_modal: bool,
    /// Theme queued to upload automatically once Discord sign-in finishes.
    pending_upload_theme: Option<crate::marketplace::InstalledTheme>,
    /// Open visual Theme Studio editor (when creating or editing a CSS theme).
    theme_studio: Option<theme_studio::ThemeStudio>,
    goxlr_panel: Option<Entity<goxlr::GoxlrPanel>>,
    goxlr_device: Option<String>,
    goxlr_seen: u64,
    /// The open "add a game or app" panel, and how many have been opened.
    app_picker: Option<AppPicker>,
    picker_round: u64,
    /// A crash report from an earlier run that has not been offered yet.
    crash_report: Option<std::path::PathBuf>,
    /// The Updates page's virtualized list (only the rows on screen are built).
    updates_list: ListState,
    /// Newest version `update_check` has seen, if it's ahead of `APP_VERSION`.
    update_available: Option<crate::update_check::UpdateInfo>,
    update_state: updates::UpdateState,
    checking_for_updates: bool,
    /// Where the Stable/Nightly switch in Settings is (idle, asking, fetching).
    channel_switch: updates::ChannelSwitch,
    /// Sponsors, contributors and open-source credits for the About page.
    credits: crate::credits::Credits,
    credits_refreshed: bool,
    /// Search box on the Supported devices page, made the first time the page renders.
    supported_search: Option<(Entity<InputState>, Subscription)>,
    /// Language the search box's placeholder was last set in; the placeholder
    /// is baked into the cached `InputState`, so a language switch refreshes it.
    supported_search_language: crate::i18n::Language,
    /// Brand chip picked on the Supported devices page; `None` shows every brand.
    supported_brand: Option<String>,
    /// Device type id picked on the Supported devices page; empty shows the first type.
    supported_kind: String,
    /// Supported devices catalog: bundled, then the cached or freshly downloaded copy.
    supported_catalog: crate::supported_catalog::Catalog,
    supported_refreshed: bool,
    /// The on-screen game overlay while one is up.
    overlay: Option<AnyWindowHandle>,
    /// The held-button ring window, once opened; it hides itself when idle.
    ring: Option<AnyWindowHandle>,
    /// Which ring-menu slot's action list is unfolded in Settings.
    ring_editor_open: Option<usize>,
    /// Last failure from the Launch-on-startup switch, shown under it.
    startup_error: Option<String>,
    badge_hovered: bool,
    opacity_slider: Option<Entity<SliderState>>,
    vibrancy_slider: Option<Entity<SliderState>>,
    /// One slider per number control on the open device page (`<device>/<control id>`),
    /// minted by `ensure_control_sliders` because rendering has no window.
    control_sliders: std::collections::HashMap<String, Entity<SliderState>>,
    /// What a slider shows while it is being dragged, before the write lands.
    slider_live: std::collections::HashMap<String, f64>,
    slider_seq: u64,
    stage_sliders: std::collections::HashMap<(usize, bool), Entity<SliderState>>,
    stage_unlinked: std::collections::HashSet<usize>,
    stage_inputs: std::collections::HashMap<(usize, bool), Entity<InputState>>,
    profile_name: Option<(u32, Entity<InputState>)>,
    stage_seq: u64,
    stage_sent: u64,
    _subscriptions: Vec<Subscription>,
    _game_watcher: Option<crate::game_watcher::GameWatcher>,
    _mouse_monitor: Option<crate::active_mouse::Monitor>,
    battery_due: Option<futures::channel::mpsc::UnboundedSender<String>>,
    /// Cached ASCII background rows, keyed by grid dimensions + config fingerprint.
    ascii_rows: std::sync::Arc<Vec<ascii::AsciiRow>>,
    ascii_dims: (usize, usize),
    ascii_fingerprint: u64,
    /// Cached shaped ASCII lines, keyed by visual parameters (dims, fingerprint, font, color, gain).
    ascii_shaped: std::sync::Arc<Vec<ascii::ShapedAsciiRow>>,
    ascii_shape_key: u64,
    /// Bumped on every theme change; the ASCII field's animation id carries
    /// it, so each switch replays the entrance.
    theme_seq: u64,
}

impl AppView {
    /// Build the root view, owning the Settings sliders. Call from the
    /// `open_window` closure where `cx` can mint the slider entities.
    /// `initial_theme`/`wallpaper` mirror the startup path (Dark first paint
    /// or sampled Dynamic); persisted opacity/vibrancy seed the sliders.
    pub fn build(
        initial_theme: ThemeChoice,
        wallpaper: Option<(u8, u8, u8)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::build_headless(initial_theme, wallpaper, cx);
        view.bind_window(window, cx);
        view
    }

    /// Builds the app state and starts its device/game services before a window
    /// exists. The tray keeps this entity alive during Linux autostart.
    pub fn build_headless(
        initial_theme: ThemeChoice,
        wallpaper: Option<(u8, u8, u8)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Settings {
            theme: initial_theme,
            ..Settings::load()
        };
        // NOTE: theme application moved out of construction (see `main.rs`):
        // `Theme::change/update` inside the `open_window` build closure runs
        // mid-window-construction and poisoned first render. `wallpaper` is
        // kept for the post-open apply.
        let _ = wallpaper;

        let opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(MIN_OPACITY)
                .max(100.0)
                .step(1.0)
                .default_value(settings.window_opacity)
        });
        let vibrancy_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(MAX_VIBRANCY)
                .step(1.0)
                .default_value(settings.dynamic_vibrancy)
        });

        let games = games::load_all();
        let game_watcher = crate::game_watcher::GameWatcher::start(games.clone(), cx);
        let mut view = Self {
            page: Page::Overview,
            settings_tab: 0,
            settings_search: None,
            sidebar_collapsed: false,
            settings,
            games,
            games_scanning: false,
            last_install_scan_seq: 0,
            art_retries: ArtRetryTracker::default(),
            devices: Devices::default(),
            presence_open: (None, None),
            hid_blocked: Vec::new(),
            udev_fix: UdevFix::Idle,
            hid: None,
            plugins: crate::plugins::PluginManager::new(),
            profiles: Default::default(),
            profile_editor: None,
            profile_overrides: Vec::new(),
            lent_to_game: Default::default(),
            focused_game: None,
            focus_gen: 0,
            profile_inflight: Vec::new(),
            host_tries: Default::default(),
            profile_device: None,
            toast: None,
            toast_seq: 0,
            rescue_hotkey_gen: 0,
            confirm: None,
            name_editor: None,
            device_name_editor: None,
            device_image_imports: Default::default(),
            curve_editor: None,
            receiver: Default::default(),
            travel: Default::default(),
            twins: Default::default(),
            keyboard: Default::default(),
            macros: Default::default(),
            text_controls: Default::default(),
            battery: battery::BatteryLog::load(),
            autopilot_saved_polling: std::collections::HashMap::new(),
            usb_map: Default::default(),
            conflicting_apps: Vec::new(),
            conflict_alert_dismissed: false,
            plugin_open: None,
            plugin_device_open: None,
            plugin_ui_tabs: Default::default(),
            plugin_ui_rev: 0,
            marketplace_tab: plugins_page::MarketplaceTab::Plugins,
            marketplace_theme_filter: plugins_page::ThemeFilter::All,
            marketplace_search: None,
            marketplace_search_language: crate::i18n::Language::English,
            installed_themes: crate::marketplace::list_installed_themes(),
            marketplace_catalog: crate::marketplace::bundled_catalog(),
            marketplace_loading: false,
            marketplace_preview: None,
            marketplace_busy_id: None,
            marketplace_signing_in: false,
            marketplace_auth_modal: false,
            pending_upload_theme: None,
            theme_studio: None,
            goxlr_panel: None,
            goxlr_device: None,
            goxlr_seen: 0,
            app_picker: None,
            picker_round: 0,
            crash_report: crate::logging::unseen_report(),
            updates_list: ListState::new(crate::changelog::entries().len() + UPDATES_LEADING_ROWS, ListAlignment::Top, px(400.)),
            update_available: std::env::var("OPENMOUSE_MOCK_UPDATE")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|version| crate::update_check::UpdateInfo {
                    version: version.trim().trim_start_matches('v').to_string(),
                    channel: None,
                    build: None,
                    commit: None,
                    notes: None,
                    platforms: Default::default(),
                }),
            update_state: updates::UpdateState::Idle,
            checking_for_updates: false,
            channel_switch: updates::ChannelSwitch::Idle,
            credits: crate::credits::load(),
            credits_refreshed: false,
            supported_search: None,
            supported_search_language: crate::i18n::Language::English,
            supported_brand: None,
            supported_kind: String::new(),
            supported_catalog: crate::supported_catalog::load(),
            supported_refreshed: false,
            overlay: None,
            ring: None,
            ring_editor_open: None,
            startup_error: None,
            badge_hovered: false,
            opacity_slider: Some(opacity_slider),
            vibrancy_slider: Some(vibrancy_slider),
            control_sliders: Default::default(),
            slider_live: Default::default(),
            stage_sliders: Default::default(),
            stage_unlinked: Default::default(),
            stage_inputs: Default::default(),
            profile_name: None,
            stage_seq: 0,
            stage_sent: 0,
            slider_seq: 0,
            _subscriptions: Vec::new(),
            _game_watcher: Some(game_watcher),
            _mouse_monitor: crate::active_mouse::Monitor::start().ok(),
            battery_due: None,
            ascii_rows: std::sync::Arc::new(Vec::new()),
            ascii_dims: (0, 0),
            ascii_fingerprint: 0,
            ascii_shaped: std::sync::Arc::new(Vec::new()),
            ascii_shape_key: 0,
            theme_seq: 0,
        };
        // The OS entry is the truth for launch-on-startup, not the saved flag.
        view.profiles = crate::profiles::Profiles::load();
        crate::autostart::refresh();
        view.settings.launch_on_startup = crate::autostart::is_enabled();
        if view.settings.tray_pinned {
            crate::tray::pin(true);
        }
        let initial_snapshot = view.plugin_snapshot();
        view.plugins.start_enabled(&view.settings.plugins, &initial_snapshot);
        view.watch_sidecar_ui(cx);
        view.scan_devices(cx);
        view.watch_devices(cx);
        view.watch_battery(cx);
        view.watch_wakes(cx);
        view.refresh_macro_library(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            let Ok(()) = this.update(cx, |v: &mut Self, cx| {
                let revision = openmouse_goxlr::revision();
                if v.settings.is_plugin_enabled(crate::plugins::PLUGIN_ID_GOXLR) && revision != v.goxlr_seen {
                    v.goxlr_seen = revision;
                    cx.notify();
                }
            }) else {
                break;
            };
        })
        .detach();
        cx.on_app_quit(|_: &mut Self, _| async move { openmouse_goxlr::shutdown() }).detach();
        view.watch_active_mouse(cx);
        view.watch_button_ring(cx);
        view.reconcile_update_channel(cx);
        view
    }

    /// Reconnects UI events and window-owned controls after a new main window
    /// is created around this still-live entity.
    pub fn bind_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subscriptions.clear();
        self.control_sliders.clear();
        self.slider_live.clear();
        self.receiver.listen = None;
        // The button picker's recording box belonged to the old window: close it.
        self.devices.button_listen = None;
        self.devices.expanded = None;
        self.devices.button_heard = None;
        self.stage_sliders.clear();
        self.stage_inputs.clear();
        self.profile_name = None;
        self.receiver.colour = None;
        self.text_controls.colours.clear();
        self.macros.recorder = None;
        self.text_controls.listening.clear();
        // Theme Studio's inputs belong to the old window, and the new window
        // paints the saved theme, so drop the editor and any unsaved preview.
        self.theme_studio = None;
        self.marketplace_preview = None;
        if self.goxlr_device.is_some() {
            if let Some(serial) = self.goxlr_panel.as_ref().and_then(|panel| panel.read(cx).serial()) {
                self.goxlr_device = Some(serial);
            }
        }
        self.goxlr_panel = None;

        // Text input state owns a focus handle from its original window. Rebuild
        // those inputs while preserving any text the user had not saved yet.
        let names = std::mem::take(&mut self.text_controls.names);
        for (key, (made_with, state)) in names {
            let value = state.read(cx).value().to_string();
            let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
            self.text_controls.names.insert(key, (made_with, state));
        }
        self.rebind_name_editor(window, cx);
        self.rebind_device_name_editor(window, cx);
        self.rebind_supported_search(window, cx);
        self.rebind_settings_search(window, cx);
        self.rebind_marketplace_search(window, cx);
        self.rebind_curve_editor(window, cx);

        let opacity_slider = self.opacity_slider.as_ref().expect("opacity slider is built").clone();
        let vibrancy_slider = self.vibrancy_slider.as_ref().expect("vibrancy slider is built").clone();
        self._subscriptions.push(cx.subscribe_in(
            &opacity_slider,
            window,
            |this: &mut Self, _state, event, window, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value,
                };
                this.settings.window_opacity = value.end();
                crate::theme::set_surface_opacity(value.end() / 100.0, cx);
                if matches!(event, SliderEvent::Release(_)) {
                    window.set_background_appearance(crate::native_window::backdrop(
                        this.settings.panel_blur,
                        this.settings.window_opacity,
                    ));
                    this.settings.save();
                }
                cx.notify();
            },
        ));
        self._subscriptions.push(cx.subscribe_in(
            &vibrancy_slider,
            window,
            |this: &mut Self, _state, event, window, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value,
                };
                this.settings.dynamic_vibrancy = value.end();
                this.repaint_theme(Some(window), cx);
                if matches!(event, SliderEvent::Release(_)) {
                    this.settings.save();
                }
            },
        ));
        // Only the main window affects background scan speed. The game
        // overlay never takes focus and must not count as app activity.
        self._subscriptions.push(cx.observe_window_activation(window, |this: &mut Self, window, cx| {
            let active = window.is_window_active();
            crate::activity::ACTIVITY.set_active(active);
            this.devices.button_mods = Default::default();
            if active {
                this.refresh_macro_library(cx);
                this.scan_devices(cx);
            }
        }));
    }

    /// Settings used to apply the appearance to a newly created main window.
    pub fn settings_for_window(&self) -> Settings {
        self.settings.clone()
    }

    /// Harness-free constructor for tests (no window/cx for slider entities;
    /// Settings UI paths require `build`).
    pub fn new() -> Self {
        Self::default()
    }
}

impl Default for AppView {
    fn default() -> Self {
        Self {
            page: Page::Overview,
            settings_tab: 0,
            settings_search: None,
            control_sliders: Default::default(),
            slider_live: Default::default(),
            stage_sliders: Default::default(),
            stage_unlinked: Default::default(),
            stage_inputs: Default::default(),
            profile_name: None,
            stage_seq: 0,
            stage_sent: 0,
            slider_seq: 0,
            sidebar_collapsed: false,
            settings: Settings::default(),
            games: Vec::new(),
            games_scanning: false,
            last_install_scan_seq: 0,
            art_retries: ArtRetryTracker::default(),
            devices: Devices::default(),
            presence_open: (None, None),
            hid_blocked: Vec::new(),
            udev_fix: UdevFix::Idle,
            hid: None,
            plugins: crate::plugins::PluginManager::new(),
            profiles: Default::default(),
            profile_editor: None,
            profile_overrides: Vec::new(),
            lent_to_game: Default::default(),
            focused_game: None,
            focus_gen: 0,
            profile_inflight: Vec::new(),
            host_tries: Default::default(),
            profile_device: None,
            toast: None,
            toast_seq: 0,
            rescue_hotkey_gen: 0,
            confirm: None,
            name_editor: None,
            device_name_editor: None,
            device_image_imports: Default::default(),
            curve_editor: None,
            receiver: Default::default(),
            travel: Default::default(),
            twins: Default::default(),
            keyboard: Default::default(),
            macros: Default::default(),
            text_controls: Default::default(),
            battery: battery::BatteryLog::load(),
            autopilot_saved_polling: std::collections::HashMap::new(),
            usb_map: Default::default(),
            conflicting_apps: Vec::new(),
            conflict_alert_dismissed: false,
            plugin_open: None,
            plugin_device_open: None,
            plugin_ui_tabs: Default::default(),
            plugin_ui_rev: 0,
            marketplace_tab: plugins_page::MarketplaceTab::Plugins,
            marketplace_theme_filter: plugins_page::ThemeFilter::All,
            marketplace_search: None,
            marketplace_search_language: crate::i18n::Language::English,
            installed_themes: crate::marketplace::list_installed_themes(),
            marketplace_catalog: crate::marketplace::bundled_catalog(),
            marketplace_loading: false,
            marketplace_preview: None,
            marketplace_busy_id: None,
            marketplace_signing_in: false,
            marketplace_auth_modal: false,
            pending_upload_theme: None,
            theme_studio: None,
            goxlr_panel: None,
            goxlr_device: None,
            goxlr_seen: 0,
            app_picker: None,
            picker_round: 0,
            crash_report: None,
            updates_list: ListState::new(crate::changelog::entries().len() + UPDATES_LEADING_ROWS, ListAlignment::Top, px(400.)),
            update_available: std::env::var("OPENMOUSE_MOCK_UPDATE")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|version| crate::update_check::UpdateInfo {
                    version: version.trim().trim_start_matches('v').to_string(),
                    channel: None,
                    build: None,
                    commit: None,
                    notes: None,
                    platforms: Default::default(),
                }),
            update_state: updates::UpdateState::Idle,
            checking_for_updates: false,
            channel_switch: updates::ChannelSwitch::Idle,
            credits: crate::credits::load(),
            credits_refreshed: false,
            supported_search: None,
            supported_search_language: crate::i18n::Language::English,
            supported_brand: None,
            supported_kind: String::new(),
            supported_catalog: crate::supported_catalog::load(),
            supported_refreshed: false,
            overlay: None,
            ring: None,
            ring_editor_open: None,
            startup_error: None,
            badge_hovered: false,
            opacity_slider: None,
            vibrancy_slider: None,
            _subscriptions: Vec::new(),
            _game_watcher: None,
            _mouse_monitor: None,
            battery_due: None,
            ascii_rows: std::sync::Arc::new(Vec::new()),
            ascii_dims: (0, 0),
            ascii_fingerprint: 0,
            ascii_shaped: std::sync::Arc::new(Vec::new()),
            ascii_shape_key: 0,
            theme_seq: 0,
        }
    }
}

impl AppView {
    /// Builds a read-only snapshot of connected devices and running game for
    /// enabled plugins.
    pub(super) fn plugin_snapshot(&self) -> crate::plugins::AppSnapshot {
        let devices = self
            .devices
            .tiles
            .iter()
            .filter_map(|t| match &t.status {
                TileStatus::Connected(r) => Some(crate::plugins::DeviceSnapshot {
                    key: t.key.clone(),
                    name: t.name.clone(),
                    brand: t.display_brand.clone(),
                    keyboard: t.keyboard,
                    dpi: r.dpi,
                    polling_hz: if r.polling_read_only && r.polling_rates.is_empty() {
                        None
                    } else {
                        r.polling_hz
                    },
                    battery: r.battery,
                    charging: r.charging,
                    connection: r.connection.clone(),
                    art_path: t.art.as_ref().map(|a| a.path.clone()),
                }),
                _ => None,
            })
            .collect();
        crate::plugins::AppSnapshot {
            devices,
            active_mouse_key: crate::active_mouse::last_key(),
            active_mouse_supported: crate::active_mouse::SUPPORTED,
            open_device_key: self.devices.open.clone().filter(|_| self.page == Page::Overview),
            open_goxlr: self.open_goxlr().map(str::to_string),
            running_game: self
                .games
                .iter()
                .find(|g| g.running)
                .map(|g| g.name.clone()),
        }
    }

    /// Pushes updated desktop state to every enabled plugin (fast no-op when
    /// no plugins are enabled).
    pub(super) fn notify_plugins(&mut self) {
        if self.plugins.any_enabled() {
            let snapshot = self.plugin_snapshot();
            self.plugins.notify_state_changed(&snapshot);
        }
    }

    /// Pushes updated desktop state to every enabled plugin (fast no-op when
    /// no plugins are enabled), plus updates the tray battery and low-battery alerts.
    pub(super) fn refresh_presence(&mut self, cx: &mut Context<Self>) {
        self.refresh_tray_battery();
        self.check_low_battery_alerts(cx);
        self.notify_plugins();
    }

    /// Enables or disables a plugin by id and persists its config.
    fn open_goxlr(&self) -> Option<&'static str> {
        let serial = self.goxlr_device.as_ref().filter(|_| self.page == Page::Overview)?;
        goxlr::connected().into_iter().find(|(s, ..)| s == serial).map(|(_, name, _)| name)
    }

    fn close_goxlr_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.goxlr_panel.take() {
            panel.update(cx, |panel, _| panel.release_pictures(window));
        }
    }

    pub(super) fn set_plugin_enabled(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        self.settings.plugin_config_mut(id).enabled = enabled;
        self.settings.save();
        let cfg = self.settings.plugin_config(id);
        let snapshot = self.plugin_snapshot();
        if let Err(err) = self.plugins.set_enabled(id, enabled, &cfg, &snapshot) {
            self.show_toast(err, true, cx);
        }
        if cfg!(target_os = "linux") && enabled && id == crate::plugins::PLUGIN_ID_GOXLR {
            self.scan_devices(cx);
        }
        cx.notify();
    }

    /// Updates a single plugin setting value, persists it, and notifies the plugin.
    pub(super) fn set_plugin_setting(
        &mut self,
        id: &str,
        key: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.settings
            .plugin_config_mut(id)
            .settings
            .insert(key.to_string(), value);
        self.settings.save();
        let cfg = self.settings.plugin_config(id);
        let snapshot = self.plugin_snapshot();
        self.plugins.notify_config_changed(id, &cfg, &snapshot);
        cx.notify();
    }

    /// Follows the mouse in use: connects it if unread and notifies enabled plugins.
    /// Event-driven via `active_mouse::subscribe()` (zero idle polling).
    fn watch_active_mouse(&mut self, cx: &mut Context<Self>) {
        use futures::StreamExt as _;
        let mut rx = crate::active_mouse::subscribe();
        cx.spawn(async move |view, cx| {
            while let Some(active) = rx.next().await {
                let updated = view.update(cx, |v: &mut Self, cx| {
                    // Not while a device page is open: connecting moves the selection.
                    let unread = v.devices.open.is_none()
                        && v.devices.writing.is_none()
                        && v.devices.tiles.iter().any(|t| {
                            Some(&t.key) == active.as_ref()
                                && !t.keyboard
                                && matches!(t.status, TileStatus::Idle | TileStatus::Failed(_))
                        });
                    if let (true, Some(key)) = (unread, &active) {
                        v.connect_tile(key, false, cx);
                    }
                    v.refresh_presence(cx);
                    if v.plugins.any_enabled() {
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Opens the held-button ring the first time a button with an assignment
    /// is held; the ring window keeps itself placed after that.
    fn watch_button_ring(&mut self, cx: &mut Context<Self>) {
        use futures::StreamExt as _;
        // OPENMOUSE_RING_PREVIEW=1 holds a sample button for eight seconds, so
        // the ring can be looked at without hardware. Deferred: the main window
        // is still being created here.
        if std::env::var_os("OPENMOUSE_RING_PREVIEW").is_some() {
            crate::hold_ring::preview();
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
                let _ = view.update(cx, |v: &mut Self, cx| {
                    if v.settings.hold_ring {
                        v.ring = crate::hold_ring::show(cx);
                    }
                });
                cx.background_executor().timer(std::time::Duration::from_secs(20)).await;
                crate::hold_ring::clear("preview");
            })
            .detach();
        }
        // Device actions picked in the radial menu come back here.
        let (commands, mut received) = futures::channel::mpsc::unbounded();
        crate::hold_ring::set_command_sender(commands);
        cx.spawn(async move |view, cx| {
            while let Some(command) = received.next().await {
                let _ = view.update(cx, |v: &mut Self, cx| v.run_ring_command(command, cx));
            }
        })
        .detach();
        let mut rx = crate::hold_ring::subscribe();
        cx.spawn(async move |view, cx| {
            while rx.next().await.is_some() {
                let updated = view.update(cx, |v: &mut Self, cx| {
                    if v.settings.hold_ring && v.ring.is_none() && crate::hold_ring::any_held() {
                        v.ring = crate::hold_ring::show(cx);
                    }
                    v.open_ring_menu(cx);
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Opens the radial menu when its trigger button goes down, fixed where
    /// the pointer was at that moment.
    fn open_ring_menu(&mut self, cx: &mut Context<Self>) {
        if !self.settings.ring_menu || crate::hold_ring::menu_trigger().is_some() {
            return;
        }
        let trigger = self.settings.ring_trigger;
        let Some(device) = crate::hold_ring::held_device_with(trigger) else { return };
        let Some(center) = crate::cursor::position() else { return };
        if self.ring.is_none() {
            self.ring = crate::hold_ring::show(cx);
        }
        if self.ring.is_some() {
            let slots = self.menu_slots();
            crate::hold_ring::open_menu(&device, trigger, center, slots);
        }
    }

    /// The ring menu's slots, with macro ids resolved to their names.
    fn menu_slots(&mut self) -> Vec<crate::hold_ring::MenuSlot> {
        let actions = self.settings.ring_actions();
        let mut library = None;
        actions
            .into_iter()
            .map(|action| {
                let label = if let Some(id) = action.strip_prefix("Macro:") {
                    let library = library.get_or_insert_with(|| crate::macro_runner::library::Library::load());
                    id.parse()
                        .ok()
                        .and_then(|id| library.get(id))
                        .map(|saved| saved.name.clone())
                        .unwrap_or_else(|| "Macro".to_string())
                } else if action.is_empty() {
                    "Off".to_string()
                } else {
                    action.clone()
                };
                crate::hold_ring::MenuSlot { action, label }
            })
            .collect()
    }

    /// Runs a device action picked in the ring menu.
    fn run_ring_command(&mut self, command: crate::hold_ring::RingCommand, cx: &mut Context<Self>) {
        use crate::hold_ring::RingCommand;
        match command {
            RingCommand::DpiUp | RingCommand::DpiDown => {
                let up = command == RingCommand::DpiUp;
                let next = {
                    let Some(tile) = self.devices.tiles.get(self.devices.selected) else { return };
                    let TileStatus::Connected(readout) = &tile.status else { return };
                    let Some(controls) = &readout.controls else { return };
                    let mut presets = controls.dpi_presets.clone();
                    presets.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let current = readout.dpi.unwrap_or(0.0);
                    if up {
                        presets.iter().copied().find(|p| *p > current + 0.5).or_else(|| presets.last().copied())
                    } else {
                        presets.iter().copied().rev().find(|p| *p < current - 0.5).or_else(|| presets.first().copied())
                    }
                };
                if let Some(next) = next {
                    self.write_setting("dpi", serde_json::json!(next), cx);
                }
            }
            RingCommand::NextProfile | RingCommand::PreviousProfile => {
                let forward = command == RingCommand::NextProfile;
                let target = {
                    let Some(list) = self.onboard() else { return };
                    let sectors: Vec<u32> = list.profiles.iter().filter(|p| p.enabled).map(|p| p.sector).collect();
                    let Some(current) = list.profiles.iter().find(|p| p.is_current).map(|p| p.sector) else { return };
                    let Some(index) = sectors.iter().position(|sector| *sector == current) else { return };
                    let next = if forward { (index + 1) % sectors.len() } else { (index + sectors.len() - 1) % sectors.len() };
                    sectors[next]
                };
                if let Some(key) = self.selected_key() {
                    self.onboard_action_for(key, "useProfile", serde_json::json!(target), cx);
                }
            }
        }
    }

    /// Writes or removes the OS launch-on-login entry and reflects the real
    /// outcome in the switch.
    fn set_launch_on_startup(&mut self, enabled: bool) {
        let result = if enabled { crate::autostart::enable() } else { crate::autostart::disable() };
        self.startup_error = result.err();
        self.settings.launch_on_startup = crate::autostart::is_enabled();
    }

    /// Starts the global left-click rescue shortcut if it is enabled in Settings.
    pub fn start_rescue_hotkey_if_enabled(&mut self, cx: &mut Context<Self>) {
        if self.settings.rescue_hotkey {
            self.set_rescue_hotkey(true, cx);
        }
    }

    /// Starts or stops the global left-click rescue shortcut listener.
    /// If the user cancels the desktop portal prompt on Linux, this flips the
    /// setting off and saves it so the prompt does not come back on next launch.
    pub fn set_rescue_hotkey(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.rescue_hotkey_gen = self.rescue_hotkey_gen.wrapping_add(1);
        let generation = self.rescue_hotkey_gen;
        if !enabled {
            crate::rescue_hotkey::stop();
            return;
        }
        enum RescueEvent {
            Pressed,
            Declined,
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<RescueEvent>();
        let tx_press = tx.clone();
        let tx_decline = tx;
        crate::rescue_hotkey::listen(
            move || {
                let _ = tx_press.unbounded_send(RescueEvent::Pressed);
            },
            move || {
                let _ = tx_decline.unbounded_send(RescueEvent::Declined);
            },
        );
        cx.spawn(async move |view, cx| {
            use futures::StreamExt as _;
            while let Some(event) = rx.next().await {
                match event {
                    RescueEvent::Pressed => {
                        let _ = view.update(cx, |v, cx| {
                            if v.rescue_hotkey_gen == generation {
                                v.restore_left_click(cx);
                            }
                        });
                    }
                    RescueEvent::Declined => {
                        let _ = view.update(cx, |v, cx| {
                            if v.rescue_hotkey_gen == generation {
                                v.settings.rescue_hotkey = false;
                                v.settings.save();
                                cx.notify();
                            }
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn show_toast(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.toast_seq += 1;
        let id = self.toast_seq;
        let text = text.into();
        let text = crate::i18n::lookup(&text)
            .map(str::to_string)
            .unwrap_or(text);
        self.toast = Some(Toast { id, text, error });
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.toast.as_ref().is_some_and(|t| t.id == id) {
                    v.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A message about a game: on the screen overlay (the game has focus, so
    /// the main window is not where the player is looking) or, for something
    /// they did in this window, as an in-app toast.
    fn announce(&mut self, text: String, error: bool, overlay: bool, cx: &mut Context<Self>) {
        if overlay {
            // Off means off: nothing on the screen.
            if self.settings.overlay_enabled {
                let corner = self.settings.overlay_corner;
                self.overlay = crate::overlay::show(cx, self.overlay.take(), text, error, corner);
                if self.settings.overlay_sound {
                    crate::audio::play(if error { crate::audio::Chime::Error } else { crate::audio::Chime::Success });
                }
            }
        } else {
            self.show_toast(text, error, cx);
        }
    }

    // ── game profiles ────────────────────────────────────────────────────

    /// Current page, for tests and owners that drive navigation.
    pub fn page(&self) -> Page {
        self.page
    }

    /// Switch page programmatically; mirrors sidebar `on_click`.
    pub fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let leaving_marketplace = self.page == Page::Plugins && page != Page::Plugins;
        self.page = page;
        if leaving_marketplace {
            self.theme_studio = None;
            if self.marketplace_preview.take().is_some() {
                self.repaint_theme(None, cx);
            }
        }
        if page != Page::Overview {
            if let Some((old_pid, _)) = self.plugin_device_open.take() {
                self.plugins.set_device_visibility(&old_pid, None);
            }
        }
        if page == Page::Plugins {
            self.refresh_marketplace(cx);
        }
        cx.notify();
    }

    /// Opens a plugin-registered virtual device page on Overview and notifies
    /// the plugin so it can stream live meters while visible.
    pub(super) fn open_plugin_device(
        &mut self,
        plugin_id: String,
        device_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Some((old_pid, _)) = self.plugin_device_open.take() {
            self.plugins.set_device_visibility(&old_pid, None);
        }
        self.page = Page::Overview;
        self.devices.open = None;
        self.goxlr_device = None;
        self.plugins.set_device_visibility(&plugin_id, Some(&device_id));
        self.plugin_device_open = Some((plugin_id, device_id));
        cx.notify();
    }

    pub(super) fn close_plugin_device(&mut self, cx: &mut Context<Self>) {
        if let Some((old_pid, _)) = self.plugin_device_open.take() {
            self.plugins.set_device_visibility(&old_pid, None);
        }
        cx.notify();
    }

    /// Adaptive reactive watcher for enabled sidecar plugins: sleeps when no
    /// sidecar is enabled, polls at 33ms (~30fps) only while a plugin device
    /// page is open, and only triggers GPUI repaints when `combined_ui_revision`
    /// actually advances.
    fn watch_sidecar_ui(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            loop {
                let Ok(interval_ms) = view.update(cx, |v: &mut Self, cx| {
                    if !v.plugins.any_sidecar_enabled() {
                        return 1000u64;
                    }
                    for (msg, err) in v.plugins.drain_toasts() {
                        v.show_toast(msg, err, cx);
                    }
                    let rev = v.plugins.combined_ui_revision();
                    if rev != v.plugin_ui_rev {
                        v.plugin_ui_rev = rev;
                        cx.notify();
                    }
                    if v.plugin_device_open.is_some() || v.plugin_open.is_some() {
                        33u64
                    } else {
                        250u64
                    }
                }) else {
                    return;
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(interval_ms))
                    .await;
            }
        })
        .detach();
    }

    /// Opens a specific plugin's configuration page on the Marketplace tab.
    pub fn open_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        self.page = Page::Plugins;
        self.marketplace_tab = plugins_page::MarketplaceTab::Plugins;
        self.plugin_open = Some(id.to_string());
        cx.notify();
    }

    /// Active sidebar width in px (respects collapse state and custom `--sidebar-width`).
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.sidebar_collapsed {
            SIDEBAR_COLLAPSED_W
        } else {
            let _ = SIDEBAR_W;
            crate::theme::active_style().sidebar_width()
        }
    }

    /// Current theme choice.
    pub fn theme(&self) -> ThemeChoice {
        self.settings.theme
    }

    /// Checks in the background whether conflicting peripheral software (Logitech
    /// G HUB, Razer Synapse, etc.) is currently running.
    pub(super) fn check_conflicting_apps(&mut self, cx: &mut Context<Self>) {
        let brands: Vec<String> = self
            .devices
            .tiles
            .iter()
            .map(|t| {
                if t.display_brand.is_empty() {
                    t.brand.clone()
                } else {
                    t.display_brand.clone()
                }
            })
            .collect();
        cx.spawn(async move |view, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { crate::conflict_apps::detect(&brands) })
                .await;
            let _ = view.update(cx, |v: &mut Self, cx| {
                if v.conflicting_apps != found {
                    v.conflicting_apps = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn render_conflict_alert(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.conflict_alert_dismissed || self.conflicting_apps.is_empty() {
            return None;
        }
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let amber = hsla(38.0 / 360.0, 0.92, 0.50, 1.0);

        let names: Vec<&str> = self.conflicting_apps.iter().map(|a| a.name).collect();
        let title = if names.len() == 1 {
            crate::i18n::tf(
                "{name} is running in the background",
                &[("name", names[0])],
            )
        } else {
            crate::i18n::tf(
                "{names} are running in the background",
                &[("names", &names.join(crate::i18n::t(" and ")))],
            )
        };
        let proc_hint: Vec<String> = self
            .conflicting_apps
            .iter()
            .flat_map(|a| a.processes.iter().take(2).cloned())
            .collect();

        Some(
            div()
                .px(px(PAGE_PAD))
                .pt_2()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .flex_wrap()
                        .gap_3()
                        .px_3p5()
                        .py_2p5()
                        .rounded_xl()
                        .border_1()
                        .border_color(Hsla { a: 0.55, ..amber })
                        .bg(Hsla { a: 0.12, ..amber })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(accent_badge("Conflict", amber, fg))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(title),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(crate::i18n::tf(
                                            "Running manufacturer software alongside OpenMouse can cause settings to freeze, time out, or revert. Close it from the system tray or Task Manager ({processes}).",
                                            &[("processes", &proc_hint.join(", "))],
                                        )),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("conflict-recheck")
                                        .compact()
                                        .label(crate::i18n::t("Recheck"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_conflicting_apps(cx);
                                        })),
                                )
                                .child(
                                    Button::new("conflict-dismiss")
                                        .compact()
                                        .label(crate::i18n::t("Dismiss"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.conflict_alert_dismissed = true;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Optional gradient wash and/or custom background image from the active CSS theme.
    fn render_theme_backdrop(&self, style: &crate::theme::ThemeStyle) -> Option<AnyElement> {
        let backdrop = &style.backdrop;
        let has_gradient = backdrop.gradient_from.is_some() || backdrop.gradient_to.is_some();
        let image_path = style.backdrop_image_path.clone();
        if !has_gradient && image_path.is_none() {
            return None;
        }
        let mut layer = div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .overflow_hidden();

        if let Some(path) = image_path {
            let fit = match backdrop.image_fit {
                crate::marketplace::BackdropFit::Cover => ObjectFit::Cover,
                crate::marketplace::BackdropFit::Contain => ObjectFit::Contain,
                crate::marketplace::BackdropFit::Fill => ObjectFit::Fill,
            };
            layer = layer.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w_full()
                    .h_full()
                    .opacity(backdrop.image_opacity.clamp(0.0, 1.0))
                    .child(img(path).size_full().object_fit(fit)),
            );
        }

        if has_gradient {
            let alpha = backdrop.gradient_opacity.clamp(0.0, 1.0);
            let from = backdrop
                .gradient_from
                .or(backdrop.gradient_to)
                .map(|c| Hsla { a: c.a * alpha, ..c })
                .unwrap_or(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.0 });
            let to = backdrop
                .gradient_to
                .map(|c| Hsla { a: c.a * alpha, ..c })
                .unwrap_or(Hsla { a: 0.0, ..from });
            layer = layer.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w_full()
                    .h_full()
                    .bg(linear_gradient(
                        backdrop.gradient_angle,
                        linear_color_stop(from, 0.0),
                        linear_color_stop(to, 1.0),
                    )),
            );
        }

        Some(layer.into_any_element())
    }

    fn render_page(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.page == Page::Settings {
            return self.render_settings(window, cx);
        }
        if self.page == Page::Updates {
            return self.render_updates(cx);
        }
        if self.page == Page::About {
            return self.render_about(cx);
        }
        if self.page == Page::Plugins {
            return self.render_plugins(window.viewport_size().width.into(), cx);
        }
        if self.page == Page::Games {
            if let Some(id) = self.profile_editor.clone() {
                let size = window.viewport_size();
                return self.render_profile_editor(&id, size.width.into(), size.height.into(), cx);
            }
            return self.render_games(cx);
        }
        if self.page == Page::Overview {
            let size = window.viewport_size();
            return self.render_overview(size.width.into(), size.height.into(), cx);
        }
        if self.page == Page::UsbMap {
            return self.render_usb_map(window.viewport_size().width.into(), cx);
        }
        self.render_supported(cx)
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page == Page::Games && self.profile_editor.is_some() {
            if let Some(target) = self.profile_target() {
                self.devices.selected = target;
            }
            if matches!(self.devices.tab, DeviceTab::Overview | DeviceTab::Profiles) {
                self.devices.tab = DeviceTab::Performance;
            }
        }
        let goxlr_on = self.settings.is_plugin_enabled(crate::plugins::PLUGIN_ID_GOXLR);
        if !goxlr_on {
            self.goxlr_device = None;
        }
        let on_device_page = self.page == Page::Overview && self.goxlr_device.is_some();
        if !goxlr_on || !on_device_page {
            self.close_goxlr_panel(window, cx);
        } else if self.goxlr_panel.is_none() {
            let serial = self.goxlr_device.clone();
            self.goxlr_panel = Some(cx.new(|cx| {
                let mut panel = goxlr::GoxlrPanel::new(cx);
                if let Some(serial) = serial {
                    panel.pick_serial(serial, cx);
                }
                panel
            }));
        }
        if let Some(serial) = self.goxlr_panel.as_ref().and_then(|panel| panel.read(cx).serial()) {
            self.goxlr_device = Some(serial);
        }
        let presence_open = (self.devices.open.clone().filter(|_| self.page == Page::Overview), self.open_goxlr());
        if self.presence_open != presence_open {
            self.presence_open = presence_open;
            self.notify_plugins();
        }
        self.ensure_control_sliders(window, cx);
        self.ensure_stage_sliders(window, cx);
        self.ensure_text_controls(window, cx);
        self.ensure_macro_recorder(cx);
        self.prepare_supported_page(window, cx);
        self.prepare_marketplace_page(window, cx);
        self.ensure_name_editor(window, cx);
        self.ensure_device_name_editor(window, cx);
        self.ensure_curve_editor(window, cx);
        self.ensure_receiver_panel(window, cx);
        self.ensure_keyboard_colour(window, cx);
        self.ensure_key_paint_picker(window, cx);
        self.ensure_keycode_input(window, cx);
        self.ensure_travel(window, cx);
        self.watch_twins(cx);
        // Kit's Root paints the translucent semantic background once.
        // Keep the app shell clear so overlapping layers do not compound alpha.
        let clear = Hsla {
            a: 0.0,
            ..cx.theme().background
        };
        // Linux client decorations: gpui-kit's resize bands reach 4px into the
        // content and don't block clicks. A press there would also arm the
        // title bar's window move, which never sees the release (the compositor
        // owns the resize grab), so the window then sticks to the cursor.
        // Keep the title bar out of those bands.
        let band = |tiled: bool| if tiled { px(0.) } else { px(4.) };
        let title_gap = match window.window_decorations() {
            Decorations::Client { tiling } => Edges {
                top: band(tiling.top),
                left: band(tiling.left),
                right: band(tiling.right),
                bottom: px(0.),
            },
            Decorations::Server => Edges::default(),
        };
        let style = crate::theme::active_style();
        let backdrop = self.render_theme_backdrop(&style);
        let toast = self.render_toast(cx);
        let ascii = self.render_ascii_background(window, cx);
        let crash_notice = self.render_crash_notice(cx);
        let confirm = self.render_confirm(cx);
        let app_picker = self.render_app_picker(window, cx);
        let sidebar_w = if self.sidebar_collapsed {
            SIDEBAR_COLLAPSED_W
        } else {
            style.sidebar_width()
        };
        // The sidebar's tint and divider run the window's full height, behind
        // the title bar too; the sidebar itself is transparent over it.
        let sidebar_backdrop = div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .h_full()
            .w(px(sidebar_w))
            .overflow_hidden()
            .border_r(px(style.border_width()))
            .border_color(style.border_color(cx.theme().border, 0.7))
            .bg(Hsla { a: style.sidebar_opacity(), ..cx.theme().sidebar })
            .children(chrome::render_nightly_sidebar_sky(
                self.sidebar_collapsed,
                cx.theme().foreground,
                cx.theme().primary,
            ));
        let titlebar_bg = style
            .titlebar_bg
            .map(|c| Hsla { a: style.sidebar_opacity().max(0.45), ..c })
            .unwrap_or(clear);
        div()
            .relative()
            .size_full()
            .font_family(cx.theme().font_family.clone())
            .children(backdrop)
            .child(ascii)
            .child(sidebar_backdrop)
            .child(
            div()
                .flex()
                .flex_col()
                .size_full()
                .text_color(cx.theme().foreground)
                .child(
                    div()
                        .pt(title_gap.top)
                        .pl(title_gap.left)
                        .pr(title_gap.right)
                        .child(TitleBar::new().bg(titlebar_bg).border_b_0().child(self.render_titlebar(cx))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_sidebar(cx))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .children(self.render_conflict_alert(cx))
                                .child(
                                    div()
                                        .flex()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h_0()
                                        .child(self.render_page(window, cx)),
                                ),
                        ),
                ),
        )
        .children(crash_notice)
        .children(app_picker)
        // Last, so a message is never drawn underneath the page.
        .children(toast)
        .children(confirm)
    }
}
