use gpui::{App, Bounds, Pixels, Window};

#[cfg(windows)]
const OVERLAY_HIT_TEST: usize = 0x414d4341;

#[cfg(windows)]
unsafe extern "system" fn overlay_hit_test(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
    id: usize,
    _: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::LRESULT,
        UI::{Shell::*, WindowsAndMessaging::*},
    };
    if message == WM_NCHITTEST {
        return if unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32 & WS_DISABLED.0 != 0 {
            LRESULT(HTTRANSPARENT as isize)
        } else {
            LRESULT(HTCLIENT as isize)
        };
    }
    if message == WM_SHOWWINDOW && std::env::var_os("AMEOW_CAPTURE_TRACE").is_some() {
        let mut rect = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            eprintln!(
                "capture_trace phase=native_show_message visible={} rect={},{},{},{} tick_ms={}",
                wp.0 != 0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
            );
        }
    }
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(overlay_hit_test), id) };
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

#[cfg(windows)]
pub(super) fn hwnd(window: &Window) -> Result<windows::Win32::Foundation::HWND, String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
        .map_err(|error| error.to_string())?
        .as_raw()
    else {
        return Err("Screenshot native handle unavailable".into());
    };
    Ok(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _))
}

#[cfg(windows)]
pub(crate) fn prepare_overlay(
    hwnd: windows::Win32::Foundation::HWND,
    rect: ameow_next::screen_capture::PixelRect,
    passive: bool,
) -> Result<(), String> {
    use windows::Win32::{
        Graphics::Dwm::*,
        UI::{Shell::SetWindowSubclass, WindowsAndMessaging::*},
    };
    unsafe {
        if std::env::var_os("AMEOW_CAPTURE_TRACE").is_some() {
            eprintln!(
                "capture_trace phase=native_overlay_before_prepare style={} exstyle={} visible={}",
                GetWindowLongPtrW(hwnd, GWL_STYLE),
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE),
                IsWindowVisible(hwnd).as_bool()
            );
        }
        if IsWindowVisible(hwnd).as_bool() {
            return Err("Screenshot overlay must be prepared while hidden".into());
        }
        let cloaked = windows::core::BOOL(1);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloaked as *const _ as *const _,
            std::mem::size_of_val(&cloaked) as u32,
        )
        .map_err(|error| format!("Prepare hidden screenshot composition: {error}"))?;
        if !SetWindowSubclass(hwnd, Some(overlay_hit_test), OVERLAY_HIT_TEST, 0).as_bool() {
            return Err("Screenshot overlay input boundary could not be installed".into());
        }
        let mut style = WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        if passive {
            style |= WS_DISABLED;
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, style.0 as isize);
        let mut extended = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & !WS_EX_APPWINDOW.0)
            | WS_EX_TOOLWINDOW.0
            | WS_EX_TOPMOST.0;
        if passive {
            extended |= WS_EX_NOACTIVATE.0;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 != style.0
            || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 != extended
        {
            return Err("Screenshot overlay style could not be applied".into());
        }
        let disabled = windows::core::BOOL(1);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disabled as *const _ as *const _,
            std::mem::size_of_val(&disabled) as u32,
        )
        .map_err(|error| format!("Screenshot overlay transitions: {error}"))?;
        if std::env::var_os("AMEOW_CAPTURE_TRACE").is_some() {
            eprintln!("capture_trace phase=native_transition_request disabled=true result=S_OK");
        }
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
        .map_err(|error| format!("Position screenshot overlay: {error}"))?;
    }
    Ok(())
}

pub(crate) fn promote_pin(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Graphics::Dwm::*,
            UI::{Shell::RemoveWindowSubclass, WindowsAndMessaging::*},
        };
        let hwnd = hwnd(window)?;
        let _ = RemoveWindowSubclass(hwnd, Some(overlay_hit_test), OVERLAY_HIT_TEST);
        let style = (GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & !WS_POPUP.0)
            | WS_SYSMENU.0
            | WS_THICKFRAME.0
            | WS_MAXIMIZEBOX.0;
        let extended =
            (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & !WS_EX_TOOLWINDOW.0) | WS_EX_APPWINDOW.0;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        let disabled = windows::core::BOOL(0);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &disabled as *const _ as *const _,
            std::mem::size_of_val(&disabled) as u32,
        )
        .map_err(|error| format!("Reveal PIN window: {error}"))?;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disabled as *const _ as *const _,
            std::mem::size_of_val(&disabled) as u32,
        )
        .map_err(|error| format!("Restore PIN transitions: {error}"))?;
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .map_err(|error| format!("Restore PIN window: {error}"))?;
    }
    let _ = window;
    Ok(())
}

pub(crate) fn activate_overlay(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
        let hwnd = hwnd(window)?;
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        SetFocus(Some(hwnd)).map_err(|error| format!("Focus screenshot overlay: {error}"))?;
    }
    #[cfg(not(windows))]
    window.activate_window();
    Ok(())
}

#[cfg(windows)]
pub(crate) fn show_overlay(window: &Window, focus: bool) -> Result<(), String> {
    use windows::Win32::Graphics::Dwm::*;
    unsafe { DwmFlush() }.map_err(|error| format!("Submit screenshot composition: {error}"))?;
    cloak_overlay(window, false)?;
    if focus {
        activate_overlay(window)?;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn cloak_overlay(window: &Window, hidden: bool) -> Result<(), String> {
    use windows::Win32::Graphics::Dwm::*;
    let cloak = windows::core::BOOL(i32::from(hidden));
    unsafe {
        DwmSetWindowAttribute(
            hwnd(window)?,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        )
    }
    .map_err(|error| format!("Set screenshot composition visibility: {error}"))
}

#[cfg(windows)]
pub(crate) fn prime_overlay(hwnd: windows::Win32::Foundation::HWND) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    // GPUI parks hidden HWNDs. A shown-but-cloaked HWND receives frame requests
    // without exposing its surface or consuming the backend's cached placement.
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            return Ok(());
        }
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
        .map_err(|error| format!("Start hidden screenshot composition: {error}"))?;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn park_overlay(hwnd: windows::Win32::Foundation::HWND) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW,
        )
    }
    .map_err(|error| format!("Park screenshot overlay: {error}"))
}

#[cfg(windows)]
pub(super) fn cursor_position() -> Result<(i32, i32), String> {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }
        .map_err(|error| format!("Read screenshot pointer: {error}"))?;
    Ok((point.x, point.y))
}

#[cfg(windows)]
pub(super) fn release_overlay_capture(window: &Window) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};
    if let Ok(hwnd) = hwnd(window)
        && unsafe { GetCapture() } == hwnd
    {
        let _ = unsafe { ReleaseCapture() };
    }
}

#[cfg(windows)]
pub(crate) fn pointer_inside(window: &Window) -> bool {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::*,
    };
    let Ok(hwnd) = hwnd(window) else {
        return false;
    };
    let mut point = POINT::default();
    let mut rect = RECT::default();
    unsafe {
        GetCursorPos(&mut point).is_ok()
            && GetWindowRect(hwnd, &mut rect).is_ok()
            && point.x >= rect.left
            && point.x < rect.right
            && point.y >= rect.top
            && point.y < rect.bottom
    }
}

pub(crate) fn place(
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
