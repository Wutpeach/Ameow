use super::{
    CandidateSnapshot, CaptureCandidate, DesktopSnapshot, DisplayMapping, LogicalRect, PixelImage,
    PixelRect,
};
use block2::RcBlock;
use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSData, NSString};
use std::{
    ffi::{c_char, c_void},
    ptr,
    sync::mpsc,
    time::{Duration, Instant},
};

type Ref = *const c_void;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    origin: Point,
    size: Size,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> Rect;
    fn CGDisplayPixelsWide(display: u32) -> usize;
    fn CGDisplayPixelsHigh(display: u32) -> usize;
    fn CGDisplayMirrorsDisplay(display: u32) -> u32;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> Ref;
    fn CGRectMakeWithDictionaryRepresentation(dict: Ref, rect: *mut Rect) -> bool;
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    static kCGColorSpaceSRGB: Ref;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        stride: usize,
        space: Ref,
        info: u32,
    ) -> Ref;
    fn CGContextDrawImage(context: Ref, rect: Rect, image: Ref);
    fn CGContextRelease(context: Ref);
    fn CGColorSpaceRelease(space: Ref);
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
    fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFStringGetCString(text: Ref, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFNumberGetValue(number: Ref, ty: isize, value: *mut c_void) -> u8;
}
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyElementAtPosition(element: Ref, x: f32, y: f32, result: *mut Ref) -> i32;
    fn AXUIElementCopyAttributeValue(element: Ref, attr: Ref, result: *mut Ref) -> i32;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, timeout: f32) -> i32;
    fn AXValueGetValue(value: Ref, ty: i32, result: *mut c_void) -> bool;
}
#[link(name = "ScreenCaptureKit", kind = "framework")]
unsafe extern "C" {}

