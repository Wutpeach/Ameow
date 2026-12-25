use gpui::{Bounds, Pixels, Window};

#[cfg(target_os = "macos")]
mod pin_light_macos;
#[cfg(windows)]
mod pin_shadow;
#[cfg(windows)]
pub(super) use pin_shadow::prepare_thumbnail;
#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn pin_dark(
    window: &Window,
    image: &image::RgbaImage,
) -> Result<image::RgbaImage, String> {
    pin_shadow::evidence_dark(hwnd(window)?, image)
}
mod shadow_raster;
#[cfg(target_os = "macos")]
pub(super) use pin_light_macos::PinLight;

#[cfg(windows)]
const OVERLAY_HIT_TEST: usize = 0x414d4341;

#[cfg(windows)]
const PIN_FRAME: usize = 0x414d5049;

#[cfg(windows)]
unsafe extern "system" fn pin_frame(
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
    match message {
        // Give every pixel to GPUI. The separate shadow never changes this rect.
        WM_NCCALCSIZE => return LRESULT(0),
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        // GPUI translates NC presses back into client presses. A posted move
        // must reach the system directly or it will enqueue itself again.
        WM_NCLBUTTONDOWN if wp.0 == HTCAPTION as usize => {
            return unsafe { DefWindowProcW(hwnd, message, wp, lp) };
        }
        WM_GETMINMAXINFO => {
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            if lp.0 != 0 {
                let limits = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                limits.ptMinTrackSize.x = 1;
                limits.ptMinTrackSize.y = 1;
            }
            return result;
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(pin_frame), id) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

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
            UI::{
                Controls::MARGINS,
                Shell::{RemoveWindowSubclass, SetWindowSubclass},
                WindowsAndMessaging::*,
            },
        };
        let hwnd = hwnd(window)?;
        if !SetWindowSubclass(hwnd, Some(pin_frame), PIN_FRAME, 0).as_bool() {
            return Err("PIN client frame could not be installed".into());
        }
        let _ = RemoveWindowSubclass(hwnd, Some(overlay_hit_test), OVERLAY_HIT_TEST);
        let style = (GetWindowLongPtrW(hwnd, GWL_STYLE) as u32
            & !(WS_CAPTION
                | WS_THICKFRAME
                | WS_SYSMENU
                | WS_MAXIMIZEBOX
                | WS_MINIMIZEBOX
                | WS_DISABLED)
                .0)
            | (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0;
        let extended = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32
            & !(WS_EX_APPWINDOW
                | WS_EX_WINDOWEDGE
                | WS_EX_CLIENTEDGE
                | WS_EX_DLGMODALFRAME
                | WS_EX_STATICEDGE
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT)
                .0)
            | WS_EX_TOOLWINDOW.0;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        // NCCALCSIZE controls the client rectangle. Verify required flags only.
        let actual = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (actual ^ style) & (WS_POPUP | WS_THICKFRAME | WS_DISABLED | WS_CAPTION).0 != 0
            || (ex ^ extended)
                & (WS_EX_TOOLWINDOW | WS_EX_APPWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0
                != 0
        {
            return Err(format!(
                "PIN window style could not be applied ({actual:x}/{ex:x})"
            ));
        }
        let policy = DWMNCRP_DISABLED;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&policy as *const DWMNCRENDERINGPOLICY).cast(),
            std::mem::size_of_val(&policy) as u32,
        )
        .map_err(|error| format!("Disable PIN non-client rendering: {error}"))?;
        let margins = MARGINS::default();
        DwmExtendFrameIntoClientArea(hwnd, &margins)
            .map_err(|error| format!("Clear PIN non-client margins: {error}"))?;
        let corner = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
        let disabled = windows::core::BOOL(0);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disabled as *const _ as *const _,
            std::mem::size_of_val(&disabled) as u32,
        )
        .map_err(|error| format!("Restore PIN transitions: {error}"))?;
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
        .map_err(|error| format!("Apply PIN frame: {error}"))?;
        pin_shadow::install(hwnd)?;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSColor, NSWindowStyleMask, NSWindowTitleVisibility};
        use objc2_foundation::NSSize;
        let native = crate::native::handle(window)
            .window()
            .ok_or("PIN native window unavailable")?;
        let style = NSWindowStyleMask::Borderless
            | (native.styleMask() & NSWindowStyleMask::NonactivatingPanel);
        native.setStyleMask(style);
        native.setMinSize(NSSize::new(1., 1.));
        native.setContentMinSize(NSSize::new(1., 1.));
        native.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        native.setTitlebarAppearsTransparent(true);
        native.setLevel(3);
        native.setHidesOnDeactivate(false);
        native.setMovable(true);
        native.setMovableByWindowBackground(false);
        native.setOpaque(false);
        // Match GPUI's nonzero transparent backing, which keeps AppKit shadows.
        let background = NSColor::colorWithSRGBRed_green_blue_alpha(0., 0., 0., 0.0001);
        native.setBackgroundColor(Some(&background));
        native.setHasShadow(true);
        native.invalidateShadow();
    }
    let _ = window;
    Ok(())
}

