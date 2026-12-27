use super::shadow_raster::{Pixels, Shape, render};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        UI::{Accessibility::*, HiDpi::GetDpiForWindow, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const SUBCLASS: usize = 0x414d5348;
#[derive(Default)]
struct Cache {
    shape: Option<Shape>,
    thumbnail: bool,
    variants: [Option<Arc<Pixels>>; 2],
    rasterizations: u64,
}

impl Cache {
    fn get(
        &mut self,
        shape: Shape,
        selected: bool,
        thumbnail: bool,
    ) -> Result<Arc<Pixels>, String> {
        if self.shape != Some(shape) || self.thumbnail != thumbnail {
            self.variants = [None, None];
            self.shape = Some(shape);
            self.thumbnail = thumbnail;
        }
        let entry = &mut self.variants[usize::from(selected)];
        if entry.is_none() {
            *entry = Some(Arc::new(render(shape, selected, thumbnail)?));
            self.rasterizations += 1;
        }
        Ok(entry.as_ref().unwrap().clone())
    }
}

struct Shadow {
    owner: HWND,
    window: HWND,
    hook: HWINEVENTHOOK,
    selected: bool,
    thumbnail: bool,
    cloaked: bool,
    hidden: bool,
    cache: Cache,
    prepared: Option<(Arc<Pixels>, Upload)>,
    uploaded: Option<(Shape, bool, bool)>,
    uploads: u64,
    last_error: Option<String>,
}

impl Drop for Shadow {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_invalid() {
                let _ = UnhookWinEvent(self.hook);
            }
            if !self.window.is_invalid() {
                let _ = DestroyWindow(self.window);
            }
        }
    }
}

type Shared = Rc<RefCell<Shadow>>;

fn state(owner: HWND) -> Option<Shared> {
    let mut data = 0;
    if unsafe { GetWindowSubclass(owner, Some(owner_events), SUBCLASS, Some(&mut data)) }.as_bool()
        && data != 0
    {
        Some(unsafe { &*(data as *const Shared) }.clone())
    } else {
        None
    }
}

pub(super) fn install(owner: HWND) -> Result<(), String> {
    if state(owner).is_some() {
        return set_selected(owner, false, false);
    }
    let window = unsafe {
        // This is deliberately unowned: an owned popup is always above its owner.
        // Place it directly below the PIN in the same topmost band instead.
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("STATIC"),
            w!("Ameow PIN shadow"),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|error| format!("Create PIN shadow: {error}"))?;
    let mut shadow = Shadow {
        owner,
        window,
        hook: HWINEVENTHOOK::default(),
        selected: false,
        thumbnail: false,
        cloaked: false,
        hidden: !unsafe { IsWindowVisible(owner) }.as_bool(),
        cache: Cache::default(),
        prepared: None,
        uploaded: None,
        uploads: 0,
        last_error: None,
    };
    if !unsafe { SetWindowSubclass(window, Some(shadow_input), SUBCLASS, 0) }.as_bool() {
        return Err("Install PIN shadow input exclusion failed".into());
    }
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(owner, Some(&mut process)) };
    if process == 0 || thread == 0 {
        return Err("Read PIN shadow owner thread failed".into());
    }
    shadow.hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CLOAKED,
            EVENT_OBJECT_UNCLOAKED,
            None,
            Some(cloak_event),
            process,
            thread,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if shadow.hook.is_invalid() {
        return Err("Observe PIN composition visibility failed".into());
    }
    let data = Box::into_raw(Box::new(Rc::new(RefCell::new(shadow))));
    if !unsafe { SetWindowSubclass(owner, Some(owner_events), SUBCLASS, data as usize) }.as_bool() {
        drop(unsafe { Box::from_raw(data) });
        return Err("Observe PIN shadow geometry failed".into());
    }
    // promote is followed by the final client placement. Do not rasterize the
    // old full-desktop overlay rectangle before that placement arrives.
    Ok(())
}

unsafe extern "system" fn shadow_input(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(window, Some(shadow_input), id) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, wp, lp) }
}

