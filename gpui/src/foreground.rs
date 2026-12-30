use futures::channel::mpsc;
use futures::StreamExt;
use std::sync::{Mutex, PoisonError};

static LISTENER: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

pub const REPORTED: bool = cfg!(windows);

pub struct Changes(mpsc::Receiver<()>);

pub fn changes() -> Changes {
    let (sender, receiver) = mpsc::channel(0);
    *LISTENER.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    #[cfg(windows)]
    win::start();
    Changes(receiver)
}

impl Changes {
    pub async fn next(&mut self) {
        if self.0.next().await.is_none() {
            std::future::pending::<()>().await;
        }
    }

    pub fn forget(&mut self) {
        while self.0.try_recv().is_ok() {}
    }
}

#[cfg(any(windows, test))]
fn changed() {
    if let Some(listener) = LISTENER.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        let _ = listener.try_send(());
    }
}

#[cfg(windows)]
mod win {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT};

    pub fn start() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let started = std::thread::Builder::new().name("foreground".into()).spawn(|| unsafe {
                let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_change), 0, 0, WINEVENT_OUTOFCONTEXT);
                if hook.is_null() {
                    crate::logging::log("[games] Windows does not report window changes, games are noticed within 2 seconds");
                    return;
                }
                let mut message = MSG::default();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&message);
                }
                UnhookWinEvent(hook);
            });
            if let Err(error) = started {
                crate::logging::log(&format!("[games] window changes are not watched: {error}"));
            }
        });
    }

    unsafe extern "system" fn on_change(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        super::changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt;

    #[test]
    fn many_window_changes_wake_the_listener_once() {
        let mut first = changes();
        assert!(first.next().now_or_never().is_none());
        for _ in 0..5 {
            changed();
        }
        assert!(first.next().now_or_never().is_some());
        first.forget();
        assert!(first.next().now_or_never().is_none());
        changed();
        first.forget();
        assert!(first.next().now_or_never().is_none());
        let mut second = changes();
        assert!(first.next().now_or_never().is_none());
        changed();
        assert!(second.next().now_or_never().is_some());
        assert!(first.next().now_or_never().is_none());
    }
}
