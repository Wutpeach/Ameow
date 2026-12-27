use super::popup::Placement;
use gpui::*;
#[cfg(windows)]
#[path = "notes_native_pointer.rs"]
pub(super) mod pointer;
#[cfg(windows)]
#[path = "notes_native_shadow.rs"]
mod shadow;

#[cfg(target_os = "macos")]
pub(super) fn confirm_permanent_delete(
    window: &Window,
    message: &str,
    detail: &str,
    cancel: &str,
    delete: &str,
    respond: impl FnOnce(bool) + 'static,
) {
    use block2::RcBlock;
    use objc2_app_kit::{NSAlert, NSAlertSecondButtonReturn, NSAlertStyle};
    use objc2_foundation::NSString;
    use std::cell::Cell;

    let Some(owner) = crate::native::handle(window).window() else {
        respond(false);
        return;
    };
    let alert = NSAlert::new(crate::native::marker());
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(detail));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(cancel));
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    let delete = alert.addButtonWithTitle(&NSString::from_str(delete));
    delete.setKeyEquivalent(&NSString::from_str(""));
    alert.window().setInitialFirstResponder(Some(&cancel));
    let respond = Cell::new(Some(respond));
    let complete = RcBlock::new(move |response| {
        if let Some(respond) = respond.take() {
            respond(response == NSAlertSecondButtonReturn);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&owner, Some(&complete));
}

pub(super) fn popup_space(w: &Window, cx: &App) -> Option<(Point<Pixels>, Bounds<Pixels>, f32)> {
    #[cfg(windows)]
    {
        use windows::Win32::{Foundation::POINT, Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow};
        let hwnd = handle(w);
        let mut origin = POINT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !ClientToScreen(hwnd, &mut origin).as_bool()
                || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
            {
                return None;
            }
            let scale = (GetDpiForWindow(hwnd) as f32 / 96.).max(1. / 96.);
            let logical = |x| px(x as f32 / scale);
            let r = info.rcWork;
            let work = Bounds::new(
                point(logical(r.left), logical(r.top)),
                size(logical(r.right - r.left), logical(r.bottom - r.top)),
            );
            let _ = cx;
            Some((point(logical(origin.x), logical(origin.y)), work, scale))
        }
    }
    #[cfg(target_os = "macos")]
    {
        use crate::native::{handle, rect_edges};
        let native = handle(w).window()?;
        let frame = rect_edges(native.frame());
        let work = native.screen().map(|s| rect_edges(s.visibleFrame()));
        let _ = cx;
        work.map(|r| {
            (
                point(px(frame[0]), px(frame[1])),
                Bounds::new(
                    point(px(r[0]), px(r[1])),
                    size(px(r[2] - r[0]), px(r[3] - r[1])),
                ),
                1.,
            )
        })
    }
}

pub(super) fn configure_popup(parent: &Window, popup: &Window, passive: bool, query_shadow: bool, cx: &App) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Graphics::Dwm::*,
            UI::{Shell::SetWindowSubclass, WindowsAndMessaging::*},
        };
        let hwnd = handle(popup);
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, handle(parent).0 as isize);
        let policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&policy as *const DWMNCRENDERINGPOLICY).cast(),
            std::mem::size_of_val(&policy) as u32,
        );
        if passive {
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE.0 as isize,
            );
            let _ = SetWindowSubclass(hwnd, Some(popup_input), 0x4e50, 0);
        } else if query_shadow {
            let _ = SetWindowSubclass(hwnd, Some(popup_input), 0x4e50, 2);
        }
        pointer::install_popup_press(popup, cx);
    }
    #[cfg(target_os = "macos")]
    if let Some(popup) = crate::native::handle(popup).window() {
        let _ = (query_shadow, cx);
        crate::native::configure_overlay(&popup);
        popup.setHasShadow(true);
        if let Ok(panel) = popup.clone().downcast::<objc2_app_kit::NSPanel>() {
            panel.setBecomesKeyOnlyIfNeeded(passive);
        }
        if let Some(parent) = crate::native::handle(parent).window() {
            unsafe {
                parent.addChildWindow_ordered(&popup, objc2_app_kit::NSWindowOrderingMode::Above);
            }
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn popup_input(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
    id: usize,
    input_mode: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::LRESULT,
        UI::{Shell::*, WindowsAndMessaging::*},
    };
    if message == WM_MOUSEACTIVATE && input_mode != 2 {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if message == WM_NCHITTEST {
        if input_mode == 1 {
            return LRESULT(HTTRANSPARENT as isize);
        }
        if input_mode == 2 {
            use windows::Win32::{Foundation::{POINT, RECT}, Graphics::Gdi::ScreenToClient, UI::HiDpi::GetDpiForWindow};
            let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            let mut client = RECT::default();
            if unsafe { ScreenToClient(hwnd, &mut at) }.as_bool()
                && unsafe { GetClientRect(hwnd, &mut client) }.is_ok()
            {
                let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
                if !super::chrome::query_card_contains(
                    size(px(client.right as f32 / scale), px(client.bottom as f32 / scale)),
                    point(px((at.x as f32 + 0.5) / scale), px((at.y as f32 + 0.5) / scale))) {
                    return LRESULT(HTTRANSPARENT as isize);
                }
            }
        }
    }
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(popup_input), id) };
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

pub(super) fn retire_popup(w: &Window) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::{Input::KeyboardAndMouse::EnableWindow, Shell::SetWindowSubclass};
        let hwnd = handle(w);
        let _ = SetWindowSubclass(hwnd, Some(popup_input), 0x4e50, 1);
        let _ = EnableWindow(hwnd, false);
    }
    #[cfg(target_os = "macos")]
    if let Some(popup) = crate::native::handle(w).window() {
        popup.setIgnoresMouseEvents(true);
    }
}