#[cfg(all(windows, not(test)))]
pub(super) fn set_pin_selected(
    window: &Window,
    selected: bool,
    thumbnail: bool,
) -> Result<(), String> {
    pin_shadow::set_selected(hwnd(window)?, selected, thumbnail)
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn pin_shadow_evidence(
    window: &Window,
    screenshot: &image::RgbaImage,
) -> Result<image::RgbaImage, String> {
    #[cfg(windows)]
    return pin_shadow::evidence(hwnd(window)?, screenshot);
    #[cfg(not(windows))]
    {
        let _ = (window, screenshot);
        Err("PIN shadow pixel evidence is implemented on Windows".into())
    }
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn pin_shadow_receipt(window: &Window) -> Result<serde_json::Value, String> {
    #[cfg(windows)]
    return pin_shadow::receipt(hwnd(window)?);
    #[cfg(not(windows))]
    {
        let _ = window;
        Err("PIN shadow native receipt is implemented on Windows".into())
    }
}

pub(super) fn pin_bounds(window: &Window) -> Bounds<Pixels> {
    #[cfg(windows)]
    if let Ok(hwnd) = hwnd(window) {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect},
        };
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            if dpi != 0
                && GetClientRect(hwnd, &mut rect).is_ok()
                && ClientToScreen(hwnd, &mut origin).as_bool()
            {
                let logical = |value: i32| gpui::px(value as f32 * 96. / dpi as f32);
                return Bounds::new(
                    gpui::point(logical(origin.x), logical(origin.y)),
                    gpui::size(
                        logical(rect.right - rect.left),
                        logical(rect.bottom - rect.top),
                    ),
                );
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(native) = crate::native::handle(window).window() {
        let rect = native.contentRectForFrameRect(native.frame());
        return Bounds::new(
            gpui::point(
                gpui::px(rect.origin.x as f32),
                gpui::px((crate::native::desktop_top() - rect.origin.y - rect.size.height) as f32),
            ),
            gpui::size(
                gpui::px(rect.size.width as f32),
                gpui::px(rect.size.height as f32),
            ),
        );
    }
    window.bounds()
}

pub(super) fn start_pin_move(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::{Input::KeyboardAndMouse::ReleaseCapture, WindowsAndMessaging::*},
        };
        // GPUI 0.3.11's Windows backend inherits a no-op start_window_move.
        // Post the move so the system modal loop starts after the GPUI borrow.
        let hwnd = hwnd(window)?;
        let _ = ReleaseCapture();
        PostMessageW(
            Some(hwnd),
            WM_NCLBUTTONDOWN,
            WPARAM(HTCAPTION as usize),
            LPARAM(GetMessagePos() as isize),
        )
        .map_err(|error| format!("Move PIN window: {error}"))?;
    }
    #[cfg(not(windows))]
    window.start_window_move();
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
    let handle = hwnd(window)?;
    pin_shadow::set_cloaked(handle, hidden);
    unsafe {
        DwmSetWindowAttribute(
            handle,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        )
    }
    .map_err(|error| format!("Set screenshot composition visibility: {error}"))?;
    pin_shadow::refresh(handle);
    Ok(())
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

#[cfg(windows)]
pub(super) fn place_client(
    hwnd: windows::Win32::Foundation::HWND,
    bounds: Bounds<Pixels>,
    scale: f32,
) -> Result<(), String> {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };
    let coord = |p: Pixels| (p.as_f32() * scale).round() as i32;
    unsafe {
        // A monitor transition can synchronously re-size the window for DPI.
        // Reapply the requested pixel rectangle only if that happened.
        for _ in 0..2 {
            let dpi = GetDpiForWindow(hwnd);
            let mut outer = RECT::default();
            let mut client = RECT::default();
            let mut origin = POINT::default();
            GetWindowRect(hwnd, &mut outer).map_err(|e| e.to_string())?;
            GetClientRect(hwnd, &mut client).map_err(|e| e.to_string())?;
            if !ClientToScreen(hwnd, &mut origin).as_bool() {
                return Err("Read screenshot client origin failed".into());
            }
            // DefWindowProc otherwise enforces a caption-sized minimum even
            // with a 1px tracking minimum on a borderless thick frame.
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                coord(bounds.left()) + outer.left - origin.x,
                coord(bounds.top()) + outer.top - origin.y,
                coord(bounds.size.width).max(1) + outer.right - outer.left - client.right,
                coord(bounds.size.height).max(1) + outer.bottom - outer.top - client.bottom,
                SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_NOOWNERZORDER,
            )
            .map_err(|e| e.to_string())?;
            if dpi == GetDpiForWindow(hwnd) {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(any(not(windows), all(feature = "screen-tools-fixture", debug_assertions)))]
pub(crate) fn place(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    cx: &mut gpui::App,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        place_client(hwnd(window)?, bounds, window.scale_factor())?;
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
