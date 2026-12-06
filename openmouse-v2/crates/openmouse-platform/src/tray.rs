use std::sync::Arc;

pub type TrayCallback = Arc<dyn Fn() + Send + Sync>;

#[cfg(target_os = "linux")]
mod platform_tray {
    use super::*;
    use ksni::blocking::TrayMethods as _;

    pub struct AppTray {
        pub title: String,
        pub on_show: TrayCallback,
        pub on_quit: TrayCallback,
    }

    impl ksni::Tray for AppTray {
        fn id(&self) -> String { "app.openmouse.desktop".into() }
        fn title(&self) -> String { self.title.clone() }
        fn activate(&mut self, _x: i32, _y: i32) { (self.on_show)(); }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            vec![ksni::MenuItem::Standard(ksni::menu::StandardItem {
                label: "Show OpenMouse".into(),
                enabled: true,
                visible: true,
                icon_name: String::new(),
                icon_data: Vec::new(),
                shortcut: Vec::new(),
                disposition: ksni::menu::Disposition::Normal,
                activate: Box::new(|tray: &mut AppTray| (tray.on_show)()),
            }),
            ksni::MenuItem::Standard(ksni::menu::StandardItem {
                label: "Quit OpenMouse".into(),
                enabled: true,
                visible: true,
                icon_name: String::new(),
                icon_data: Vec::new(),
                shortcut: Vec::new(),
                disposition: ksni::menu::Disposition::Normal,
                activate: Box::new(|tray: &mut AppTray| (tray.on_quit)()),
            }),
        ]
        }
    }

    pub struct PlatformTray {
        pub _handle: ksni::blocking::Handle<AppTray>,
    }

    pub fn create(title: &str, on_show: TrayCallback, on_quit: TrayCallback) -> Result<PlatformTray, String> {
        let tray = AppTray { title: title.to_string(), on_show, on_quit };
        let handle = tray.spawn().map_err(|e| e.to_string())?;
        Ok(PlatformTray { _handle: handle })
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod platform_tray {
    use super::*;
    use tray_icon::{TrayIcon, TrayIconBuilder, menu::{Menu, MenuItem, MenuEvent}};

    pub struct PlatformTray {
        pub _icon: TrayIcon,
        pub _show_item_id: String,
        pub _quit_item_id: String,
    }

    pub fn create(title: &str, on_show: TrayCallback, on_quit: TrayCallback) -> Result<PlatformTray, String> {
        let menu = Menu::new();
        let show = MenuItem::new("Show OpenMouse", true, None);
        let show_item_id = show.id().clone();
        menu.append(&show).map_err(|e| e.to_string())?;
        let quit = MenuItem::new("Quit OpenMouse", true, None);
        let quit_item_id = quit.id().clone();
        menu.append(&quit).map_err(|e| e.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_tooltip(title)
            .with_menu(Box::new(menu))
            .build()
            .map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if event.id == show_item_id { on_show(); }
                if event.id == quit_item_id { on_quit(); }
            }
        });
        Ok(PlatformTray { _icon: icon, _show_item_id: show_item_id, _quit_item_id: quit_item_id })
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod platform_tray {
    use super::*;
    pub struct PlatformTray;
    pub fn create(_title: &str, _on_show: TrayCallback, _on_quit: TrayCallback) -> Result<PlatformTray, String> {
        Err("tray unsupported on this platform".into())
    }
}

pub struct TrayController {
    _inner: platform_tray::PlatformTray,
    pub title: String,
}

impl TrayController {
    pub fn new(
        title: &str,
        on_show: impl Fn() + Send + Sync + 'static,
        on_quit: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let inner = platform_tray::create(title, Arc::new(on_show), Arc::new(on_quit))?;
        Ok(Self { _inner: inner, title: title.to_string() })
    }
    pub fn is_available() -> bool {
        cfg!(any(target_os = "linux", windows, target_os = "macos"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_availability_matches_platform() {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        assert!(TrayController::is_available());
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        assert!(!TrayController::is_available());
    }
}
