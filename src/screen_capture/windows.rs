use super::{
    CandidatePreparation, CandidateSnapshot, CaptureCandidate, DesktopSnapshot, DisplayMapping,
    LogicalRect, PixelImage, PixelRect,
};
use ::windows::{
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession, IDirect3D11CaptureFramePoolStatics2,
            IGraphicsCaptureSessionStatics,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HMODULE, HWND, LPARAM, POINT, RECT},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
            },
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{DXGI_ERROR_WAS_STILL_DRAWING, IDXGIDevice},
            Gdi::{
                BI_BITFIELDS, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BITMAPV5HEADER, BitBlt,
                CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
                DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, GetMonitorInfoW, HBITMAP, HDC,
                HGDIOBJ, HMONITOR, LCS_GM_IMAGES, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
            },
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
                CoInitializeEx, CoUninitialize,
            },
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_DIBV5,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
            },
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation2, IUIAutomationElement, TreeScope_Element,
                UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId,
                UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId, UIA_ProcessIdPropertyId,
            },
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, EnumWindows, GA_PARENT, GW_HWNDNEXT, GetAncestor,
                GetCursorPos, GetSystemMetrics, GetTopWindow, GetWindow, GetWindowInfo,
                GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HWND_MESSAGE, IsIconic,
                IsWindow, IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
                SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WINDOWINFO, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{BOOL, Interface, Type, factory, w},
};
use std::{
    collections::{HashSet, VecDeque},
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const MAX_WINDOWS: usize = 128;
const MAX_ELEMENTS: usize = 4096;
const MAX_WINDOW_ELEMENTS: usize = 2048;
const MAX_TREE_DEPTH: usize = 32;
const MAX_NATIVE_CHILDREN: usize = 64;
const UIA_BUDGET: Duration = Duration::from_millis(1400);
const UIA_WAIT: Duration = Duration::from_millis(2000);
static UIA_BUSY: AtomicBool = AtomicBool::new(false);
static WINDOW_CAPTURE_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn ensure_capture_mta() -> Result<(), String> {
    // WGC asynchronous cleanup can outlive its owner apartment; keep one process MTA cookie.
    static PROCESS_MTA: OnceLock<Result<usize, String>> = OnceLock::new();
    PROCESS_MTA
        .get_or_init(|| {
            unsafe { CoIncrementMTAUsage() }
                .map(|cookie| cookie.0 as usize)
                .map_err(|error| format!("E_CAPTURE_MTA: {error}"))
        })
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

struct DpiAwareness(DPI_AWARENESS_CONTEXT);

impl DpiAwareness {
    fn enter() -> Result<Self, String> {
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.0.is_null() {
            return Err(last_error("E_CAPTURE_DPI"));
        }
        Ok(Self(previous))
    }
}

impl Drop for DpiAwareness {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(self.0);
        }
    }
}

fn last_error(context: &str) -> String {
    format!("{context}: {}", std::io::Error::last_os_error())
}

fn pixel_rect(rect: RECT) -> Result<PixelRect, String> {
    let width = u32::try_from(i64::from(rect.right) - i64::from(rect.left))
        .map_err(|_| "E_CAPTURE_RECT: invalid native width")?;
    let height = u32::try_from(i64::from(rect.bottom) - i64::from(rect.top))
        .map_err(|_| "E_CAPTURE_RECT: invalid native height")?;
    let rect = PixelRect {
        x: rect.left,
        y: rect.top,
        width,
        height,
    };
    rect.checked_end()?;
    Ok(rect)
}

fn desktop_bounds() -> Result<PixelRect, String> {
    let bounds = unsafe {
        PixelRect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: u32::try_from(GetSystemMetrics(SM_CXVIRTUALSCREEN))
                .map_err(|_| "E_CAPTURE_DISPLAY: invalid desktop width")?,
            height: u32::try_from(GetSystemMetrics(SM_CYVIRTUALSCREEN))
                .map_err(|_| "E_CAPTURE_DISPLAY: invalid desktop height")?,
        }
    };
    bounds.checked_end()?;
    Ok(bounds)
}

pub fn displays() -> Result<Vec<DisplayMapping>, String> {
    let _dpi = DpiAwareness::enter()?;
    struct Monitors {
        handles: Vec<HMONITOR>,
    }
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let monitors = unsafe { &mut *(data.0 as *mut Monitors) };
        monitors.handles.push(monitor);
        BOOL(1)
    }
    let mut monitors = Monitors {
        handles: Vec::new(),
    };
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut monitors as *mut _ as isize),
        )
        .ok()
        .map_err(|e| format!("E_CAPTURE_DISPLAYS: {e}"))?;
    }
    let mut result = Vec::with_capacity(monitors.handles.len());
    for monitor in monitors.handles {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetMonitorInfoW(monitor, &mut info).ok() }
            .map_err(|e| format!("E_CAPTURE_DISPLAY_INFO: {e}"))?;
        let physical = pixel_rect(info.rcMonitor)?;
        let (mut dpi_x, mut dpi_y) = (0, 0);
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
            .map_err(|e| format!("E_CAPTURE_DISPLAY_DPI: {e}"))?;
        if dpi_x == 0 || dpi_y == 0 {
            return Err("E_CAPTURE_DISPLAY_DPI: monitor reported zero DPI".into());
        }
        let scale_x = f64::from(dpi_x) / 96.;
        let scale_y = f64::from(dpi_y) / 96.;
        result.push(DisplayMapping {
            id: monitor.0 as usize as u64,
            physical,
            logical: LogicalRect {
                x: f64::from(physical.x) / scale_x,
                y: f64::from(physical.y) / scale_y,
                width: f64::from(physical.width) / scale_x,
                height: f64::from(physical.height) / scale_y,
            },
            scale_x,
            scale_y,
        });
    }
    if result.is_empty() {
        return Err("E_CAPTURE_DISPLAYS: no connected displays".into());
    }
    Ok(result)
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(None, self.0);
        }
    }
}

struct DibSurface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut c_void,
}

