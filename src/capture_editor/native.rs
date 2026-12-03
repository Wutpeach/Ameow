use gpui::{App, Bounds, Pixels, Window};

/// Place the client area in GPUI logical coordinates, preserving each display's DPI.
pub(super) fn place(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    cx: &mut App,
) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
        };
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
            .map_err(|e| e.to_string())?
            .as_raw()
        else {
            return Err("Screenshot native handle unavailable".into());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        GetWindowRect(hwnd, &mut outer).map_err(|e| e.to_string())?;
        GetClientRect(hwnd, &mut client).map_err(|e| e.to_string())?;
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return Err("Read screenshot client origin failed".into());
        }
        let scale = GetDpiForWindow(hwnd) as f32 / 96.;
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            (bounds.origin.x.as_f32() * scale) as i32 - (origin.x - outer.left),
            (bounds.origin.y.as_f32() * scale) as i32 - (origin.y - outer.top),
            (bounds.size.width.as_f32() * scale) as i32 + outer.right - outer.left - client.right,
            (bounds.size.height.as_f32() * scale) as i32 + outer.bottom - outer.top - client.bottom,
            SWP_NOACTIVATE,
        )
        .map_err(|e| e.to_string())?;
        window.bounds_changed(cx);
    }
    #[cfg(target_os = "macos")]
    if let Some(native) = crate::native::handle(window).window() {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        native.setLevel(3);
        native.setFrame_display(
            NSRect::new(
                NSPoint::new(
                    bounds.origin.x.as_f32() as f64,
                    crate::native::desktop_top()
                        - bounds.origin.y.as_f32() as f64
                        - bounds.size.height.as_f32() as f64,
                ),
                NSSize::new(
                    bounds.size.width.as_f32() as f64,
                    bounds.size.height.as_f32() as f64,
                ),
            ),
            true,
        );
        window.bounds_changed(cx);
    }
    let _ = (window, bounds, cx);
    Ok(())
}
