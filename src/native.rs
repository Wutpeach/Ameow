//! Minimal Windows adapter: exact borderless popup bounds, cursor and work area.
//! GPUI 0.2.2's resize is asynchronous and position-preserving; this atomic call
//! keeps the surface anchor and size on one trajectory without a renderer bridge.
use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{BufWriter, Write},
    rc::Rc,
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromWindow,
            CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_OR, SetWindowRgn,
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetDpiForMonitor, MDT_EFFECTIVE_DPI}, Input::KeyboardAndMouse::GetAsyncKeyState,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Result},
};
#[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
use windows::Win32::Graphics::Gdi::{GetWindowRgn, GetRgnBox, PtInRegion};

/// Fit presentation to the drawable already applied by Windows and observed by GPUI.
/// The requested trajectory keeps advancing; native mutation stays outside Render.
pub fn presented_geometry(requested: crate::model::Geometry, viewport: [f32; 2]) -> crate::model::Geometry {
    let available = viewport[0].min(viewport[1]);
    if requested.native.round() <= available { return requested; }
    let compact = crate::model::Geometry::at(0.).native;
    let full = crate::model::Geometry::at(1.).native;
    crate::model::Geometry::at(((available - compact) / (full - compact)).clamp(0., 1.))
}

pub struct Native {
    pub hwnd: HWND,
    last: Option<[i32; 4]>,
    latest: Rc<Cell<Option<[i32; 4]>>>,
    research: Rc<RefCell<NativeResearch>>,
    probe: String,
    last_region: Vec<[i32; 4]>,
    latest_region: Rc<RefCell<Vec<[i32; 4]>>>,
}

#[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
thread_local! { static FIXTURE_POINTER: Cell<Option<[f32; 2]>> = const { Cell::new(None) }; }
#[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
pub(crate) fn fixture_pointer(value: Option<[f32; 2]>) { FIXTURE_POINTER.set(value); }

/// Opt-in CPU timing only. SetWindowPos includes synchronous GPUI resize callbacks;
/// these records are not measurements of GPU present or monitor scanout.
struct NativeResearch {
    clock: Instant,
    writer: Option<BufWriter<File>>,
    always_framechanged: bool,
    request_count: u64,
    apply_count: u64,
    skipped_count: u64,
    unchanged_count: u64,
    last_applied: Option<[i32; 4]>,
    applied_region: Vec<[i32; 4]>,
    region_apply_count: u64,
}
impl NativeResearch {
    fn new(metrics_path: Option<String>) -> Self {
        Self {
            clock: Instant::now(),
            writer: metrics_path.map(|path| BufWriter::with_capacity(256 * 1024, File::create(path).expect("native metrics file"))),
            always_framechanged: true,
            request_count: 0, apply_count: 0, skipped_count: 0, unchanged_count: 0,
            last_applied: None,
            applied_region: Vec::new(), region_apply_count: 0,
        }
    }
    fn window_event(&mut self, event: &str, hwnd: HWND, result: Option<bool>) {
        if self.writer.is_none() { return; }
        let exstyle = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect).expect("startup bounds"); }
        self.emit(&serde_json::json!({
            "type":"native_startup", "version":"r12-first-show", "event":event,
            "timestamp_us":self.clock.elapsed().as_micros(),
            "unix_us":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros(),
            "hwnd":hwnd.0 as usize, "exstyle":exstyle,
            "style":unsafe {GetWindowLongPtrW(hwnd,GWL_STYLE)},
            "owner":unsafe {GetWindow(hwnd,GW_OWNER).map(|h|h.0 as usize).unwrap_or(0)},
            "insert_after_topmost":HWND_TOPMOST.0 as isize,
            "topmost":exstyle & WS_EX_TOPMOST.0 as isize != 0,
            "visible":unsafe { IsWindowVisible(hwnd).as_bool() },
            "bounds":[rect.left, rect.top, rect.right, rect.bottom],
            "cursor":Native::cursor(), "scale":unsafe { GetDpiForWindow(hwnd) } as f32 / 96.,
            "pointer_ready":self.last_applied.is_some(),
            "foreground":unsafe { GetForegroundWindow().0 as usize }, "result":result
        }).to_string());
        if let Some(writer) = &mut self.writer { writer.flush().expect("startup metrics flush"); }
    }
    fn emit(&mut self, event: &str) {
        if let Some(writer) = &mut self.writer {
            writeln!(writer, "{event}").expect("native research record");
            if (self.apply_count + self.skipped_count).is_multiple_of(64) {
                writer.flush().expect("native metrics flush");
            }
        }
    }
}
impl Drop for NativeResearch {
    fn drop(&mut self) {
        let summary = format!(
            r#"{{"type":"native_summary","requested":{},"applied":{},"skipped":{},"unchanged":{},"framechanged_always":{}}}"#,
            self.request_count,
            self.apply_count,
            self.skipped_count,
            self.unchanged_count,
            self.always_framechanged
        );
        self.emit(&summary);
        if let Some(writer) = &mut self.writer {
            let _ = writer.flush();
        }
    }
}