impl DibSurface {
    fn new(source: HDC, width: i32, height: i32) -> Result<Self, String> {
        let dc = unsafe { CreateCompatibleDC(Some(source)) };
        if dc.0.is_null() {
            return Err(last_error("E_CAPTURE_CREATE_DC"));
        }
        let mut surface = Self {
            dc,
            bitmap: HBITMAP::default(),
            previous: HGDIOBJ::default(),
            bits: ptr::null_mut(),
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        surface.bitmap = unsafe {
            CreateDIBSection(
                Some(source),
                &info,
                DIB_RGB_COLORS,
                &mut surface.bits,
                None,
                0,
            )
        }
        .map_err(|e| format!("E_CAPTURE_CREATE_DIB: {e}"))?;
        if surface.bits.is_null() {
            return Err("E_CAPTURE_CREATE_DIB: no pixel buffer".into());
        }
        let previous = unsafe { SelectObject(dc, HGDIOBJ(surface.bitmap.0)) };
        if previous.0.is_null() || previous.0 as isize == -1 {
            return Err(last_error("E_CAPTURE_SELECT_DIB"));
        }
        surface.previous = previous;
        Ok(surface)
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.0.is_null() {
                let _ = SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

pub(super) fn copy_opaque_dib(rgba: &mut Vec<u8>, bgra: &[u8]) {
    rgba.extend_from_slice(bgra);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [blue, green, red, _] = *pixel;
        *pixel = [red, green, blue, 255];
    }
}

#[test]
fn desktop_dib_ignores_reserved_alpha_and_keeps_the_last_pixel() {
    let mut rgba = Vec::new();
    copy_opaque_dib(&mut rgba, &[1, 2, 3, 0, 11, 12, 13, 127, 21, 22, 23, 255]);
    assert_eq!(rgba, [3, 2, 1, 255, 13, 12, 11, 255, 23, 22, 21, 255]);
}

fn capture_pixels(rect: PixelRect) -> Result<PixelImage, String> {
    rect.checked_end()?;
    let bytes = PixelImage::byte_len(rect.width, rect.height)?;
    let width =
        i32::try_from(rect.width).map_err(|_| "E_CAPTURE_RECT: width exceeds GDI limits")?;
    let height =
        i32::try_from(rect.height).map_err(|_| "E_CAPTURE_RECT: height exceeds GDI limits")?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(bytes)
        .map_err(|e| format!("E_CAPTURE_MEMORY: {e}"))?;
    let screen = ScreenDc(unsafe { GetDC(None) });
    if screen.0.0.is_null() {
        return Err(last_error("E_CAPTURE_SCREEN_DC"));
    }
    let surface = DibSurface::new(screen.0, width, height)?;
    unsafe {
        ptr::write_bytes(surface.bits.cast::<u8>(), 0, bytes);
        BitBlt(
            surface.dc,
            0,
            0,
            width,
            height,
            Some(screen.0),
            rect.x,
            rect.y,
            SRCCOPY | CAPTUREBLT,
        )
        .map_err(|e| format!("E_CAPTURE_BITBLT: {e}"))?;
        GdiFlush()
            .ok()
            .map_err(|e| format!("E_CAPTURE_GDI_FLUSH: {e}"))?;
        let bgra = std::slice::from_raw_parts(surface.bits.cast::<u8>(), bytes);
        copy_opaque_dib(&mut rgba, bgra);
    }
    PixelImage::new(rect.width, rect.height, rgba)
}

pub fn capture_desktop() -> Result<DesktopSnapshot, String> {
    let _dpi = DpiAwareness::enter()?;
    let bounds = desktop_bounds()?;
    Ok(DesktopSnapshot {
        bounds,
        image: capture_pixels(bounds)?,
    })
}

pub fn capture_region(rect: PixelRect) -> Result<PixelImage, String> {
    let _dpi = DpiAwareness::enter()?;
    rect.checked_end()?;
    if desktop_bounds()?.intersection(rect) != Some(rect) {
        return Err("E_CAPTURE_RECT: region lies outside the virtual desktop".into());
    }
    capture_pixels(rect)
}

fn native_window_bounds(hwnd: HWND) -> Result<PixelRect, String> {
    if !unsafe {
        IsWindow(Some(hwnd)).as_bool()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
    } {
        return Err("E_CAPTURE_WINDOW: window is closed, hidden, or minimized".into());
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
    {
        return Err("E_CAPTURE_WINDOW: window is on an inactive desktop".into());
    }
    let mut bounds = RECT::default();
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut bounds as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .is_err()
    {
        unsafe { GetWindowRect(hwnd, &mut bounds) }
            .map_err(|e| format!("E_CAPTURE_WINDOW_BOUNDS: {e}"))?;
    }
    pixel_rect(bounds)
}

pub fn window_bounds(window_id: isize) -> Result<PixelRect, String> {
    let _dpi = DpiAwareness::enter()?;
    native_window_bounds(HWND(window_id as *mut c_void))
}

struct WinRtApartment;
impl Drop for WinRtApartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}
struct WindowCaptureBusyGuard;
impl Drop for WindowCaptureBusyGuard {
    fn drop(&mut self) {
        WINDOW_CAPTURE_BUSY.store(false, Ordering::Release);
    }
}
struct FramePool(Direct3D11CaptureFramePool);
impl Drop for FramePool {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
struct CaptureSession(GraphicsCaptureSession);
impl Drop for CaptureSession {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
struct CaptureFrame(Direct3D11CaptureFrame);
impl Drop for CaptureFrame {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
struct MappedTexture<'a> {
    context: &'a ID3D11DeviceContext,
    texture: &'a ID3D11Texture2D,
}
impl Drop for MappedTexture<'_> {
    fn drop(&mut self) {
        unsafe {
            self.context.Unmap(self.texture, 0);
        }
    }
}

fn capture_window_native(window_id: isize, deadline: Instant) -> Result<PixelImage, String> {
    let _dpi = DpiAwareness::enter()?;
    ensure_capture_mta()?;
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
        .map_err(|e| format!("E_CAPTURE_WINDOW_WINRT: {e}"))?;
    let _apartment = WinRtApartment;
    let hwnd = HWND(window_id as *mut c_void);
    native_window_bounds(hwnd)?;
    let session_factory = factory::<GraphicsCaptureSession, IGraphicsCaptureSessionStatics>()
        .map_err(|e| format!("E_CAPTURE_WINDOW_SUPPORT: {e}"))?;
    let mut supported = false;
    unsafe {
        (session_factory.vtable().IsSupported)(session_factory.as_raw(), &mut supported).ok()
    }
    .map_err(|e| format!("E_CAPTURE_WINDOW_SUPPORT: {e}"))?;
    if !supported {
        return Err("E_CAPTURE_WINDOW_UNSUPPORTED: Windows Graphics Capture is unavailable".into());
    }
    let interop: IGraphicsCaptureItemInterop =
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| format!("E_CAPTURE_WINDOW_INTEROP: {e}"))?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }
        .map_err(|e| format!("E_CAPTURE_WINDOW_ITEM: {e}"))?;
    let size = item
        .Size()
        .map_err(|e| format!("E_CAPTURE_WINDOW_SIZE: {e}"))?;
    if size.Width <= 0 || size.Height <= 0 {
        return Err("E_CAPTURE_WINDOW_SIZE: empty source".into());
    }
    PixelImage::byte_len(size.Width as u32, size.Height as u32)?;
    let (mut device, mut context): (Option<ID3D11Device>, Option<ID3D11DeviceContext>) =
        (None, None);
    let create = unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    };
    if create.is_err() {
        device = None;
        context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| format!("E_CAPTURE_WINDOW_D3D: {e}"))?;
    }
    let device = device.ok_or("E_CAPTURE_WINDOW_D3D: missing device")?;
    let context = context.ok_or("E_CAPTURE_WINDOW_D3D: missing context")?;
    let dxgi: IDXGIDevice = device
        .cast()
        .map_err(|e| format!("E_CAPTURE_WINDOW_DXGI: {e}"))?;
    let direct3d: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .and_then(|device| device.cast())
        .map_err(|e| format!("E_CAPTURE_WINDOW_DEVICE: {e}"))?;
    let pool_factory = factory::<Direct3D11CaptureFramePool, IDirect3D11CaptureFramePoolStatics2>()
        .map_err(|e| format!("E_CAPTURE_WINDOW_POOL: {e}"))?;
    let mut pool_raw = ptr::null_mut();
    unsafe {
        (pool_factory.vtable().CreateFreeThreaded)(
            pool_factory.as_raw(),
            direct3d.as_raw(),
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
            &mut pool_raw,
        )
        .ok()
    }
    .map_err(|e| format!("E_CAPTURE_WINDOW_POOL: {e}"))?;
    let pool = FramePool(
        unsafe { Direct3D11CaptureFramePool::from_abi(pool_raw) }
            .map_err(|e| format!("E_CAPTURE_WINDOW_POOL: {e}"))?,
    );
    let session = CaptureSession(
        pool.0
            .CreateCaptureSession(&item)
            .map_err(|e| format!("E_CAPTURE_WINDOW_SESSION: {e}"))?,
    );
    session
        .0
        .SetIsCursorCaptureEnabled(false)
        .map_err(|e| format!("E_CAPTURE_WINDOW_CURSOR_EXCLUSION: {e}"))?;
    session
        .0
        .StartCapture()
        .map_err(|e| format!("E_CAPTURE_WINDOW_START: {e}"))?;
    let frame = loop {
        if Instant::now() >= deadline {
            return Err("E_CAPTURE_WINDOW_TIMEOUT: no source frame arrived".into());
        }
        native_window_bounds(hwnd)?;
        match pool.0.TryGetNextFrame() {
            Ok(frame) => break CaptureFrame(frame),
            // The projection represents a successful null frame as an empty error.
            Err(error) if error.code().is_ok() => std::thread::sleep(Duration::from_millis(8)),
            Err(error) => return Err(format!("E_CAPTURE_WINDOW_FRAME: {error}")),
        }
    };
    let content = frame
        .0
        .ContentSize()
        .map_err(|e| format!("E_CAPTURE_WINDOW_CONTENT: {e}"))?;
    let surface = frame
        .0
        .Surface()
        .map_err(|e| format!("E_CAPTURE_WINDOW_SURFACE: {e}"))?;
    let access: IDirect3DDxgiInterfaceAccess = surface
        .cast()
        .map_err(|e| format!("E_CAPTURE_WINDOW_SURFACE_ACCESS: {e}"))?;
    let texture: ID3D11Texture2D =
        unsafe { access.GetInterface() }.map_err(|e| format!("E_CAPTURE_WINDOW_TEXTURE: {e}"))?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        texture.GetDesc(&mut desc);
    }
    if content.Width <= 0
        || content.Height <= 0
        || content.Width as u32 > desc.Width
        || content.Height as u32 > desc.Height
    {
        return Err("E_CAPTURE_WINDOW_RESIZED: source changed size while capturing; retry".into());
    }
    desc.Usage = D3D11_USAGE_STAGING;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }
        .map_err(|e| format!("E_CAPTURE_WINDOW_STAGING: {e}"))?;
    let staging = staging.ok_or("E_CAPTURE_WINDOW_STAGING: missing texture")?;
    unsafe {
        context.CopyResource(&staging, &texture);
        context.Flush();
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    loop {
        if Instant::now() >= deadline {
            return Err("E_CAPTURE_WINDOW_TIMEOUT: GPU readback did not complete".into());
        }
        match unsafe {
            context.Map(
                &staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
        } {
            Ok(()) => break,
            Err(error) if error.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                std::thread::sleep(Duration::from_millis(4))
            }
            Err(error) => return Err(format!("E_CAPTURE_WINDOW_MAP: {error}")),
        }
    }
    let _mapped = MappedTexture {
        context: &context,
        texture: &staging,
    };
    let width = content.Width as u32;
    let height = content.Height as u32;
    let bytes = PixelImage::byte_len(width, height)?;
    let row_bytes = width as usize * 4;
    if mapped.pData.is_null()
        || (mapped.RowPitch as usize) < row_bytes
        || (mapped.RowPitch as usize)
            .checked_mul(height as usize)
            .filter(|n| *n <= isize::MAX as usize)
            .is_none()
    {
        return Err("E_CAPTURE_WINDOW_MAP: invalid GPU row layout".into());
    }
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(bytes)
        .map_err(|e| format!("E_CAPTURE_MEMORY: {e}"))?;
    for row in 0..height as usize {
        let bgra = unsafe {
            std::slice::from_raw_parts(
                mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize),
                row_bytes,
            )
        };
        for pixel in bgra.chunks_exact(4) {
            let alpha = u16::from(pixel[3]);
            let straight = |value: u8| {
                if alpha == 0 {
                    0
                } else {
                    ((u16::from(value) * 255 + alpha / 2) / alpha).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[
                straight(pixel[2]),
                straight(pixel[1]),
                straight(pixel[0]),
                pixel[3],
            ]);
        }
    }
    native_window_bounds(hwnd)?;
    PixelImage::new(width, height, rgba)
}