struct Owned(Ref);
impl Owned {
    fn new(value: Ref) -> Option<Self> {
        (!value.is_null()).then_some(Self(value))
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

fn string(value: &std::ffi::CStr) -> Owned {
    Owned(unsafe { CFStringCreateWithCString(ptr::null(), value.as_ptr(), 0x08000100) })
}
fn text(value: Ref) -> String {
    if value.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 2048];
    if unsafe {
        CFStringGetCString(
            value,
            buf.as_mut_ptr().cast(),
            buf.len() as isize,
            0x08000100,
        )
    } != 0
    {
        String::from_utf8_lossy(&buf[..buf.iter().position(|b| *b == 0).unwrap_or(buf.len())])
            .into_owned()
    } else {
        String::new()
    }
}
fn dict(dict: Ref, key: &std::ffi::CStr) -> Ref {
    let key = string(key);
    unsafe { CFDictionaryGetValue(dict, key.0) }
}
fn number(value: Ref) -> Option<i64> {
    let mut result = 0i64;
    (!value.is_null()
        && unsafe { CFNumberGetValue(value, 4, (&mut result as *mut i64).cast()) } != 0)
        .then_some(result)
}

/// These are independent TCC permissions. An unavailable AX tree must not block manual capture.
pub fn permissions() -> (bool, bool) {
    unsafe { (CGPreflightScreenCaptureAccess(), AXIsProcessTrusted()) }
}

/// Call only from an explicit permission action in the host. Capture itself never prompts.
pub fn request_screen_permission() -> bool {
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn displays() -> Result<Vec<DisplayMapping>, String> {
    let mut count = 0;
    if unsafe { CGGetActiveDisplayList(0, ptr::null_mut(), &mut count) } != 0 || count == 0 {
        return Err("E_CAPTURE_DISPLAY: no active display".into());
    }
    let mut ids = vec![0; count as usize];
    if unsafe { CGGetActiveDisplayList(count, ids.as_mut_ptr(), &mut count) } != 0 {
        return Err("E_CAPTURE_DISPLAY: display enumeration failed".into());
    }
    ids.truncate(count as usize);
    let mut mappings = Vec::new();
    for id in ids {
        if unsafe { CGDisplayMirrorsDisplay(id) } != 0 {
            continue;
        }
        let bounds = unsafe { CGDisplayBounds(id) };
        let width = u32::try_from(unsafe { CGDisplayPixelsWide(id) })
            .map_err(|_| "E_CAPTURE_DISPLAY: width overflow")?;
        let height = u32::try_from(unsafe { CGDisplayPixelsHigh(id) })
            .map_err(|_| "E_CAPTURE_DISPLAY: height overflow")?;
        if bounds.size.width <= 0. || bounds.size.height <= 0. || width == 0 || height == 0 {
            return Err("E_CAPTURE_DISPLAY: invalid native display geometry".into());
        }
        mappings.push(DisplayMapping {
            id: u64::from(id),
            physical: PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            logical: LogicalRect {
                x: bounds.origin.x,
                y: bounds.origin.y,
                width: bounds.size.width,
                height: bounds.size.height,
            },
            scale_x: f64::from(width) / bounds.size.width,
            scale_y: f64::from(height) / bounds.size.height,
        });
    }
    let scale_x = mappings.iter().map(|m| m.scale_x).fold(1f64, f64::max);
    let scale_y = mappings.iter().map(|m| m.scale_y).fold(1f64, f64::max);
    for m in &mut mappings {
        m.physical.x = (m.logical.x * scale_x).floor() as i32;
        m.physical.y = (m.logical.y * scale_y).floor() as i32;
        m.physical.checked_end()?;
    }
    Ok(mappings)
}

fn objc_error(error: *mut AnyObject, action: &str) -> String {
    if error.is_null() {
        return format!("E_CAPTURE_NATIVE: {action}");
    }
    let description: Retained<NSString> = unsafe { msg_send![error, localizedDescription] };
    format!("E_CAPTURE_NATIVE: {action}: {description}")
}

fn image_pixels(image: Ref) -> Result<PixelImage, String> {
    if image.is_null() {
        return Err("E_CAPTURE_NATIVE: screenshot returned no image".into());
    }
    let width = u32::try_from(unsafe { CGImageGetWidth(image) })
        .map_err(|_| "E_CAPTURE_IMAGE: width overflow")?;
    let height = u32::try_from(unsafe { CGImageGetHeight(image) })
        .map_err(|_| "E_CAPTURE_IMAGE: height overflow")?;
    let mut rgba = vec![0; PixelImage::byte_len(width, height)?];
    let space = unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) };
    if space.is_null() {
        return Err("E_CAPTURE_COLOR: sRGB color space unavailable".into());
    }
    let context = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            width as usize,
            height as usize,
            8,
            width as usize * 4,
            space,
            1 | (4 << 12),
        )
    };
    unsafe { CGColorSpaceRelease(space) };
    if context.is_null() {
        return Err("E_CAPTURE_IMAGE: could not allocate RGBA context".into());
    }
    unsafe {
        CGContextDrawImage(
            context,
            Rect {
                origin: Point::default(),
                size: Size {
                    width: f64::from(width),
                    height: f64::from(height),
                },
            },
            image,
        );
        CGContextRelease(context);
    }
    // The bitmap context writes premultiplied RGBA. Public pixels use straight alpha.
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    PixelImage::new(width, height, rgba)
}

#[derive(Clone, Copy)]
enum Source {
    Display(u32),
    Window(u32),
}

