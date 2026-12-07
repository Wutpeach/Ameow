use gpui::*;
pub(super) fn prepare(window: &mut Window, bounds: Bounds<Pixels>, cx: &mut App) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
        };
        let hwnd = handle(window);
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        let _ = GetWindowRect(hwnd, &mut outer);
        let _ = GetClientRect(hwnd, &mut client);
        let _ = ClientToScreen(hwnd, &mut origin);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        let x = (f32::from(bounds.origin.x) * scale) as i32 - (origin.x - outer.left);
        let y = (f32::from(bounds.origin.y) * scale) as i32 - (origin.y - outer.top);
        let width =
            (f32::from(bounds.size.width) * scale) as i32 + outer.right - outer.left - client.right;
        let height = (f32::from(bounds.size.height) * scale) as i32 + outer.bottom
            - outer.top
            - client.bottom;
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        window.bounds_changed(cx);
    }
    let _ = (window, bounds, cx);
}
pub(super) fn configure(window: &Window, night: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Graphics::Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DwmSetWindowAttribute,
        };
        let corner = DWMWCP_ROUND;
        let dark: i32 = if night { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            handle(window),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        let _ = DwmSetWindowAttribute(
            handle(window),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of_val(&dark) as u32,
        );
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(window).window() {
        use objc2_app_kit::{NSWindowButton, NSWindowTitleVisibility};
        w.setHasShadow(true);
        w.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        for button in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = w.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
    }
    let _ = (window, night);
}

#[cfg(windows)]
fn handle(window: &Window) -> windows::Win32::Foundation::HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window)
        .expect("Notes native window")
        .as_raw()
    else {
        unreachable!()
    };
    windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)
}
pub(super) fn show(window: &mut Window, cx: &mut App) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let hwnd = handle(window);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(w) = crate::native::handle(window).window() {
            w.setLevel(3);
            if w.isMiniaturized() {
                w.deminiaturize(None);
            }
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(crate::native::marker())
                .activateIgnoringOtherApps(true);
            w.makeKeyAndOrderFront(None);
        }
    }
    window.activate_window();
    window.refresh();
    let _ = cx;
}
pub(super) fn hide(window: &Window) {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            handle(window),
            windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
        );
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(window).window() {
        w.orderOut(None);
    }
}
pub(super) fn restore_quiet(window: &Window) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(handle(window), Some(HWND_TOPMOST), 0,0,0,0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(window).window() { w.orderFront(None); }
    let _ = window;
}
pub(super) fn active(window: &Window) -> bool {
    #[cfg(windows)]
    unsafe {
        return windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == handle(window);
    }
    #[cfg(target_os = "macos")]
    {
        crate::native::handle(window)
            .window()
            .is_some_and(|w| w.isKeyWindow())
    }
}
pub(super) fn resize_quiet(window: &mut Window, size: Size<Pixels>, cx: &mut App) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let hwnd = handle(window);
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let _ = GetWindowRect(hwnd, &mut outer);
        let _ = GetClientRect(hwnd, &mut client);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        let width =
            (f32::from(size.width) * scale) as i32 + outer.right - outer.left - client.right;
        let height =
            (f32::from(size.height) * scale) as i32 + outer.bottom - outer.top - client.bottom;
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        window.bounds_changed(cx);
    }
    #[cfg(not(windows))]
    window.resize(size);
    let _ = cx;
}
#[cfg(all(feature = "notes-fixture", debug_assertions))]
pub(super) fn snapshot(window: &Window) -> serde_json::Value {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::*,
        };
        let hwnd = handle(window);
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        let _ = GetWindowRect(hwnd, &mut outer);
        let _ = GetClientRect(hwnd, &mut client);
        let _ = ClientToScreen(hwnd, &mut origin);
        return serde_json::json!({
            "platform":"windows","hwnd":hwnd.0 as usize,"style":GetWindowLongPtrW(hwnd,GWL_STYLE),"exstyle":GetWindowLongPtrW(hwnd,GWL_EXSTYLE),
            "windowRect":[outer.left,outer.top,outer.right,outer.bottom],"clientRect":[client.left,client.top,client.right,client.bottom],
            "clientOrigin":[origin.x,origin.y],"visible":IsWindowVisible(hwnd).as_bool(),
            "foreground":GetForegroundWindow().0 as usize,"dpi":windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd),
            "hitLeft":SendMessageW(hwnd,WM_NCHITTEST,None,Some(windows::Win32::Foundation::LPARAM((((outer.left+1)&65535)|(((outer.top+outer.bottom)/2&65535)<<16))as isize))).0,
        });
    }
    #[cfg(not(windows))]
    serde_json::json!({"platform":std::env::consts::OS,"viewport":[f32::from(window.viewport_size().width),f32::from(window.viewport_size().height)]})
}
#[cfg(all(feature = "notes-fixture", debug_assertions))]
pub(super) fn show_quiet(window: &Window) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let hwnd = handle(window);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE.0 as isize,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    let _ = window;
}