pub(super) fn place_popup(w: &mut Window, place: Placement, cx: &mut App) {
    let b = place.bounds;
    let coord = |value: Pixels| (value.as_f32() * place.scale).round() as i32;
    let rect = [
        coord(b.origin.x),
        coord(b.origin.y),
        coord(b.size.width),
        coord(b.size.height),
    ];
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::*,
        };
        let hwnd = handle(w);
        // A cross-monitor move can replace the initial frame offsets through WM_DPICHANGED.
        for _ in 0..2 {
            let mut window = RECT::default();
            let mut client = RECT::default();
            let mut origin = POINT::default();
            let _ = GetWindowRect(hwnd, &mut window);
            let _ = GetClientRect(hwnd, &mut client);
            let _ = ClientToScreen(hwnd, &mut origin);
            if rect == [origin.x, origin.y, client.right, client.bottom] {
                break;
            }
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rect[0] + window.left - origin.x,
                rect[1] + window.top - origin.y,
                rect[2] + window.right - window.left - client.right,
                rect[3] + window.bottom - window.top - client.bottom,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
        w.bounds_changed(cx);
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(w).window() {
        crate::native::set_bounds(&w, rect);
        let _ = cx;
    }
}

pub(super) fn move_popup_y(w: &Window, y: Pixels, scale: f32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::*,
        };
        let hwnd = handle(w);
        let mut frame = RECT::default();
        let mut origin = POINT::default();
        let target = (y.as_f32() * scale).round() as i32;
        if ClientToScreen(hwnd, &mut origin).as_bool()
            && target != origin.y
            && GetWindowRect(hwnd, &mut frame).is_ok()
        {
            let _ = SetWindowPos(hwnd, None, frame.left, frame.top + target - origin.y, 0, 0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(w).window() {
        use crate::native::desktop_top;
        use objc2_foundation::NSPoint;
        let frame = w.frame();
        let target = desktop_top() - (y.as_f32() * scale).round() as f64;
        if target != frame.origin.y + frame.size.height {
            w.setFrameTopLeftPoint(NSPoint::new(frame.origin.x, target));
        }
    }
}

pub(super) fn show_popup(w: &Window, activate: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let hwnd = handle(w);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if activate {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(w).window() {
        if activate {
            w.makeKeyAndOrderFront(None);
        } else {
            w.orderFront(None);
        }
    }
}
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
            DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmExtendFrameIntoClientArea,
            DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED, DWMWA_TRANSITIONS_FORCEDISABLED,
            DwmSetWindowAttribute,
        };
        use windows::Win32::UI::Controls::MARGINS;
        let disable_transitions = windows::core::BOOL(1);
        let transitions_disabled = DwmSetWindowAttribute(
            handle(window), DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable_transitions as *const _ as *const _,
            std::mem::size_of_val(&disable_transitions) as u32,
        ).is_ok();
        let margins = MARGINS::default();
        let frame_disabled = DwmExtendFrameIntoClientArea(handle(window), &margins).is_ok();
        let corner = DWMWCP_DONOTROUND;
        let policy = DWMNCRP_DISABLED;
        let rendering_disabled = DwmSetWindowAttribute(
            handle(window), DWMWA_NCRENDERING_POLICY,
            &policy as *const _ as *const _, std::mem::size_of_val(&policy) as u32,
        ).is_ok();
        let dark: i32 = if night { 1 } else { 0 };
        let no_border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            handle(window),
            DWMWA_BORDER_COLOR,
            (&no_border as *const u32).cast(),
            std::mem::size_of_val(&no_border) as u32,
        );
        let corners_disabled = DwmSetWindowAttribute(
            handle(window),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        ).is_ok();
        let _ = DwmSetWindowAttribute(
            handle(window),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of_val(&dark) as u32,
        );
        if transitions_disabled && frame_disabled && rendering_disabled && corners_disabled {
            shadow::install(handle(window));
        } else {
            shadow::disable(handle(window));
        }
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
pub(super) fn handle(window: &Window) -> windows::Win32::Foundation::HWND {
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
        if !shadow::paired_visibility(hwnd, true) {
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
        }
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
        if !shadow::paired_visibility(handle(window), false) {
            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                handle(window),
                windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
            );
        }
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
        if !shadow::paired_visibility(handle(window), true) {
            let _ = SetWindowPos(
                handle(window),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = crate::native::handle(window).window() {
        w.orderFront(None);
    }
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