fn screenshot(source: Source, width: u32, height: u32) -> Result<PixelImage, String> {
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        return Err("E_CAPTURE_SCREEN_PERMISSION: Screen Recording permission is required".into());
    }
    let Some(manager) = AnyClass::get(c"SCScreenshotManager") else {
        // SCScreenshotManager arrived in macOS 14. The OS utility preserves the macOS
        // 13 baseline without linking APIs removed from newer systems.
        return screenshot_legacy(source, width, height);
    };
    let shareable = AnyClass::get(c"SCShareableContent")
        .ok_or("E_CAPTURE_NATIVE: ScreenCaptureKit unavailable")?;
    let (tx, rx) = mpsc::sync_channel(1);
    let callback = RcBlock::new(move |content: *mut AnyObject, error: *mut AnyObject| {
        if content.is_null() || !error.is_null() {
            let _ = tx.send(Err(objc_error(error, "enumerating screen content")));
            return;
        }
        let result = (|| -> Result<(), String> {
            let objects: Retained<AnyObject> = unsafe {
                match source {
                    Source::Display(_) => msg_send![content, displays],
                    Source::Window(_) => msg_send![content, windows],
                }
            };
            let count: usize = unsafe { msg_send![&*objects, count] };
            let mut target = None;
            for index in 0..count {
                let object: Retained<AnyObject> =
                    unsafe { msg_send![&*objects, objectAtIndex: index] };
                let id: u32 = unsafe {
                    match source {
                        Source::Display(_) => msg_send![&*object, displayID],
                        Source::Window(_) => msg_send![&*object, windowID],
                    }
                };
                if id
                    == match source {
                        Source::Display(id) | Source::Window(id) => id,
                    }
                {
                    target = Some(object);
                    break;
                }
            }
            let target =
                target.ok_or("E_CAPTURE_SOURCE_LOST: selected display or window is unavailable")?;
            let filter_class = AnyClass::get(c"SCContentFilter")
                .ok_or("E_CAPTURE_NATIVE: content filter unavailable")?;
            let allocated: Allocated<AnyObject> = unsafe { msg_send![filter_class, alloc] };
            let filter: Retained<AnyObject> = match source {
                Source::Window(_) => unsafe {
                    msg_send![allocated, initWithDesktopIndependentWindow: &*target]
                },
                Source::Display(_) => {
                    let apps: Retained<AnyObject> = unsafe { msg_send![content, applications] };
                    let own_apps: Retained<AnyObject> =
                        unsafe { msg_send![AnyClass::get(c"NSMutableArray").unwrap(), array] };
                    let count: usize = unsafe { msg_send![&*apps, count] };
                    for index in 0..count {
                        let app: Retained<AnyObject> =
                            unsafe { msg_send![&*apps, objectAtIndex: index] };
                        let pid: i32 = unsafe { msg_send![&*app, processID] };
                        if pid == std::process::id() as i32 {
                            let _: () = unsafe { msg_send![&*own_apps, addObject: &*app] };
                        }
                    }
                    let included: Retained<AnyObject> =
                        unsafe { msg_send![AnyClass::get(c"NSMutableArray").unwrap(), array] };
                    let notes = visible_notes_window_ids()?;
                    let windows: Retained<AnyObject> = unsafe { msg_send![content, windows] };
                    let count: usize = unsafe { msg_send![&*windows, count] };
                    for index in 0..count {
                        let window: Retained<AnyObject> =
                            unsafe { msg_send![&*windows, objectAtIndex: index] };
                        let id: u32 = unsafe { msg_send![&*window, windowID] };
                        if notes.contains(&u64::from(id)) {
                            let _: () = unsafe { msg_send![&*included, addObject: &*window] };
                        }
                    }
                    unsafe {
                        msg_send![allocated, initWithDisplay: &*target, excludingApplications: &*own_apps, exceptingWindows: &*included]
                    }
                }
            };
            let config: Retained<AnyObject> = unsafe {
                msg_send![
                    AnyClass::get(c"SCStreamConfiguration")
                        .ok_or("E_CAPTURE_NATIVE: configuration unavailable")?,
                    new
                ]
            };
            unsafe {
                let _: () = msg_send![&*config, setWidth: width as usize];
                let _: () = msg_send![&*config, setHeight: height as usize];
                let _: () = msg_send![&*config, setShowsCursor: false];
                if matches!(source, Source::Window(_)) {
                    let supported: bool = msg_send![&*config, respondsToSelector: objc2::sel!(setIgnoreShadowsSingleWindow:)];
                    if !supported {
                        return Err("E_CAPTURE_WINDOW_UNSUPPORTED: native window capture cannot exclude shadows".into());
                    }
                    let _: () = msg_send![&*config, setIgnoreShadowsSingleWindow: true];
                }
            }
            let image_tx = tx.clone();
            let done = RcBlock::new(move |image: Ref, error: *mut AnyObject| {
                let result = if !error.is_null() {
                    Err(objc_error(error, "capturing screen image"))
                } else {
                    image_pixels(image)
                };
                let _ = image_tx.send(result);
            });
            let _: () = unsafe {
                msg_send![manager, captureImageWithFilter: &*filter, configuration: &*config, completionHandler: &*done]
            };
            Ok(())
        })();
        if let Err(error) = result {
            let _ = tx.send(Err(error));
        }
    });
    let _: () = unsafe {
        msg_send![shareable, getShareableContentExcludingDesktopWindows: true, onScreenWindowsOnly: true, completionHandler: &*callback]
    };
    let image = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "E_CAPTURE_TIMEOUT: native screenshot did not complete".to_owned())??;
    if image.width != width || image.height != height {
        return Err("E_CAPTURE_DPI: native frame dimensions changed during capture".into());
    }
    Ok(image)
}