/// Capture HWND content through WGC, including when another window covers it.
pub fn capture_window(window_id: isize) -> Result<PixelImage, String> {
    if WINDOW_CAPTURE_BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("E_CAPTURE_WINDOW_BUSY: previous source capture has not settled".into());
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(3);
    if let Err(error) = std::thread::Builder::new()
        .name("capture-window".into())
        .spawn(move || {
            let _busy = WindowCaptureBusyGuard;
            let _ = sender.send(capture_window_native(window_id, deadline));
        })
    {
        WINDOW_CAPTURE_BUSY.store(false, Ordering::Release);
        return Err(format!("E_CAPTURE_WINDOW_THREAD: {error}"));
    }
    receiver
        .recv_timeout(Duration::from_secs(4))
        .map_err(|e| format!("E_CAPTURE_WINDOW_TIMEOUT: {e}"))?
}

pub fn list_windows() -> Result<Vec<CaptureCandidate>, String> {
    let _dpi = DpiAwareness::enter()?;
    Ok(window_candidates(usize::MAX)?.0.candidates)
}

#[derive(Clone)]
struct CandidateRoot {
    window: CaptureCandidate,
    pid: u32,
    native_bounds: PixelRect,
}

impl CandidateRoot {
    fn unchanged(&self) -> bool {
        let hwnd = HWND(self.window.window_id.unwrap_or_default() as *mut c_void);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid == self.pid
            && pid != 0
            && pid != std::process::id()
            && native_window_bounds(hwnd).ok() == Some(self.native_bounds)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct NativeChild {
    id: isize,
    parent: isize,
    pid: u32,
    window_bounds: PixelRect,
    visible_bounds: PixelRect,
}

fn window_info(hwnd: HWND) -> Option<WINDOWINFO> {
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowInfo(hwnd, &mut info) }.ok()?;
    Some(info)
}

fn native_children(root: &CandidateRoot, point: (i32, i32)) -> Vec<NativeChild> {
    let Some(id) = root.window.window_id else {
        return Vec::new();
    };
    let hwnd = HWND(id as *mut c_void);
    let Some(client) = window_info(hwnd)
        .and_then(|info| pixel_rect(info.rcClient).ok())
        .and_then(|bounds| bounds.intersection(root.window.bounds))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut parents = VecDeque::from([(hwnd, client)]);
    let mut remaining = MAX_NATIVE_CHILDREN;
    while let Some((parent, clip)) = parents.pop_front() {
        let mut sibling = unsafe { GetTopWindow(Some(parent)) };
        let mut higher = Vec::<PixelRect>::new();
        while let Ok(child) = sibling {
            if remaining == 0 {
                return found;
            }
            remaining -= 1;
            if unsafe { GetAncestor(child, GA_PARENT) } != parent {
                break;
            }
            sibling = unsafe { GetWindow(child, GW_HWNDNEXT) };
            if !unsafe { IsWindowVisible(child) }.as_bool() {
                continue;
            }
            let Some(info) = window_info(child) else {
                break;
            };
            let Ok(window_bounds) = pixel_rect(info.rcWindow) else {
                continue;
            };
            let Some(visible_bounds) = window_bounds.intersection(clip) else {
                continue;
            };
            // A rectangular snap must not select a child through a higher sibling.
            let covered = higher
                .iter()
                .any(|front| front.intersection(visible_bounds).is_some());
            higher.push(visible_bounds);
            if covered || (info.dwExStyle & (WS_EX_LAYERED | WS_EX_TRANSPARENT)).0 != 0 {
                continue;
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(child, Some(&mut pid)) };
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            if pid != root.pid && visible_bounds != root.window.bounds {
                found.push(NativeChild {
                    id: child.0 as isize,
                    parent: parent.0 as isize,
                    pid,
                    window_bounds,
                    visible_bounds,
                });
            }
            if let Some(client) = pixel_rect(info.rcClient)
                .ok()
                .and_then(|rect| rect.intersection(visible_bounds))
            {
                if client.contains(point.0, point.1) {
                    parents.push_front((child, client));
                } else {
                    parents.push_back((child, client));
                }
            }
        }
    }
    found
}

fn window_candidates(limit: usize) -> Result<(CandidateSnapshot, Vec<CandidateRoot>), String> {
    struct Windows {
        snapshot: CandidateSnapshot,
        roots: Vec<CandidateRoot>,
        desktop: PixelRect,
        truncated: bool,
        limit: usize,
    }
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        let windows = unsafe { &mut *(data.0 as *mut Windows) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || pid == std::process::id() {
            return BOOL(1);
        }
        if let Ok(native_bounds) = native_window_bounds(hwnd)
            && let Some(bounds) = native_bounds.intersection(windows.desktop)
        {
            if windows.snapshot.candidates.len() >= windows.limit {
                windows.truncated = true;
                return BOOL(0);
            }
            let mut title = [0u16; 512];
            let len = unsafe { GetWindowTextW(hwnd, &mut title) }.max(0) as usize;
            let label = String::from_utf16_lossy(&title[..len]);
            let window = CaptureCandidate {
                bounds,
                label: if label.is_empty() {
                    "Window".into()
                } else {
                    label
                },
                window_id: Some(hwnd.0 as isize),
                is_element: false,
            };
            windows.roots.push(CandidateRoot {
                window: window.clone(),
                pid,
                native_bounds,
            });
            windows.snapshot.candidates.push(window);
        }
        BOOL(1)
    }
    let mut windows = Windows {
        snapshot: CandidateSnapshot::default(),
        roots: Vec::new(),
        desktop: desktop_bounds()?,
        truncated: false,
        limit,
    };
    let result = unsafe { EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize)) };
    if windows.truncated {
        windows.snapshot.warnings.push(format!(
            "E_CAPTURE_TARGET_LIMIT: only the front {limit} windows were indexed"
        ));
    } else {
        result.map_err(|e| format!("E_CAPTURE_ENUM_WINDOWS: {e}"))?;
    }
    Ok((windows.snapshot, windows.roots))
}

