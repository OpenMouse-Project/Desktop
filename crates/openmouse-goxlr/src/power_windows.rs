//! A hidden top-level window that forwards Windows sleep, wake and session end
//! to the GoXLR worker, as goxlr-utility's tray window does. Message-only
//! windows do not receive these broadcasts, so this one is top-level but never
//! shown.

use std::ptr::null_mut;

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, ENDSESSION_CRITICAL, GetMessageW, MSG,
        PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, RegisterClassW, TranslateMessage, WM_ENDSESSION,
        WM_POWERBROADCAST, WM_QUERYENDSESSION, WNDCLASSW, WS_POPUP,
    },
};

use super::PowerEvent;

pub fn spawn() {
    let spawned = std::thread::Builder::new()
        .name("goxlr-power".into())
        .spawn(|| unsafe {
            let class: Vec<u16> = "OpenMouseDesktopGoXLRPower\0".encode_utf16().collect();
            let instance = GetModuleHandleW(null_mut());
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null_mut(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if hwnd.is_null() {
                log::warn!("could not create the GoXLR power window");
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    if let Err(error) = spawned {
        log::warn!("could not start the GoXLR power thread: {error}");
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_POWERBROADCAST if wparam as u32 == PBT_APMSUSPEND => super::power(PowerEvent::Sleep),
        WM_POWERBROADCAST if wparam as u32 == PBT_APMRESUMEAUTOMATIC => {
            super::power(PowerEvent::Wake)
        }
        WM_QUERYENDSESSION => {
            let critical = lparam as u32 & ENDSESSION_CRITICAL != 0;
            super::power(PowerEvent::EndSession { critical });
            return 1;
        }
        // The session is not ending after all (another app vetoed it).
        WM_ENDSESSION if wparam == 0 => super::power(PowerEvent::EndSessionCancelled),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
