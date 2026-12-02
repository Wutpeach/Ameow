use gpui::*;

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