struct ComApartment;
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
struct UiaBusyGuard;
impl Drop for UiaBusyGuard {
    fn drop(&mut self) {
        UIA_BUSY.store(false, Ordering::Release);
    }
}

fn partial_window_warning(window_id: isize, visited: usize, total: usize, reason: &str) -> String {
    format!(
        "E_CAPTURE_ACCESSIBILITY_PARTIAL: hwnd={window_id} reason={reason} visited={visited} total={total} window_limit={MAX_WINDOW_ELEMENTS} global_limit={MAX_ELEMENTS} depth_limit={MAX_TREE_DEPTH} budget_ms={}",
        UIA_BUDGET.as_millis()
    )
}

fn accessible_candidates(
    mut snapshot: CandidateSnapshot,
    roots: &[CandidateRoot],
    deadline: Instant,
    publisher: &CandidatePublisher,
    cursor: impl Fn() -> Option<(i32, i32)>,
) -> Result<CandidateSnapshot, String> {
    let _dpi = DpiAwareness::enter()?;
    let front_at = |(x, y)| roots.iter().find(|root| root.window.bounds.contains(x, y));
    // The UIA tree is scoped to the top-level PID. Native children hosted by another
    // process have independent geometry even when that provider supplies no useful node.
    if !publisher.cancelled()
        && let Some(point) = cursor()
        && let Some(root) = front_at(point)
        && root.unchanged()
    {
        let children = native_children(root, point);
        if !children.is_empty() && root.unchanged() {
            publisher.publish_native(
                NativeChildren {
                    root_id: root.window.window_id.unwrap_or_default(),
                    point,
                    children: children.into(),
                },
                snapshot.clone(),
            );
        }
    }
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
        .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY_COM: {e}"))?;
    let _com = ComApartment;
    let automation: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY: {e}"))?;
    unsafe {
        automation
            .SetConnectionTimeout(100)
            .and_then(|()| automation.SetTransactionTimeout(100))
    }
    .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY_TIMEOUTS: {e}"))?;
    let cache = unsafe { automation.CreateCacheRequest() }
        .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY_CACHE: {e}"))?;
    unsafe {
        cache
            .SetTreeScope(TreeScope_Element)
            .map_err(|e| e.to_string())?;
        for property in [
            UIA_BoundingRectanglePropertyId,
            UIA_NamePropertyId,
            UIA_LocalizedControlTypePropertyId,
            UIA_ProcessIdPropertyId,
            UIA_IsOffscreenPropertyId,
        ] {
            cache
                .AddProperty(property)
                .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY_CACHE: {e}"))?;
        }
    }
    let walker = unsafe { automation.RawViewWalker() }
        .map_err(|e| format!("E_CAPTURE_ACCESSIBILITY_TREE: {e}"))?;
    let mut total = 0;
    let mut remaining: VecDeque<_> = roots.iter().collect();
    while !remaining.is_empty() {
        if publisher.cancelled() {
            break;
        }
        let priority = cursor()
            .and_then(front_at)
            .and_then(|front| remaining.iter().position(|root| std::ptr::eq(*root, front)));
        let anchor = remaining.remove(priority.unwrap_or(0)).unwrap();
        if remaining.len() + 1 < roots.len() {
            publisher.publish(Ok(snapshot.clone()), false);
        }
        let window = &anchor.window;
        if !anchor.unchanged() {
            snapshot.warnings.push(changed_root_warning(anchor));
            continue;
        }
        if Instant::now() >= deadline || total >= MAX_ELEMENTS {
            let reason = if Instant::now() >= deadline {
                "time"
            } else {
                "global_nodes"
            };
            snapshot.warnings.push(partial_window_warning(
                window.window_id.unwrap_or_default(),
                0,
                total,
                reason,
            ));
            continue;
        }
        let hwnd = HWND(window.window_id.unwrap_or_default() as *mut c_void);
        let root = match unsafe { automation.ElementFromHandleBuildCache(hwnd, &cache) } {
            Ok(root) => root,
            Err(e) => {
                snapshot.warnings.push(format!(
                    "E_CAPTURE_ACCESSIBILITY_PROVIDER: {}: {e}",
                    window.label
                ));
                continue;
            }
        };
        if unsafe { root.CachedProcessId() }.ok() != Some(anchor.pid as i32) {
            snapshot.warnings.push(changed_root_warning(anchor));
            continue;
        }
        let before = snapshot.candidates.len();
        let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::from([(root, 0)]);
        let mut seen_bounds = HashSet::new();
        let mut visited = 0;
        let mut truncated = false;
        let mut hit_point = None;
        let mut best_area = u64::MAX;
        let mut unpublished_hit = false;
        let mut next_hit_publish = Instant::now();
        let mut published_before_breadth = false;
        while let Some((element, depth)) = queue.pop_front() {
            if publisher.cancelled()
                || Instant::now() >= deadline
                || visited >= MAX_WINDOW_ELEMENTS
                || total >= MAX_ELEMENTS
            {
                truncated = true;
                break;
            }
            visited += 1;
            total += 1;
            let pid = unsafe { element.CachedProcessId() }.unwrap_or_default();
            let same_provider = pid == anchor.pid as i32;
            let bounds = same_provider
                .then(|| {
                    if unsafe { element.CachedIsOffscreen() }.ok()?.as_bool() {
                        return None;
                    }
                    let rect =
                        pixel_rect(unsafe { element.CachedBoundingRectangle() }.ok()?).ok()?;
                    rect.intersection(window.bounds)
                })
                .flatten();
            let point = cursor()
                .filter(|&point| front_at(point).is_some_and(|front| std::ptr::eq(front, anchor)));
            if hit_point != point {
                hit_point = point;
                best_area = u64::MAX;
                unpublished_hit = false;
            }
            let on_branch = point.is_some_and(|(x, y)| {
                depth == 0 || bounds.is_some_and(|bounds| bounds.contains(x, y))
            });
            if let Some(bounds) = bounds
                && depth > 0
                && bounds != window.bounds
                && seen_bounds.insert((bounds.x, bounds.y, bounds.width, bounds.height))
            {
                let name = unsafe { element.CachedName() }
                    .map(|name| name.to_string())
                    .unwrap_or_default();
                let role = unsafe { element.CachedLocalizedControlType() }
                    .map(|role| role.to_string())
                    .unwrap_or_default();
                let label = match (name.is_empty(), role.is_empty()) {
                    (false, false) => format!("{name} ({role})"),
                    (false, true) => name,
                    (true, false) => role,
                    (true, true) => "Element".into(),
                };
                snapshot.candidates.push(CaptureCandidate {
                    bounds,
                    label,
                    window_id: window.window_id,
                    is_element: true,
                });
                let area = u64::from(bounds.width) * u64::from(bounds.height);
                if on_branch && area < best_area {
                    best_area = area;
                    unpublished_hit = true;
                }
            }
            if publisher.cancelled() || Instant::now() >= deadline {
                truncated = true;
                break;
            }
            let leaving_hit_branch = !on_branch && !published_before_breadth;
            if unpublished_hit && (leaving_hit_branch || Instant::now() >= next_hit_publish) {
                if !anchor.unchanged() {
                    break;
                }
                publisher.publish(Ok(snapshot.clone()), false);
                unpublished_hit = false;
                published_before_breadth |= leaving_hit_branch;
                next_hit_publish = Instant::now() + Duration::from_millis(25);
            }
            // Fetch siblings one at a time so an unrelated branch cannot spend
            // the remaining provider budget before a discovered hit can descend.
            if depth > 0
                && let Ok(sibling) =
                    unsafe { walker.GetNextSiblingElementBuildCache(&element, &cache) }
            {
                queue.push_front((sibling, depth));
            }
            if !same_provider {
                continue;
            }
            if depth >= MAX_TREE_DEPTH {
                truncated = true;
            } else if !publisher.cancelled()
                && Instant::now() < deadline
                && let Ok(child) =
                    unsafe { walker.GetFirstChildElementBuildCache(&element, &cache) }
            {
                if on_branch {
                    queue.push_front((child, depth + 1));
                } else {
                    queue.push_back((child, depth + 1));
                }
            }
        }
        if !anchor.unchanged() {
            snapshot.candidates.truncate(before);
            snapshot.warnings.push(changed_root_warning(anchor));
            continue;
        }
        if truncated {
            let reason = if Instant::now() >= deadline {
                "time"
            } else if total >= MAX_ELEMENTS {
                "global_nodes"
            } else if visited >= MAX_WINDOW_ELEMENTS {
                "window_nodes"
            } else {
                "depth_or_children"
            };
            snapshot.warnings.push(partial_window_warning(
                window.window_id.unwrap_or_default(),
                visited,
                total,
                reason,
            ));
        }
        if snapshot.candidates.len() == before {
            snapshot.warnings.push(format!("E_CAPTURE_ACCESSIBILITY_EMPTY: {} exposes no selectable internal elements; select its window or a region", window.label));
        }
    }
    Ok(snapshot)
}