// A toggle resizes the swap chain. Prepare the border while the old frame
// is still intact, leaving only the layered-window update inside WM_SIZE.
pub(in crate::capture_editor) fn prepare_thumbnail(
    owner: HWND,
    thumbnail: bool,
    target: Option<gpui::Size<u32>>,
) {
    if let Some(shared) = state(owner)
        && let Ok(mut shadow) = shared.try_borrow_mut()
    {
        shadow.thumbnail = thumbnail;
        shadow.prepared = None;
        if let Some(size) = target {
            let shape = Shape {
                width: size.width,
                height: size.height,
                dpi: unsafe { GetDpiForWindow(owner) },
            };
            let selected = shadow.selected;
            if let Ok(pixels) = shadow.cache.get(shape, selected, thumbnail)
                && let Ok(upload) = prepare_surface(&pixels)
            {
                shadow.prepared = Some((pixels, upload));
            }
        }
    }
}

pub(super) fn set_selected(owner: HWND, selected: bool, thumbnail: bool) -> Result<(), String> {
    let shared = state(owner).ok_or("PIN shadow is not installed")?;
    let mut shadow = shared
        .try_borrow_mut()
        .map_err(|_| "PIN shadow update is busy")?;
    shadow.prepared = None;
    shadow.selected = selected;
    shadow.thumbnail = thumbnail;
    let result = shadow.sync();
    if let Err(error) = &result {
        shadow.last_error = Some(error.clone());
        shadow.hide();
    }
    result
}

pub(super) fn set_cloaked(owner: HWND, cloaked: bool) {
    if let Some(shared) = state(owner)
        && let Ok(mut shadow) = shared.try_borrow_mut()
    {
        shadow.cloaked = cloaked;
        if cloaked {
            shadow.hide();
        }
    }
}

pub(super) fn refresh(owner: HWND) {
    if let Some(shared) = state(owner)
        && let Ok(mut shadow) = shared.try_borrow_mut()
    {
        if let Err(error) = shadow.sync() {
            shadow.last_error = Some(error);
            shadow.hide();
        }
    }
}

unsafe extern "system" fn cloak_event(
    hook: HWINEVENTHOOK,
    _: u32,
    owner: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let Some(shared) = state(owner) else {
        return;
    };
    let matches = shared.try_borrow().is_ok_and(|shadow| shadow.hook == hook);
    if matches {
        refresh(owner);
    }
}

unsafe extern "system" fn owner_events(
    owner: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(owner, Some(owner_events), id) };
        drop(unsafe { Box::from_raw(data as *mut Shared) });
        return unsafe { DefSubclassProc(owner, message, wp, lp) };
    }
    if message == WM_SHOWWINDOW {
        if let Some(shared) = state(owner)
            && let Ok(mut shadow) = shared.try_borrow_mut()
        {
            shadow.hidden = wp.0 == 0;
            if shadow.hidden {
                shadow.hide();
            }
        }
    } else if message == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize {
        if let Some(shared) = state(owner)
            && let Ok(shadow) = shared.try_borrow()
        {
            shadow.hide();
        }
    }
    let result = unsafe { DefSubclassProc(owner, message, wp, lp) };
    if matches!(
        message,
        WM_WINDOWPOSCHANGED | WM_SHOWWINDOW | WM_SIZE | WM_DPICHANGED | WM_DWMCOMPOSITIONCHANGED
    ) {
        refresh(owner);
    }
    result
}