fn is_topmost(hwnd: HWND) -> bool {
    // SAFETY: callers supply the owned live HWND on its foreground thread.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 }
}

fn pointer_inside(first_apply_complete: bool, p: [f32; 2], r: [i32; 4]) -> bool {
    first_apply_complete && p[0] >= r[0] as f32 && p[0] < r[2] as f32 && p[1] >= r[1] as f32 && p[1] < r[3] as f32
}

fn device_region(rects: &[[f32; 4]], scale: f32) -> Vec<[i32; 4]> {
    rects.iter().map(|r| [(r[0] * scale).floor() as i32, (r[1] * scale).floor() as i32,
        (r[2] * scale).ceil() as i32, (r[3] * scale).ceil() as i32]).collect()
}
struct OwnedRegion(HRGN);
impl Drop for OwnedRegion { fn drop(&mut self) { unsafe { let _ = DeleteObject(self.0.into()); } } }
fn create_input_region(rects: &[[i32; 4]]) -> Result<OwnedRegion> {
    let result = OwnedRegion(unsafe { CreateRectRgn(0, 0, 0, 0) });
    if result.0.is_invalid() { return Err(Error::from_win32()); }
    for &[left, top, right, bottom] in rects {
        let part = OwnedRegion(unsafe { CreateRectRgn(left, top, right, bottom) });
        if part.0.is_invalid() { return Err(Error::from_win32()); }
        if unsafe { CombineRgn(Some(result.0), Some(result.0), Some(part.0), RGN_OR) }.0 == 0 { return Err(Error::from_win32()); }
    }
    Ok(result)
}
fn apply_input_region(hwnd: HWND, rects: &[[i32; 4]]) -> Result<()> {
    let region = create_input_region(rects)?;
    if unsafe { SetWindowRgn(hwnd, Some(region.0), false) } == 0 { return Err(Error::from_win32()); }
    // SetWindowRgn transfers ownership to the OS; it does not copy the HRGN.
    std::mem::forget(region);
    Ok(())
}