fn changed_root_warning(root: &CandidateRoot) -> String {
    format!(
        "E_CAPTURE_ACCESSIBILITY_CHANGED: hwnd={} source identity or geometry changed; late elements discarded",
        root.window.window_id.unwrap_or_default()
    )
}

#[derive(Clone)]
struct NativeChildren {
    root_id: isize,
    point: (i32, i32),
    children: Arc<[NativeChild]>,
}

#[derive(Default)]
struct CandidateUpdate {
    latest: Option<Result<CandidateSnapshot, String>>,
    complete: bool,
    native: Option<NativeChildren>,
}

struct CandidatePublisher {
    update: Arc<Mutex<CandidateUpdate>>,
    cancelled: Arc<AtomicBool>,
    sender: mpsc::SyncSender<()>,
}

impl CandidatePublisher {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn publish(&self, snapshot: Result<CandidateSnapshot, String>, complete: bool) {
        if self.cancelled() {
            return;
        }
        let mut update = self.update.lock().unwrap_or_else(|e| e.into_inner());
        update.latest = Some(snapshot);
        update.complete = complete;
        drop(update);
        // One cumulative snapshot replaces the unread one; a slow consumer never
        // blocks UIA, queues root batches, or loses elements from an earlier root.
        let _ = self.sender.try_send(());
    }