fn screenshot_legacy(source: Source, width: u32, height: u32) -> Result<PixelImage, String> {
    let dir = tempfile::tempdir().map_err(|e| format!("E_CAPTURE_TEMP: {e}"))?;
    let path = dir.path().join("capture.png");
    let mut command = std::process::Command::new("/usr/sbin/screencapture");
    command.args(["-x", "-t", "png"]);
    match source {
        Source::Window(id) => {
            command.arg("-l").arg(id.to_string()).arg("-o");
        }
        Source::Display(id) => {
            let r = unsafe { CGDisplayBounds(id) };
            command.arg("-R").arg(format!(
                "{},{},{},{}",
                r.origin.x, r.origin.y, r.size.width, r.size.height
            ));
        }
    }
    let output = command
        .arg(&path)
        .output()
        .map_err(|e| format!("E_CAPTURE_NATIVE: screencapture: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "E_CAPTURE_NATIVE: screencapture: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let image = image::open(&path)
        .map_err(|e| format!("E_CAPTURE_IMAGE: {e}"))?
        .into_rgba8();
    if image.width() != width || image.height() != height {
        return Err("E_CAPTURE_DPI: legacy capture dimensions do not match native pixels".into());
    }
    PixelImage::new(width, height, image.into_raw())
}

pub fn capture_desktop() -> Result<DesktopSnapshot, String> {
    let mappings = displays()?;
    let mut bounds = mappings[0].physical;
    for m in &mappings[1..] {
        bounds = bounds.union(m.physical)?;
    }
    let mut image = PixelImage::new(
        bounds.width,
        bounds.height,
        vec![0; PixelImage::byte_len(bounds.width, bounds.height)?],
    )?;
    for m in mappings {
        let pixels = screenshot(
            Source::Display(m.id as u32),
            m.physical.width,
            m.physical.height,
        )?;
        let offset_x = (i64::from(m.physical.x) - i64::from(bounds.x)) as usize;
        let offset_y = (i64::from(m.physical.y) - i64::from(bounds.y)) as usize;
        for y in 0..pixels.height as usize {
            let dst = ((offset_y + y) * image.width as usize + offset_x) * 4;
            let src = y * pixels.width as usize * 4;
            image.rgba[dst..dst + pixels.width as usize * 4]
                .copy_from_slice(&pixels.rgba[src..src + pixels.width as usize * 4]);
        }
    }
    Ok(DesktopSnapshot { bounds, image })
}

pub fn capture_region(rect: PixelRect) -> Result<PixelImage, String> {
    capture_desktop()?.crop(rect)
}

pub fn copy_image(image: &PixelImage) -> Result<(), String> {
    image.validate()?;
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &image.rgba,
        image.width,
        image.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("E_CAPTURE_CLIPBOARD: PNG encoding: {e}"))?;
    let data = unsafe { NSData::dataWithBytes_length(png.as_ptr().cast(), png.len()) };
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    if pasteboard.setData_forType(Some(&data), &NSString::from_str("public.png")) {
        Ok(())
    } else {
        Err("E_CAPTURE_CLIPBOARD: pasteboard rejected PNG image".into())
    }
}

struct NativeWindow {
    id: u32,
    pid: i32,
    rect: Rect,
    label: String,
}
fn windows() -> Result<Vec<NativeWindow>, String> {
    let info = Owned::new(unsafe { CGWindowListCopyWindowInfo(1 | 16, 0) })
        .ok_or("E_CAPTURE_WINDOWS: window server unavailable")?;
    let mut result = Vec::new();
    for index in 0..unsafe { CFArrayGetCount(info.0) } {
        let item = unsafe { CFArrayGetValueAtIndex(info.0, index) };
        let pid = number(dict(item, c"kCGWindowOwnerPID")).unwrap_or(0) as i32;
        if pid == std::process::id() as i32
            || pid <= 0
            || number(dict(item, c"kCGWindowLayer")).unwrap_or(0) != 0
        {
            continue;
        }
        let mut rect = Rect::default();
        let bounds = dict(item, c"kCGWindowBounds");
        if bounds.is_null()
            || !unsafe { CGRectMakeWithDictionaryRepresentation(bounds, &mut rect) }
            || rect.size.width <= 0.
            || rect.size.height <= 0.
        {
            continue;
        }
        let Some(id) = number(dict(item, c"kCGWindowNumber")) else {
            continue;
        };
        let owner = text(dict(item, c"kCGWindowOwnerName"));
        let title = text(dict(item, c"kCGWindowName"));
        result.push(NativeWindow {
            id: id as u32,
            pid,
            rect,
            label: if title.is_empty() { owner } else { title },
        });
    }
    Ok(result)
}

fn mapped_rect(rect: Rect, mappings: &[DisplayMapping]) -> Vec<PixelRect> {
    mappings
        .iter()
        .filter_map(|m| {
            let x = rect.origin.x.max(m.logical.x);
            let y = rect.origin.y.max(m.logical.y);
            let right = (rect.origin.x + rect.size.width).min(m.logical.x + m.logical.width);
            let bottom = (rect.origin.y + rect.size.height).min(m.logical.y + m.logical.height);
            if right <= x || bottom <= y {
                return None;
            }
            let px = f64::from(m.physical.x) + (x - m.logical.x) * m.scale_x;
            let py = f64::from(m.physical.y) + (y - m.logical.y) * m.scale_y;
            Some(PixelRect {
                x: px.floor() as i32,
                y: py.floor() as i32,
                width: ((right - x) * m.scale_x).ceil() as u32,
                height: ((bottom - y) * m.scale_y).ceil() as u32,
            })
        })
        .collect()
}

fn attribute(element: Ref, name: &std::ffi::CStr) -> Option<Owned> {
    let name = string(name);
    let mut result = ptr::null();
    (unsafe { AXUIElementCopyAttributeValue(element, name.0, &mut result) } == 0)
        .then(|| Owned::new(result))
        .flatten()
}
fn element_rect(element: Ref) -> Option<Rect> {
    let pos = attribute(element, c"AXPosition")?;
    let size = attribute(element, c"AXSize")?;
    let mut rect = Rect::default();
    if unsafe {
        AXValueGetValue(pos.0, 1, (&mut rect.origin as *mut Point).cast())
            && AXValueGetValue(size.0, 2, (&mut rect.size as *mut Size).cast())
    } && rect.size.width > 0.
        && rect.size.height > 0.
    {
        Some(rect)
    } else {
        None
    }
}
fn element_label(element: Ref) -> String {
    for name in [c"AXTitle", c"AXDescription", c"AXRole"] {
        if let Some(value) = attribute(element, name) {
            let value = text(value.0);
            if !value.is_empty() {
                return value;
            }
        }
    }
    "Element".into()
}
fn contains(outer: Rect, inner: Rect) -> bool {
    inner.origin.x >= outer.origin.x - 2.
        && inner.origin.y >= outer.origin.y - 2.
        && inner.origin.x + inner.size.width <= outer.origin.x + outer.size.width + 2.
        && inner.origin.y + inner.size.height <= outer.origin.y + outer.size.height + 2.
}
fn add_element(
    element: Ref,
    native: &[NativeWindow],
    mappings: &[DisplayMapping],
    out: &mut Vec<CaptureCandidate>,
) {
    let Some(rect) = element_rect(element) else {
        return;
    };
    let mut pid = 0;
    if unsafe { AXUIElementGetPid(element, &mut pid) } != 0 || pid == std::process::id() as i32 {
        return;
    }
    let Some(window) = native
        .iter()
        .find(|w| w.pid == pid && contains(w.rect, rect))
    else {
        return;
    };
    let window_bounds = mapped_rect(window.rect, mappings);
    for bounds in mapped_rect(rect, mappings) {
        if window_bounds.contains(&bounds) {
            continue;
        }
        out.push(CaptureCandidate {
            bounds,
            label: element_label(element),
            window_id: Some(window.id as isize),
            is_element: true,
        });
    }
}
fn add_windows(native: &[NativeWindow], mappings: &[DisplayMapping]) -> Vec<CaptureCandidate> {
    native
        .iter()
        .flat_map(|w| {
            mapped_rect(w.rect, mappings)
                .into_iter()
                .map(|bounds| CaptureCandidate {
                    bounds,
                    label: w.label.clone(),
                    window_id: Some(w.id as isize),
                    is_element: false,
                })
        })
        .collect()
}

pub fn list_windows() -> Result<Vec<CaptureCandidate>, String> {
    Ok(add_windows(&windows()?, &displays()?))
}

pub fn freeze_candidates() -> Result<CandidateSnapshot, String> {
    let mappings = displays()?;
    let native = windows()?;
    let mut result = CandidateSnapshot {
        candidates: add_windows(&native, &mappings),
        warnings: vec![],
    };
    if !unsafe { AXIsProcessTrusted() } {
        result.warnings.push("E_CAPTURE_AX_PERMISSION: Accessibility permission is required for internal elements; manual selection remains available".into());
        return Ok(result);
    }
    let start = Instant::now();
    let mut visited = 0;
    let mut pids = std::collections::HashSet::new();
    for window in &native {
        if !pids.insert(window.pid) {
            continue;
        }
        let Some(app) = Owned::new(unsafe { AXUIElementCreateApplication(window.pid) }) else {
            continue;
        };
        unsafe { AXUIElementSetMessagingTimeout(app.0, 0.15) };
        let before = result.candidates.len();
        if let Some(roots) = attribute(app.0, c"AXWindows") {
            let count = unsafe { CFArrayGetCount(roots.0) };
            for index in 0..count {
                let root = unsafe { CFArrayGetValueAtIndex(roots.0, index) };
                walk(
                    root,
                    &native,
                    &mappings,
                    &mut result.candidates,
                    &mut visited,
                    start,
                    0,
                );
            }
        }
        if result.candidates.len() == before {
            result.warnings.push(format!(
                "E_CAPTURE_AX_STRUCTURE: {} exposes no accessible internal targets",
                window.label
            ));
        }
        if visited >= 4000 || start.elapsed() > Duration::from_millis(900) {
            result.warnings.push(
                "E_CAPTURE_AX_LIMIT: accessible tree snapshot reached its node/time budget".into(),
            );
            break;
        }
    }
    Ok(result)
}

fn walk(
    element: Ref,
    native: &[NativeWindow],
    mappings: &[DisplayMapping],
    out: &mut Vec<CaptureCandidate>,
    visited: &mut usize,
    start: Instant,
    depth: u32,
) {
    if depth > 32 || *visited >= 4000 || start.elapsed() > Duration::from_millis(900) {
        return;
    }
    *visited += 1;
    if depth > 0 {
        add_element(element, native, mappings, out);
    }
    if let Some(children) = attribute(element, c"AXChildren") {
        for index in 0..unsafe { CFArrayGetCount(children.0) }.min(4000) {
            if *visited >= 4000 || start.elapsed() > Duration::from_millis(900) {
                break;
            }
            walk(
                unsafe { CFArrayGetValueAtIndex(children.0, index) },
                native,
                mappings,
                out,
                visited,
                start,
                depth + 1,
            );
        }
    }
}

pub fn candidates_at(x: i32, y: i32) -> Result<Vec<CaptureCandidate>, String> {
    let mappings = displays()?;
    let (lx, ly) = mappings
        .iter()
        .find_map(|m| m.physical_to_logical(x, y))
        .ok_or("E_CAPTURE_POINT: outside active displays")?;
    let native = windows()?;
    let mut candidates = add_windows(&native, &mappings);
    if !unsafe { AXIsProcessTrusted() } {
        return Err(
            "E_CAPTURE_AX_PERMISSION: Accessibility permission is required for internal elements"
                .into(),
        );
    }
    let root = Owned::new(unsafe { AXUIElementCreateSystemWide() })
        .ok_or("E_CAPTURE_AX: could not create system element")?;
    unsafe { AXUIElementSetMessagingTimeout(root.0, 0.15) };
    let mut hit = ptr::null();
    if unsafe { AXUIElementCopyElementAtPosition(root.0, lx as f32, ly as f32, &mut hit) } == 0 {
        let mut current = Owned::new(hit);
        for _ in 0..32 {
            let Some(element) = current else {
                break;
            };
            add_element(element.0, &native, &mappings, &mut candidates);
            current = attribute(element.0, c"AXParent");
        }
    }
    Ok(CandidateSnapshot {
        candidates,
        warnings: vec![],
    }
    .candidates_at(x, y))
}

pub fn window_bounds(window_id: isize) -> Result<PixelRect, String> {
    let native = windows()?;
    let window = native
        .iter()
        .find(|w| w.id as isize == window_id)
        .ok_or("E_CAPTURE_SOURCE_LOST: window closed")?;
    let mapped = mapped_rect(window.rect, &displays()?);
    let mut iter = mapped.into_iter();
    let mut bounds = iter
        .next()
        .ok_or("E_CAPTURE_SOURCE_LOST: window is not on an active display")?;
    for rect in iter {
        bounds = bounds.union(rect)?;
    }
    Ok(bounds)
}

/// Window capture is independent of occlusion on ScreenCaptureKit. On mixed-scale
/// displays use the window's containing display scale; this image has local pixels.
pub fn capture_window(window_id: isize) -> Result<PixelImage, String> {
    let native = windows()?;
    let w = native
        .iter()
        .find(|w| w.id as isize == window_id)
        .ok_or("E_CAPTURE_SOURCE_LOST: window closed")?;
    let mappings = displays()?;
    let m = mappings
        .iter()
        .find(|m| {
            w.rect.origin.x >= m.logical.x
                && w.rect.origin.x < m.logical.x + m.logical.width
                && w.rect.origin.y >= m.logical.y
                && w.rect.origin.y < m.logical.y + m.logical.height
        })
        .ok_or("E_CAPTURE_SOURCE_LOST: window is not on an active display")?;
    let width = (w.rect.size.width * m.scale_x).ceil() as u32;
    let height = (w.rect.size.height * m.scale_y).ceil() as u32;
    screenshot(Source::Window(w.id), width, height)
}

pub(super) fn visible_notes_window_ids() -> Result<Vec<u64>, String> {
    let info = Owned::new(unsafe { CGWindowListCopyWindowInfo(1 | 16, 0) })
        .ok_or("E_CAPTURE_NATIVE: window visibility unavailable")?;
    let mut ids = Vec::new();
    for index in 0..unsafe { CFArrayGetCount(info.0) } {
        let window = unsafe { CFArrayGetValueAtIndex(info.0, index) };
        if number(dict(window, c"kCGWindowOwnerPID")) == Some(i64::from(std::process::id()))
            && text(dict(window, c"kCGWindowName")) == "Ameow · Notes"
        {
            if let Some(id) =
                number(dict(window, c"kCGWindowNumber")).and_then(|id| u64::try_from(id).ok())
            {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    Ok(ids)
}
pub(super) fn window_logical_bounds(id: u64) -> Result<LogicalRect, String> {
    let id = u32::try_from(id).map_err(|_| "E_CAPTURE_SOURCE_LOST: invalid window ID")?;
    let info = Owned::new(unsafe { CGWindowListCopyWindowInfo(1 << 3, id) })
        .ok_or("E_CAPTURE_SOURCE_LOST: window unavailable")?;
    if unsafe { CFArrayGetCount(info.0) } != 1 {
        return Err("E_CAPTURE_SOURCE_LOST: window closed".into());
    }
    let window = unsafe { CFArrayGetValueAtIndex(info.0, 0) };
    let mut bounds = Rect::default();
    if !unsafe {
        CGRectMakeWithDictionaryRepresentation(dict(window, c"kCGWindowBounds"), &mut bounds)
    } {
        return Err("E_CAPTURE_SOURCE_LOST: window geometry unavailable".into());
    }
    Ok(LogicalRect {
        x: bounds.origin.x,
        y: bounds.origin.y,
        width: bounds.size.width,
        height: bounds.size.height,
    })
}