/// Runs only after Render releases Window: geometry messages synchronously call GPUI.
/// Initial membership is verified while hidden, then shown without changing Z-order.
/// GPUI 0.2.2's deferred placement is intentionally not consumed through activate(),
/// which synthesizes Alt input and forces foreground; explicit tray restore uses
/// native ShowWindow/SetForegroundWindow and its WM_ACTIVATE updates GPUI normally.
fn apply_window_bounds(
    hwnd: HWND,
    rect: [i32; 4],
    first_show: bool,
    framechanged: bool,
    research: &RefCell<NativeResearch>,
) -> Result<()> {
    let needs_topmost = !is_topmost(hwnd);
    let flags = SWP_NOACTIVATE
        | if framechanged { SWP_FRAMECHANGED } else { SET_WINDOW_POS_FLAGS(0) }
        | if first_show { SWP_NOOWNERZORDER } else { SET_WINDOW_POS_FLAGS(0) }
        | if needs_topmost { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOZORDER };
    // NOOWNERZORDER is material on initial promotion: a successful call alone did
    // not establish TOPMOST in the bounded R12 native/GPUI comparison without it.
    let result = unsafe { SetWindowPos(hwnd, if needs_topmost { Some(HWND_TOPMOST) } else { None }, rect[0], rect[1], rect[2], rect[3], flags) };
    if first_show { research.borrow_mut().window_event("initial_position_topmost_hidden", hwnd, Some(result.is_ok())); }
    result?;
    if first_show {
        if !is_topmost(hwnd) {
            return Err(Error::new(windows::Win32::Foundation::E_FAIL, "Initial native TOPMOST membership not established"));
        }
        // SetWindowPos avoids ShowWindow's first-call STARTUPINFO show override.
        let shown = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE) };
        research.borrow_mut().window_event("initial_show_complete", hwnd, Some(shown.is_ok()));
        shown?;
        if !is_topmost(hwnd) || !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return Err(Error::new(windows::Win32::Foundation::E_FAIL, "Initial native visibility/TOPMOST completion failed"));
        }
    }
    Ok(())
}