impl Shadow {
    fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    fn geometry(&self) -> Result<(Shape, RECT), String> {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(self.owner, &mut rect) }
            .map_err(|error| format!("Read PIN shadow geometry: {error}"))?;
        Ok((
            Shape {
                width: (rect.right - rect.left).max(1) as u32,
                height: (rect.bottom - rect.top).max(1) as u32,
                dpi: unsafe { GetDpiForWindow(self.owner) },
            },
            rect,
        ))
    }

    fn visible(&self) -> bool {
        if self.cloaked
            || self.hidden
            || !unsafe { IsWindowVisible(self.owner) }.as_bool()
            || unsafe { IsIconic(self.owner) }.as_bool()
        {
            return false;
        }
        let mut cloaked = 0u32;
        unsafe {
            DwmGetWindowAttribute(
                self.owner,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                std::mem::size_of_val(&cloaked) as u32,
            )
        }
        .is_ok()
            && cloaked == 0
    }

    fn sync(&mut self) -> Result<(), String> {
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if crate::capture_editor::fixture::pin_transition::tracing(self.owner)
            && !unsafe { IsWindowVisible(self.owner) }.as_bool()
        {
            return self.position(SWP_HIDEWINDOW);
        }
        if !self.visible() {
            self.hide();
            return Ok(());
        }
        self.position(SWP_SHOWWINDOW)
    }

    fn position(&mut self, visibility: SET_WINDOW_POS_FLAGS) -> Result<(), String> {
        let (shape, rect) = self.geometry()?;
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        crate::capture_editor::fixture::pin_transition::mark("raster-start");
        let pixels = self.cache.get(shape, self.selected, self.thumbnail)?;
        let point = POINT {
            x: rect.left - pixels.padding as i32,
            y: rect.top - pixels.padding as i32,
        };
        if self.uploaded != Some((shape, self.selected, self.thumbnail)) {
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            crate::capture_editor::fixture::pin_transition::mark("upload-start");
            let target = match self.prepared.take() {
                Some((prepared, surface)) if Arc::ptr_eq(&prepared, &pixels) => surface,
                _ => prepare_surface(&pixels)?,
            };
            upload(self.window, &pixels, point, target)?;
            self.uploaded = Some((shape, self.selected, self.thumbnail));
            self.uploads += 1;
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            crate::capture_editor::fixture::pin_transition::mark(if self.thumbnail {
                "frame-small"
            } else {
                "frame-full"
            });
        }
        unsafe {
            SetWindowPos(
                self.window,
                Some(self.owner),
                point.x,
                point.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | visibility,
            )
        }
        .map_err(|error| format!("Position PIN shadow: {error}"))?;
        self.last_error = None;
        Ok(())
    }
}

struct Upload {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

impl Drop for Upload {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() && self.old.0 as isize != -1 {
                SelectObject(self.dc, self.old);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
            }
        }
    }
}