    fn publish_native(&self, children: NativeChildren, base: CandidateSnapshot) {
        if self.cancelled() {
            return;
        }
        self.update.lock().unwrap_or_else(|e| e.into_inner()).native = Some(children);
        self.publish(Ok(base), false);
    }
}

pub(super) struct PendingCandidates {
    receiver: mpsc::Receiver<()>,
    update: Arc<Mutex<CandidateUpdate>>,
    cancelled: Arc<AtomicBool>,
    current: CandidateSnapshot,
    settled: bool,
    roots: Vec<CandidateRoot>,
    wait_deadline: Instant,
}

impl PendingCandidates {
    #[cfg(test)]
    pub(super) fn provider_snapshot(&self) -> &CandidateSnapshot {
        &self.current
    }

    fn snapshot(&self) -> CandidateSnapshot {
        let mut snapshot = self.current.clone();
        let native = self
            .update
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .native
            .clone();
        if let Some(frozen) = native
            && let Ok(_dpi) = DpiAwareness::enter()
            && let Some(root) = self
                .roots
                .iter()
                .find(|root| root.window.window_id == Some(frozen.root_id))
            && root.unchanged()
        {
            let current = native_children(root, frozen.point);
            if root.unchanged() {
                for child in frozen
                    .children
                    .iter()
                    .filter(|child| current.contains(child))
                {
                    if !snapshot.candidates.iter().any(|candidate| {
                        candidate.window_id == root.window.window_id
                            && candidate.bounds == child.visible_bounds
                    }) {
                        snapshot.candidates.push(CaptureCandidate {
                            bounds: child.visible_bounds,
                            label: "Control".into(),
                            window_id: root.window.window_id,
                            is_element: true,
                        });
                    }
                }
            }
        }
        snapshot
    }