impl Native {
    pub fn attach(window: &Window, metrics_path: Option<String>) -> Self {
        let handle = HasWindowHandle::window_handle(window)
            .expect("GPUI HWND")
            .as_raw();
        let RawWindowHandle::Win32(handle) = handle else {
            panic!("Windows native prototype")
        };
        let hwnd = HWND(handle.hwnd.get() as *mut std::ffi::c_void);
        crate::brand_icons::set_window(hwnd);
        let mut research = NativeResearch::new(metrics_path);
        research.window_event("attach_created_hidden", hwnd, None);
        // TitlebarOptions.appears_transparent=false lets DefWindowProc handle the
        // WS_POPUP nonclient area; GPUI's transparent-titlebar insets are not used.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        }
        research.window_event("attach_styled_hidden", hwnd, None);
        Self {
            hwnd,
            last: None,
            latest: Rc::new(Cell::new(None)),
            research: Rc::new(RefCell::new(research)),
            probe: "normal".into(),
            last_region: Vec::new(), latest_region: Rc::default(),
        }
    }
    /// Diagnostic stimuli only, not product window behavior. Both controls follow
    /// the same size trajectory but constrain which native dimensions may change.
    pub fn set_probe(&mut self, probe: &str) {
        assert!(
            matches!(probe, "normal" | "origin-only" | "resize-only"),
            "unknown native probe"
        );
        self.probe = probe.into();
    }
    pub fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) as f32 / 96. }
    }
    pub fn scale_at(&self, point: [f32; 2]) -> f32 {
        let monitor = unsafe { MonitorFromPoint(POINT { x: point[0].round() as i32, y: point[1].round() as i32 }, MONITOR_DEFAULTTONEAREST) };
        let (mut x, mut y) = (96, 96);
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).expect("summon display DPI"); }
        x as f32 / 96.
    }
    /// Finish native placement outside the borrowed GPUI Window before restoring visibility.
    pub fn prepare_summon(&mut self, anchor: [f32; 2], scale: f32, geometry: crate::model::Geometry, cx: &App) -> gpui::Task<std::result::Result<(), String>> {
        let rect = [(anchor[0] - geometry.gutter * scale).round() as i32,
            (anchor[1] - geometry.gutter * scale).round() as i32,
            (geometry.native * scale).round() as i32, (geometry.native * scale).round() as i32];
        self.last = Some(rect);
        self.latest.set(Some(rect));
        let region = vec![[0, 0, rect[2], rect[3]]];
        self.last_region = region.clone();
        *self.latest_region.borrow_mut() = region.clone();
        let latest = self.latest.clone();
        let latest_region = self.latest_region.clone();
        let research = self.research.clone();
        let hwnd = self.hwnd;
        cx.foreground_executor().spawn(async move {
            if latest.get() != Some(rect) || *latest_region.borrow() != region { return Err("Summon placement superseded".into()); }
            apply_input_region(hwnd, &region).map_err(|error| error.to_string())?;
            { let mut r = research.borrow_mut(); r.applied_region = region; r.region_apply_count += 1; }
            apply_window_bounds(hwnd, rect, false, true, &research).map_err(|error| error.to_string())?;
            research.borrow_mut().last_applied = Some(rect);
            Ok(())
        })
    }
    pub fn visible(&self) -> bool {
        // The toolkit visibility cache can lag an externally hidden/restored popup.
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }
    pub fn apply_extended(&mut self, anchor: [f32; 2], surface: f32, gutter: f32, right: f32, input_rects: &[[f32; 4]], cx: &App) -> Result<()> {
        let scale = self.scale();
        let size = ((surface + gutter * 2.) * scale).round() as i32;
        let region = device_region(input_rects, scale);
        let mut rect = [
            (anchor[0] - gutter * scale).round() as i32,
            (anchor[1] - gutter * scale).round() as i32,
            size + (right * scale).round() as i32,
            size,
        ];
        if self.probe == "origin-only" {
            rect = [
                (500. * scale).round() as i32 + size - (80. * scale).round() as i32,
                (300. * scale).round() as i32,
                (228. * scale).round() as i32,
                (228. * scale).round() as i32,
            ];
        }
        if self.probe == "resize-only" {
            rect[0] = (500. * scale).round() as i32;
            rect[1] = (300. * scale).round() as i32;
        }
        // Geometry can remain unchanged after the window loses its floating band.
        // Check membership on the existing apply path so dedup does not hide that.
        let topmost = unsafe {
            GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
        };
        if self.last != Some(rect) || self.last_region != region || !topmost {
            // GPUI on_resize updates Window. Calling SetWindowPos during Render
            // reenters a borrowed Window and leaves its cached viewport stale.
            // Run atomically on the foreground executor after that borrow ends.
            self.latest.set(Some(rect));
            *self.latest_region.borrow_mut() = region.clone();
            let latest = self.latest.clone();
            let latest_region = self.latest_region.clone();
            let hwnd = self.hwnd;
            let research = self.research.clone();
            let (id, queued_us) = {
                let mut r = research.borrow_mut();
                r.request_count += 1;
                (r.request_count, r.clock.elapsed().as_micros())
            };
            cx.foreground_executor()
                .spawn(async move {
                    if latest.get() != Some(rect) || *latest_region.borrow() != region {
                        let mut r=research.borrow_mut();r.skipped_count+=1;
                        let now=r.clock.elapsed().as_micros();
                        r.emit(&format!(r#"{{"type":"native_skip","id":{id},"queued_us":{queued_us},"timestamp_us":{now},"requested":{rect:?}}}"#));
                        return;
                    }
                    let (start_us,framechanged,previous)={let r=research.borrow();(r.clock.elapsed().as_micros(),r.always_framechanged||r.apply_count==0,r.last_applied)};
                    // Read again when the coalesced operation actually executes.
                    // Restore a lost floating band, but never re-raise a window
                    // already in that band above the shell's drag image.
                    let needs_topmost=unsafe {GetWindowLongPtrW(hwnd,GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize == 0};
                    if needs_topmost || previous.is_none() { research.borrow_mut().window_event("apply_before", hwnd, None); }
                    if research.borrow().applied_region != region {
                        apply_input_region(hwnd, &region).expect("native input region");
                        let mut r = research.borrow_mut(); r.applied_region = region.clone(); r.region_apply_count += 1;
                    }
                    let result = if previous != Some(rect) || needs_topmost {
                        apply_window_bounds(hwnd, rect, previous.is_none(), framechanged, &research)
                    } else { Ok(()) };
                    if needs_topmost || previous.is_none() { research.borrow_mut().window_event("apply_after", hwnd, Some(result.is_ok())); }
                    result.expect("atomic native bounds");
                    let end_us=research.borrow().clock.elapsed().as_micros();
                    let mut actual=RECT::default();
                    unsafe { GetWindowRect(hwnd,&mut actual).expect("research actual bounds"); }
                    let applied=[actual.left,actual.top,actual.right-actual.left,actual.bottom-actual.top];
                    let mut r=research.borrow_mut();r.apply_count+=1;r.last_applied=Some(rect);
                    let resize=previous.is_none_or(|p|p[2]!=rect[2]||p[3]!=rect[3]);
                    let move_only=previous.is_some_and(|p|(p[0]!=rect[0]||p[1]!=rect[1])&&!resize);
                    r.emit(&format!(r#"{{"type":"native_apply","id":{id},"queued_us":{queued_us},"start_us":{start_us},"end_us":{end_us},"queue_ms":{},"call_ms":{},"requested":{rect:?},"applied":{applied:?},"framechanged":{framechanged},"resize":{resize},"move_only":{move_only}}}"#,(start_us-queued_us) as f64/1000.,(end_us-start_us) as f64/1000.));
                })
                .detach();
            self.last = Some(rect);
            self.last_region = device_region(input_rects, scale);
        } else {
            self.research.borrow_mut().unchanged_count += 1;
        }
        Ok(())
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub fn input_region_snapshot(&self) -> serde_json::Value {
        let Ok(region) = create_input_region(&[]) else { return serde_json::json!({"error":"create-region"}); };
        let kind = unsafe { GetWindowRgn(self.hwnd, region.0) }.0;
        let mut bounds = RECT::default();
        unsafe { let _ = GetRgnBox(region.0, &mut bounds); }
        let research = self.research.borrow();
        let scale = self.scale();
        let mut points: Vec<_> = research.applied_region.iter().map(|r| [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2]).collect();
        points.push([(304. * scale).round() as i32, (184. * scale).round() as i32]);
        let actual = self.bounds();
        let own_thread = unsafe { GetWindowThreadProcessId(self.hwnd, None) };
        serde_json::json!({"platform":"windows", "mode":"SetWindowRgn", "os_region_kind":kind,
            "os_bounds_ltrb":[bounds.left,bounds.top,bounds.right,bounds.bottom],
            "applied_rects_device_ltrb":research.applied_region, "apply_count":research.region_apply_count,
            "os_membership":points.into_iter().map(|p| {
                let hit = unsafe { WindowFromPoint(POINT { x:actual[0] + p[0], y:actual[1] + p[1] }) };
                serde_json::json!({"point":p, "inside":kind != 0 && unsafe {PtInRegion(region.0,p[0],p[1]).as_bool()},
                    "within_window_rect":p[0] >= 0 && p[1] >= 0 && p[0] < actual[2]-actual[0] && p[1] < actual[3]-actual[1],
                    "window_from_point_is_self":hit == self.hwnd, "window_from_point_hwnd":hit.0 as usize,
                    "window_from_point_thread":unsafe {GetWindowThreadProcessId(hit,None)}, "own_thread":own_thread})
            }).collect::<Vec<_>>()})
    }
    pub fn bounds(&self) -> [i32; 4] {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(self.hwnd, &mut r).expect("native bounds");
        }
        [r.left, r.top, r.right, r.bottom]
    }
    pub fn work_area(&self) -> [f32; 4] {
        Self::monitor_area(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) })
    }
    pub fn work_area_at(&self, point: [f32; 2]) -> [f32; 4] {
        Self::monitor_area(unsafe {
            MonitorFromPoint(
                POINT {
                    x: point[0].round() as i32,
                    y: point[1].round() as i32,
                },
                MONITOR_DEFAULTTONEAREST,
            )
        })
    }
    fn monitor_area(monitor: HMONITOR) -> [f32; 4] {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            GetMonitorInfoW(monitor, &mut info)
                .ok()
                .expect("monitor work area");
        }
        let r = info.rcWork;
        [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32]
    }
    pub fn cursor() -> [f32; 2] {
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        if let Some(pointer) = FIXTURE_POINTER.get() { return pointer; }
        let mut p = POINT::default();
        unsafe {
            GetCursorPos(&mut p).expect("cursor");
        }
        [p.x as f32, p.y as f32]
    }
    pub fn inside(&self) -> bool {
        // show:false leaves GPUI's CW_USEDEFAULT HWND in temporary bounds. They
        // cannot author a pointer/Full intent until our first atomic apply/show ends.
        pointer_inside(self.pointer_ready(), Self::cursor(), self.bounds())
    }
    fn pointer_ready(&self) -> bool { self.research.borrow().last_applied.is_some() }
    pub fn left_down() -> bool {
        unsafe { GetAsyncKeyState(1) < 0 }
    }
    pub fn reduced_motion() -> bool {
        let mut enabled = windows::core::BOOL(1);
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut windows::core::BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .expect("animation preference");
        }
        !enabled.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;
    #[test]
    fn growing_surface_fits_applied_viewport_and_shrinking_keeps_its_curve() {
        for (fullness, applied) in [(0.7887446,168.), (0.9,197.), (1.,219.)] {
            let requested = crate::model::Geometry::at(fullness);
            let g = presented_geometry(requested, [applied + 122.,applied]);
            assert!(g.native <= applied + 0.5);
            assert!(g.gutter + g.surface < applied);
            assert!(g.surface < requested.surface);
        }
        let mut shrinking = crate::model::Geometry::at(0.3);
        shrinking.surface += 0.8;
        let g = presented_geometry(shrinking, [350.,228.]);
        assert_eq!((g.native,g.surface,g.radius), (shrinking.native,shrinking.surface,shrinking.radius));
    }
    #[test]
    fn native_region_excludes_added_blank_and_preserves_tools_names_bridge_and_compact_at_dpi() {
        let geometry = crate::model::Geometry::at(1.);
        for scale in [1., 1.25, 1.5, 2.] {
            for name in [None, Some(0), Some(3)] {
                let mut toolbar = crate::full_toolbar::ToolbarPresentation::default();
                toolbar.show(true, 0, true);
                toolbar.label = name;
                let rects = crate::full_surface::native_input_rects(geometry, &toolbar, 200, [0., 0.]);
                let region = create_input_region(&device_region(&rects, scale)).unwrap();
                let inside = |x: f32, y: f32| unsafe { PtInRegion(region.0, ((x + geometry.gutter) * scale).floor() as i32, ((y + geometry.gutter) * scale).floor() as i32).as_bool() };
                assert!(!inside(290., 170.), "added blank must not be an OS region at scale {scale}");
                for [x, y] in [[100.,100.], [206.,40.], [229.,28.], [229.,130.]] { assert!(inside(x,y)); }
                assert_eq!(inside(290.,25.), name == Some(0));
                assert_eq!(inside(290.,130.), name == Some(3));
            }
            let compact = crate::model::Geometry::at(0.);
            let region = create_input_region(&device_region(&crate::full_surface::native_input_rects(compact, &crate::full_toolbar::ToolbarPresentation::default(), 200, [0., 0.]), scale)).unwrap();
            assert!(unsafe {PtInRegion(region.0, (40. * scale) as i32, (40. * scale) as i32).as_bool()});
            assert!(!unsafe {PtInRegion(region.0, (81. * scale) as i32, (40. * scale) as i32).as_bool()});
        }
    }

    #[test]
    fn startup_pointer_waits_for_completed_apply_not_a_queued_rect() {
        let rect = [504, 304, 80, 80];
        let native = Native {
            hwnd: HWND::default(), last: Some(rect), latest: Rc::new(Cell::new(Some(rect))),
            last_region: Vec::new(), latest_region: Rc::default(),
            research: Rc::new(RefCell::new(NativeResearch::new(None))), probe: "normal".into(),
        };
        assert!(!native.pointer_ready(), "queued native bounds do not authorize pointer input");
        // Production assigns this only after apply_window_bounds (including show) returns.
        native.research.borrow_mut().last_applied = Some(rect);
        assert!(native.pointer_ready());
    }

    #[test]
    fn startup_bootstrap_rect_cannot_trigger_a_full_reversal() {
        let mut model = crate::model::Model::new(0, false);
        // Existing Windows trace: CW_USEDEFAULT hidden bounds contained a distant
        // cursor at 3ms; the first native apply corrected them at 27ms.
        let cursor = [200., 100.];
        let compact = [504, 304, 584, 384];
        for (now, ready, rect) in [(3, false, [26, 26, 1946, 1055]), (27, true, compact), (43, true, compact), (59, true, compact)] {
            model.pointer(pointer_inside(ready, cursor, rect), now);
            model.tick(now);
            assert!(!model.target_full && !model.pointer, "unapplied hidden bounds must not create a Full intent");
            assert_eq!((model.fullness, model.velocity, model.geometry().native), (0., 0., 80.), "the initial Compact must stay at rest");
        }
        // A deferred root hover captured true over the bootstrap bounds. The
        // Windows callback now re-reads this current native hit, just like advance.
        assert!(pointer_inside(true, cursor, [26, 26, 1946, 1055]));
        model.pointer(pointer_inside(true, cursor, compact), 60);
        assert!(!model.target_full);
        // After first apply, a real pointer over the small window still expands it.
        model.pointer(pointer_inside(true, [544., 344.], compact), 61);
        model.tick(77);
        assert!(model.target_full && model.fullness > 0.);
    }

    struct OwnedWindow(HWND);
    impl OwnedWindow {
        fn hidden() -> Self {
            // Real task-owned offscreen popup; no GPUI, user windows or input.
            Self(unsafe {
                CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), w!("Ameow native lifecycle regression"), WS_POPUP, -10000, -10000, 80, 80, None, None, None, None).expect("test popup")
            })
        }
    }
    impl Drop for OwnedWindow {
        fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.0); } }
    }

    fn is_above(upper: HWND, lower: HWND) -> bool {
        let mut current = lower;
        for _ in 0..2048 {
            let Ok(previous) = (unsafe { GetWindow(current, GW_HWNDPREV) }) else { return false; };
            if previous == upper { return true; }
            current = previous;
        }
        false
    }

    #[test]
    fn initial_show_is_topmost_without_focus_and_runtime_preserves_overlay_order() {
        let foreground = unsafe { GetForegroundWindow() };
        let popup = OwnedWindow::hidden();
        let research = RefCell::new(NativeResearch::new(None));
        assert!(!unsafe { IsWindowVisible(popup.0).as_bool() });
        assert!(!is_topmost(popup.0));
        apply_window_bounds(popup.0, [-10000, -10000, 80, 80], true, true, &research).expect("initial popup show");
        assert!(is_topmost(popup.0));
        assert!(unsafe { IsWindowVisible(popup.0).as_bool() });
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);

        let overlay = OwnedWindow::hidden();
        apply_window_bounds(overlay.0, [-10000, -10000, 20, 20], true, true, &research).expect("test overlay show");
        assert!(is_above(overlay.0, popup.0));
        apply_window_bounds(popup.0, [-9998, -9998, 228, 228], false, true, &research).expect("runtime resize");
        assert!(is_topmost(popup.0));
        assert!(is_above(overlay.0, popup.0), "runtime geometry must not raise above an existing topmost overlay");
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        let mut actual = RECT::default();
        unsafe { GetWindowRect(popup.0, &mut actual).unwrap(); }
        assert_eq!([actual.left, actual.top, actual.right - actual.left, actual.bottom - actual.top], [-9998, -9998, 228, 228]);
    }
}