fn prepare_surface(pixels: &Pixels) -> Result<Upload, String> {
    let mut target = Upload {
        dc: unsafe { CreateCompatibleDC(None) },
        bitmap: HBITMAP::default(),
        old: HGDIOBJ::default(),
    };
    if target.dc.is_invalid() {
        return Err("Create PIN shadow pixel surface failed".into());
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: pixels.width as i32,
            biHeight: -(pixels.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    target.bitmap =
        unsafe { CreateDIBSection(Some(target.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .map_err(|error| format!("Allocate PIN shadow pixels: {error}"))?;
    if bits.is_null() {
        return Err("PIN shadow pixel allocation failed".into());
    }
    target.old = unsafe { SelectObject(target.dc, HGDIOBJ(target.bitmap.0)) };
    if target.old.is_invalid() || target.old.0 as isize == -1 {
        return Err("Select PIN shadow pixels failed".into());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.bgra.as_ptr(), bits.cast(), pixels.bgra.len());
    }
    Ok(target)
}

fn upload(window: HWND, pixels: &Pixels, point: POINT, target: Upload) -> Result<(), String> {
    let size = SIZE {
        cx: pixels.width as i32,
        cy: pixels.height as i32,
    };
    let origin = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        UpdateLayeredWindow(
            window,
            None,
            Some(&point),
            Some(&size),
            Some(target.dc),
            Some(&origin),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
    .map_err(|error| format!("Upload PIN shadow: {error}"))
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn evidence(
    owner: HWND,
    screenshot: &image::RgbaImage,
) -> Result<image::RgbaImage, String> {
    evidence_on(owner, screenshot, [244, 245, 247, 255])
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn evidence_dark(
    owner: HWND,
    screenshot: &image::RgbaImage,
) -> Result<image::RgbaImage, String> {
    evidence_on(owner, screenshot, [35, 36, 39, 255])
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
fn evidence_on(
    owner: HWND,
    screenshot: &image::RgbaImage,
    background: [u8; 4],
) -> Result<image::RgbaImage, String> {
    let shared = state(owner).ok_or("PIN shadow is not installed")?;
    let mut shadow = shared
        .try_borrow_mut()
        .map_err(|_| "PIN shadow update is busy")?;
    let (shape, _) = shadow.geometry()?;
    if screenshot.dimensions() != (shape.width, shape.height) {
        return Err(
            "PIN evidence must contain the current native client pixels at 1:1 scale".into(),
        );
    }
    if unsafe { IsWindowVisible(owner) }.as_bool()
        || unsafe { IsWindowVisible(shadow.window) }.as_bool()
    {
        return Err("Shadow capture requires hidden windows".into());
    }
    // Exercise the same GDI upload and window placement without ever showing it.
    shadow.position(SWP_HIDEWINDOW)?;
    let selected = shadow.selected;
    let thumbnail = shadow.thumbnail;
    let pixels = shadow.cache.get(shape, selected, thumbnail)?;
    Ok(composite(&pixels, screenshot, background))
}

#[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
fn composite(
    pixels: &Pixels,
    screenshot: &image::RgbaImage,
    background: [u8; 4],
) -> image::RgbaImage {
    let mut result =
        image::RgbaImage::from_pixel(pixels.width, pixels.height, image::Rgba(background));
    for (destination, source) in result.pixels_mut().zip(pixels.bgra.chunks_exact(4)) {
        let alpha = u32::from(source[3]);
        for (channel, source) in [source[2], source[1], source[0]].into_iter().enumerate() {
            destination[channel] = (u32::from(source)
                + (u32::from(destination[channel]) * (255 - alpha) + 127) / 255)
                .min(255) as u8;
        }
    }
    image::imageops::overlay(
        &mut result,
        screenshot,
        i64::from(pixels.padding),
        i64::from(pixels.padding),
    );
    result
}

#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(super) fn receipt(owner: HWND) -> Result<serde_json::Value, String> {
    let shared = state(owner).ok_or("PIN shadow is not installed")?;
    let shadow = shared
        .try_borrow()
        .map_err(|_| "PIN shadow update is busy")?;
    let (shape, rect) = shadow.geometry()?;
    let mut client = RECT::default();
    unsafe { GetClientRect(owner, &mut client) }.map_err(|error| error.to_string())?;
    let mut shadow_rect = RECT::default();
    unsafe { GetWindowRect(shadow.window, &mut shadow_rect) }.map_err(|error| error.to_string())?;
    Ok(serde_json::json!({
        "platform": "windows",
        "selected": shadow.selected,
        "thumbnail": shadow.thumbnail,
        "thumbnailFrameLogicalPx": if shadow.thumbnail {
            serde_json::json!({"blue": 2, "contrast": 1})
        } else { serde_json::Value::Null },
        "dpi": shape.dpi,
        "clientPixels": [client.right - client.left, client.bottom - client.top],
        "windowPixels": [rect.right - rect.left, rect.bottom - rect.top],
        "windowRect": [rect.left, rect.top, rect.right, rect.bottom],
        "shadowRect": [shadow_rect.left, shadow_rect.top, shadow_rect.right, shadow_rect.bottom],
        "shadowHwnd": shadow.window.0 as usize,
        "ownerCanShowShadow": shadow.visible(),
        "shadowVisible": unsafe { IsWindowVisible(shadow.window) }.as_bool(),
        "shadowExtendedStyle": unsafe { GetWindowLongPtrW(shadow.window, GWL_EXSTYLE) },
        "uploadedCurrentPixels": shadow.uploaded == Some((shape, shadow.selected, shadow.thumbnail)),
        "rasterizations": shadow.cache.rasterizations,
        "uploads": shadow.uploads,
        "lastError": shadow.last_error,
        "evidenceScope": "Production premultiplied shadow pixels composited behind a supplied 1:1 native client capture; does not prove desktop composition or input behavior"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_is_external_premultiplied_soft_and_never_white() {
        for dpi in [96, 120, 144, 192] {
            for selected in [false, true] {
                let shape = Shape {
                    width: 43,
                    height: 31,
                    dpi,
                };
                let pixels = render(shape, selected, false).unwrap();
                for y in 0..pixels.height {
                    for x in 0..pixels.width {
                        let offset = ((y * pixels.width + x) * 4) as usize;
                        let pixel = &pixels.bgra[offset..offset + 4];
                        if (pixels.padding..pixels.padding + shape.width).contains(&x)
                            && (pixels.padding..pixels.padding + shape.height).contains(&y)
                        {
                            assert_eq!(pixel, &[0; 4]);
                        }
                        assert!(pixel[..3].iter().all(|&channel| channel <= pixel[3]));
                        if pixel[3] > 3 {
                            assert!(pixel[..3].iter().all(|&channel| channel < pixel[3]));
                        }
                        assert!(pixel[3] < 90);
                    }
                }
                let alpha = |x, y| pixels.bgra[((y * pixels.width + x) * 4 + 3) as usize];
                let y = pixels.padding + shape.height / 2;
                assert!(alpha(pixels.padding - 1, y) > alpha(pixels.padding / 2, y));
                assert_eq!(alpha(0, y), 0);
            }
        }
    }

    #[test]
    fn one_pixel_pin_and_budget_limits_are_supported() {
        assert!(
            render(
                Shape {
                    width: 1,
                    height: 1,
                    dpi: 192
                },
                true,
                false
            )
            .is_ok()
        );
        assert!(
            render(
                Shape {
                    width: u32::MAX,
                    height: 1,
                    dpi: 96
                },
                false,
                false
            )
            .is_err()
        );
        assert!(
            render(
                Shape {
                    width: 100_000,
                    height: 100_000,
                    dpi: 96
                },
                false,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn cache_reuses_position_independent_pixels_and_both_selection_states() {
        let mut cache = Cache::default();
        let shape = Shape {
            width: 60,
            height: 40,
            dpi: 96,
        };
        let plain = cache.get(shape, false, false).unwrap();
        let selected = cache.get(shape, true, false).unwrap();
        assert_ne!(plain.bgra, selected.bgra);
        assert!(Arc::ptr_eq(
            &plain,
            &cache.get(shape, false, false).unwrap()
        ));
        assert!(Arc::ptr_eq(
            &selected,
            &cache.get(shape, true, false).unwrap()
        ));
        assert_eq!(cache.rasterizations, 2);
        assert!(!Arc::ptr_eq(
            &plain,
            &cache
                .get(Shape { dpi: 144, ..shape }, false, false)
                .unwrap()
        ));
    }

    #[test]
    fn evidence_uses_production_pixels_and_leaves_the_image_unchanged() {
        let shape = Shape {
            width: 12,
            height: 7,
            dpi: 96,
        };
        let source = image::RgbaImage::from_pixel(
            shape.width,
            shape.height,
            image::Rgba([25, 75, 140, 255]),
        );
        let pixels = render(shape, true, false).unwrap();
        let result = composite(&pixels, &source, [244, 245, 247, 255]);
        for y in 0..shape.height {
            for x in 0..shape.width {
                assert_eq!(
                    result.get_pixel(x + pixels.padding, y + pixels.padding),
                    source.get_pixel(x, y)
                );
            }
        }
        assert_eq!(result.get_pixel(0, 0).0, [244, 245, 247, 255]);
        assert_ne!(
            result.get_pixel(pixels.padding - 1, pixels.padding + 3).0,
            [244, 245, 247, 255]
        );
    }

    #[test]
    fn same_size_entry_switch_invalidates_cache() {
        let mut cache = Cache::default();
        let shape = Shape {
            width: 60,
            height: 60,
            dpi: 96,
        };
        let plain = cache.get(shape, false, false).unwrap();
        let thumbnail = cache.get(shape, false, true).unwrap();
        assert_ne!(plain.bgra, thumbnail.bgra);
        assert_eq!(cache.rasterizations, 2);
        assert!(Arc::ptr_eq(
            &thumbnail,
            &cache.get(shape, false, true).unwrap()
        ));
        let restored = cache.get(shape, false, false).unwrap();
        assert_eq!(plain.bgra, restored.bgra);
        assert_eq!(cache.rasterizations, 3);
    }

    #[test]
    fn thumbnail_evidence_has_the_same_blue_frame_on_light_and_dark_bases() {
        let shape = Shape {
            width: 60,
            height: 60,
            dpi: 96,
        };
        let source = image::RgbaImage::from_pixel(60, 60, image::Rgba([8, 35, 72, 255]));
        let pixels = render(shape, false, true).unwrap();
        let light = composite(&pixels, &source, [244, 245, 247, 255]);
        let dark = composite(&pixels, &source, [35, 36, 39, 255]);
        for y in 0..60 {
            for x in 0..60 {
                assert_eq!(
                    light.get_pixel(x + pixels.padding, y + pixels.padding),
                    source.get_pixel(x, y)
                );
                assert_eq!(
                    dark.get_pixel(x + pixels.padding, y + pixels.padding),
                    source.get_pixel(x, y)
                );
            }
        }
        for result in [&light, &dark] {
            assert_eq!(
                result.get_pixel(pixels.padding - 1, pixels.padding + 30).0,
                [2, 133, 255, 255]
            );
            assert_eq!(
                result.get_pixel(pixels.padding - 3, pixels.padding + 30).0,
                [244, 247, 252, 255]
            );
        }
        assert_ne!(light.get_pixel(0, 0), dark.get_pixel(0, 0));
    }

    #[test]
    fn hidden_owner_keeps_shadow_hidden_and_destroy_releases_its_window() {
        struct Owner(HWND);
        impl Drop for Owner {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let parent = Owner(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("PIN shadow lifecycle test"),
                WS_POPUP,
                -20000,
                -20000,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        });
        install(parent.0).unwrap();
        set_selected(parent.0, true, false).unwrap();
        let window = {
            let shared = state(parent.0).unwrap();
            let shadow = shared.borrow();
            assert!(
                shadow.cache.shape.is_none(),
                "hidden PIN rasterized its shadow"
            );
            shadow.window
        };
        let styles = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        let required = (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0;
        assert_eq!(styles & required, required);
        assert!(!unsafe { IsWindowVisible(parent.0) }.as_bool());
        assert!(!unsafe { IsWindowVisible(window) }.as_bool());
        let shared = state(parent.0).unwrap();
        let mut shadow = shared.borrow_mut();
        shadow.position(SWP_HIDEWINDOW).unwrap();
        for offset in 0..24 {
            unsafe {
                SetWindowPos(
                    parent.0,
                    None,
                    -20000 + offset,
                    -20000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )
                .unwrap();
            }
            shadow.position(SWP_HIDEWINDOW).unwrap();
        }
        assert_eq!(shadow.uploads, 1);
        assert_eq!(shadow.cache.rasterizations, 1);
        shadow.thumbnail = true;
        shadow.position(SWP_HIDEWINDOW).unwrap();
        assert_eq!(shadow.uploads, 2);
        shadow.thumbnail = false;
        shadow.position(SWP_HIDEWINDOW).unwrap();
        assert_eq!(shadow.uploads, 3);
        assert_eq!(shadow.cache.rasterizations, 3);
        assert!(!unsafe { IsWindowVisible(window) }.as_bool());
        let hit = unsafe { SendMessageW(window, WM_NCHITTEST, None, None) };
        assert_eq!(hit.0, HTTRANSPARENT as isize);
        drop(shadow);
        drop(shared);
        drop(parent);
        assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
    }
}