    pub(super) fn next_update(&mut self) -> Option<CandidateSnapshot> {
        if self.settled {
            return None;
        }
        let result = loop {
            let mut update = self.update.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(snapshot) = update.latest.take() {
                self.settled = update.complete;
                break snapshot;
            }
            drop(update);
            if let Err(error) = self
                .receiver
                .recv_timeout(self.wait_deadline.saturating_duration_since(Instant::now()))
            {
                self.settled = true;
                break Err(format!(
                    "E_CAPTURE_ACCESSIBILITY_TIMEOUT: {error}; window and region selection are available"
                ));
            }
        };
        match result {
            Ok(mut snapshot) => {
                // A fast provider may finish before pixel capture or editor creation.
                // Recheck original handles, never enumerate or hit-test the overlay.
                let _dpi = match DpiAwareness::enter() {
                    Ok(dpi) => dpi,
                    Err(error) => {
                        self.current.warnings.push(error);
                        self.settled = true;
                        self.cancelled.store(true, Ordering::Release);
                        return Some(self.current.clone());
                    }
                };
                for root in &self.roots {
                    if snapshot
                        .candidates
                        .iter()
                        .any(|c| c.is_element && c.window_id == root.window.window_id)
                        && !root.unchanged()
                    {
                        snapshot.candidates.retain(|candidate| {
                            !candidate.is_element || candidate.window_id != root.window.window_id
                        });
                        snapshot.warnings.push(changed_root_warning(root));
                    }
                }
                self.current = snapshot;
            }
            Err(error) => {
                self.current.warnings.push(error);
            }
        }
        if self.settled {
            self.cancelled.store(true, Ordering::Release);
        }
        Some(self.snapshot())
    }

    pub(super) fn finish(mut self) -> CandidateSnapshot {
        while self.next_update().is_some() {}
        self.snapshot()
    }
}

impl Drop for PendingCandidates {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

fn start_candidates(
    mut initial: CandidateSnapshot,
    roots: Vec<CandidateRoot>,
    provider: impl FnOnce(
        CandidateSnapshot,
        &[CandidateRoot],
        Instant,
        &CandidatePublisher,
    ) -> Result<CandidateSnapshot, String>
    + Send
    + 'static,
) -> CandidatePreparation {
    if initial.candidates.is_empty() {
        return CandidatePreparation {
            initial,
            pending: None,
        };
    }
    if UIA_BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        initial.warnings.push("E_CAPTURE_ACCESSIBILITY_BUSY: a previous provider is still responding; window and region selection are available".into());
        return CandidatePreparation {
            initial,
            pending: None,
        };
    }
    let input = initial.clone();
    let provider_roots = roots.clone();
    let start = Instant::now();
    let (sender, receiver) = mpsc::sync_channel(1);
    let update = Arc::new(Mutex::new(CandidateUpdate::default()));
    let cancelled = Arc::new(AtomicBool::new(false));
    let publisher = CandidatePublisher {
        update: update.clone(),
        cancelled: cancelled.clone(),
        sender,
    };
    if let Err(e) = std::thread::Builder::new()
        .name("capture-accessibility".into())
        .spawn(move || {
            let _busy = UiaBusyGuard;
            let result = provider(input, &provider_roots, start + UIA_BUDGET, &publisher);
            drop(_busy);
            publisher.publish(result, true);
        })
    {
        UIA_BUSY.store(false, Ordering::Release);
        initial
            .warnings
            .push(format!("E_CAPTURE_ACCESSIBILITY_THREAD: {e}"));
        return CandidatePreparation {
            initial,
            pending: None,
        };
    }
    let current = initial.clone();
    CandidatePreparation {
        initial,
        pending: Some(PendingCandidates {
            receiver,
            update,
            cancelled,
            current,
            settled: false,
            roots,
            wait_deadline: start + UIA_WAIT,
        }),
    }
}

/// Fix window order/identity/physical geometry before overlays and start UIA without waiting.
/// UIA content can change in place; UIA and GDI are not an atomic snapshot.
pub fn prepare_candidates() -> Result<CandidatePreparation, String> {
    prepare_candidates_for(|| {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }
            .ok()
            .map(|()| (point.x, point.y))
    })
}

fn prepare_candidates_for(
    cursor: impl Fn() -> Option<(i32, i32)> + Send + 'static,
) -> Result<CandidatePreparation, String> {
    let _dpi = DpiAwareness::enter()?;
    let (initial, roots) = window_candidates(MAX_WINDOWS)?;
    Ok(start_candidates(
        initial,
        roots,
        move |input, roots, deadline, publisher| {
            accessible_candidates(input, roots, deadline, publisher, cursor)
        },
    ))
}

/// Compatibility path for callers requiring all candidates before opening overlays.
pub fn freeze_candidates() -> Result<CandidateSnapshot, String> {
    Ok(prepare_candidates()?.finish())
}

#[cfg(test)]
pub(super) fn prepare_owned_fixture(
    window_id: isize,
    expected_pid: u32,
    delay: Duration,
    completed: mpsc::Sender<(Instant, Duration)>,
) -> Result<CandidatePreparation, String> {
    prepare_owned_fixture_at(window_id, expected_pid, delay, completed, || None)
}

#[cfg(test)]
pub(super) fn prepare_owned_fixture_at(
    window_id: isize,
    expected_pid: u32,
    delay: Duration,
    completed: mpsc::Sender<(Instant, Duration)>,
    cursor: impl Fn() -> Option<(i32, i32)> + Send + 'static,
) -> Result<CandidatePreparation, String> {
    prepare_owned_roots_at(&[window_id], expected_pid, delay, completed, cursor)
}

#[cfg(test)]
pub(super) fn prepare_owned_roots_at(
    window_ids: &[isize],
    expected_pid: u32,
    delay: Duration,
    completed: mpsc::Sender<(Instant, Duration)>,
    cursor: impl Fn() -> Option<(i32, i32)> + Send + 'static,
) -> Result<CandidatePreparation, String> {
    let _dpi = DpiAwareness::enter()?;
    let mut initial = CandidateSnapshot::default();
    let mut roots = Vec::new();
    for &window_id in window_ids {
        let hwnd = HWND(window_id as *mut c_void);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != expected_pid || pid == 0 || pid == std::process::id() {
            return Err("E_CAPTURE_FIXTURE_OWNER: expected a distinct owned helper process".into());
        }
        let native_bounds = native_window_bounds(hwnd)?;
        let window = CaptureCandidate {
            bounds: native_bounds,
            label: "Owned fixture".into(),
            window_id: Some(window_id),
            is_element: false,
        };
        roots.push(CandidateRoot {
            window: window.clone(),
            pid,
            native_bounds,
        });
        initial.candidates.push(window);
    }
    Ok(start_candidates(
        initial,
        roots,
        move |input, roots, deadline, publisher| {
            // Controlled latency is separate from the real provider duration.
            std::thread::sleep(delay);
            let start = Instant::now();
            let result = accessible_candidates(input, roots, deadline, publisher, cursor);
            let _ = completed.send((Instant::now(), start.elapsed()));
            result
        },
    ))
}

#[test]
fn candidate_batches_keep_latest_and_finish_after_partial_consumption() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let update = Arc::new(Mutex::new(CandidateUpdate::default()));
    let cancelled = Arc::new(AtomicBool::new(false));
    let publisher = CandidatePublisher {
        update: update.clone(),
        cancelled: cancelled.clone(),
        sender,
    };
    let mut pending = PendingCandidates {
        receiver,
        update,
        cancelled: cancelled.clone(),
        current: CandidateSnapshot::default(),
        settled: false,
        roots: Vec::new(),
        wait_deadline: Instant::now() + UIA_WAIT,
    };
    for count in [1, 2] {
        let mut snapshot = CandidateSnapshot::default();
        snapshot.warnings = (0..count)
            .map(|n| format!("provider warning {n}"))
            .collect();
        publisher.publish(Ok(snapshot), false);
    }
    assert_eq!(
        pending.next_update().unwrap().warnings.len(),
        2,
        "unread cumulative batches coalesce"
    );
    publisher.publish(
        Ok(CandidateSnapshot {
            candidates: Vec::new(),
            warnings: vec!["final".into()],
        }),
        true,
    );
    assert_eq!(pending.finish().warnings, ["final"]);
    assert!(
        cancelled.load(Ordering::Acquire),
        "finished receiver releases its query"
    );
}

pub fn candidates_at(x: i32, y: i32) -> Result<Vec<CaptureCandidate>, String> {
    Ok(prepare_candidates_for(move || Some((x, y)))?
        .finish()
        .candidates_at(x, y))
}

struct ClipboardOwner(HWND);
impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct ClipboardOpen;
impl Drop for ClipboardOpen {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
struct GlobalMemory(Option<HGLOBAL>);
impl Drop for GlobalMemory {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            unsafe {
                let _ = GlobalFree(Some(handle));
            }
        }
    }
}
struct GlobalLocked(HGLOBAL);
impl Drop for GlobalLocked {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.0);
        }
    }
}

fn fill_clipboard_pixels(target: &mut [u8], rgba: &[u8]) {
    target.copy_from_slice(rgba);
    for pixel in target.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        *pixel = [b, g, r, a];
    }
}

#[test]
fn clipboard_dib_keeps_row_order_and_alpha() {
    let mut out = [0; 12];
    fill_clipboard_pixels(&mut out, &[5, 7, 9, 0, 19, 8, 10, 72, 2, 3, 1, 255]);
    assert_eq!(out, [9, 7, 5, 0, 10, 8, 19, 72, 1, 3, 2, 255]);
}

pub fn copy_image(image: &PixelImage) -> Result<(), String> {
    image.validate()?;
    let width = i32::try_from(image.width)
        .map_err(|_| "E_CAPTURE_CLIPBOARD: image width exceeds DIB limits")?;
    let height = i32::try_from(image.height)
        .map_err(|_| "E_CAPTURE_CLIPBOARD: image height exceeds DIB limits")?;
    let image_bytes = u32::try_from(image.rgba.len())
        .map_err(|_| "E_CAPTURE_CLIPBOARD: image exceeds DIB byte limit")?;
    let bytes = size_of::<BITMAPV5HEADER>()
        .checked_add(image.rgba.len())
        .ok_or("E_CAPTURE_CLIPBOARD: allocation overflow")?;
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes) }
        .map_err(|e| format!("E_CAPTURE_CLIPBOARD_ALLOC: {e}"))?;
    let mut memory = GlobalMemory(Some(handle));
    let data = unsafe { GlobalLock(handle) };
    if data.is_null() {
        return Err(last_error("E_CAPTURE_CLIPBOARD_LOCK"));
    }
    let locked = GlobalLocked(handle);
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: width,
        bV5Height: -height,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: image_bytes,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: 0x73524742, // Windows LCS_sRGB four-character constant.
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    unsafe {
        ptr::write_unaligned(data.cast::<BITMAPV5HEADER>(), header);
        let target = std::slice::from_raw_parts_mut(
            data.cast::<u8>().add(size_of::<BITMAPV5HEADER>()),
            image.rgba.len(),
        );
        fill_clipboard_pixels(target, &image.rgba);
    }
    drop(locked);
    // EmptyClipboard requires a real owner for subsequent SetClipboardData.
    let owner = ClipboardOwner(
        unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|e| format!("E_CAPTURE_CLIPBOARD_OWNER: {e}"))?,
    );
    unsafe { OpenClipboard(Some(owner.0)) }
        .map_err(|e| format!("E_CAPTURE_CLIPBOARD_BUSY: {e}"))?;
    let _clipboard = ClipboardOpen;
    unsafe {
        EmptyClipboard().map_err(|e| format!("E_CAPTURE_CLIPBOARD_EMPTY: {e}"))?;
        SetClipboardData(u32::from(CF_DIBV5.0), Some(HANDLE(handle.0)))
            .map_err(|e| format!("E_CAPTURE_CLIPBOARD_DIBV5: {e}"))?;
    }
    memory.0 = None; // The clipboard now owns the CF_DIBV5 allocation.
    Ok(())
}
